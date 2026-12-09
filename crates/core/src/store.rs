//! Append-only SQLite (WAL) event log. The single source of truth.
//!
//! * `seq` is per-session, gap-free and monotonic (clients resume with `since_seq`).
//! * Appends are idempotent on `(session, idempotency_key)`.

use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use wot_protocol::{
    BotId, SessionEvent, SessionId, SessionSnapshot, SessionStatus, SessionSummary,
};

use crate::state;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("session not found: {0}")]
    NotFound(SessionId),
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Appended {
    pub seq: u64,
    /// True when `idempotency_key` was already recorded; nothing was written.
    pub duplicate: bool,
}

pub struct Store {
    conn: Mutex<Connection>,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
    id         TEXT PRIMARY KEY,
    bot        TEXT NOT NULL,
    status     TEXT NOT NULL,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL,
    workspace  TEXT,
    origin     TEXT
);
CREATE TABLE IF NOT EXISTS events (
    session_id TEXT NOT NULL REFERENCES sessions(id),
    seq        INTEGER NOT NULL,
    ts_ms      INTEGER NOT NULL,
    kind       TEXT NOT NULL,
    payload    TEXT NOT NULL,
    idem       TEXT,
    PRIMARY KEY (session_id, seq)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS events_idem
    ON events(session_id, idem) WHERE idem IS NOT NULL;
";

/// Bring databases created by older versions up to date.
fn migrate(conn: &Connection) -> Result<()> {
    let has_workspace = conn
        .prepare("PRAGMA table_info(sessions)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<std::result::Result<Vec<_>, _>>()?
        .iter()
        .any(|c| c == "workspace");
    if !has_workspace {
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN workspace TEXT;")?;
    }
    let has_origin = conn
        .prepare("PRAGMA table_info(sessions)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<std::result::Result<Vec<_>, _>>()?
        .iter()
        .any(|c| c == "origin");
    if !has_origin {
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN origin TEXT;")?;
    }
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn status_to_str(s: SessionStatus) -> String {
    serde_json::to_value(s)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "idle".into())
}

fn status_from_str(s: &str) -> SessionStatus {
    serde_json::from_value(serde_json::Value::String(s.to_owned())).unwrap_or(SessionStatus::Idle)
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;
        conn.execute_batch(SCHEMA)?;
        migrate(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().expect("store mutex poisoned")
    }

    pub fn create_session(&self, bot: &BotId, workspace: Option<&str>) -> Result<SessionId> {
        self.create_session_from(bot, workspace, None)
    }

    /// Like `create_session`, recording the session that caused this one to exist
    /// (the sender, when one wot @-mentions another).
    pub fn create_session_from(
        &self,
        bot: &BotId,
        workspace: Option<&str>,
        origin: Option<&SessionId>,
    ) -> Result<SessionId> {
        let id = SessionId::new();
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO sessions (id, bot, status, created_ms, updated_ms, workspace, origin) VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6)",
            params![
                id.0,
                bot.0,
                status_to_str(SessionStatus::Idle),
                now,
                workspace,
                origin.map(|o| o.0.clone())
            ],
        )?;
        Ok(id)
    }

    /// The session that opened `session`, if it was opened by another wot.
    pub fn session_origin(&self, session: &SessionId) -> Result<Option<SessionId>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT origin FROM sessions WHERE id = ?1",
                params![session.0],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
            .map(SessionId))
    }

    /// The session `bot` already has with `origin` as its sender, if any.
    pub fn find_peer_session(&self, bot: &BotId, origin: &SessionId) -> Result<Option<SessionId>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT id FROM sessions WHERE bot = ?1 AND origin = ?2 ORDER BY updated_ms DESC LIMIT 1",
                params![bot.0, origin.0],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(SessionId))
    }

    /// The bot and workspace a session was created with.
    pub fn session_info(&self, session: &SessionId) -> Result<(BotId, Option<String>)> {
        self.conn()
            .query_row(
                "SELECT bot, workspace FROM sessions WHERE id = ?1",
                params![session.0],
                |r| Ok((BotId(r.get(0)?), r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(session.clone()))
    }

    /// Append one event. Returns the assigned `seq` (or the original one for a duplicate key).
    pub fn append(
        &self,
        session: &SessionId,
        event: &SessionEvent,
        idempotency_key: Option<&str>,
    ) -> Result<Appended> {
        let payload = serde_json::to_value(event)?;
        let kind = payload
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or("unknown")
            .to_owned();
        let payload = payload.to_string();

        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        if let Some(key) = idempotency_key {
            let existing: Option<i64> = tx
                .query_row(
                    "SELECT seq FROM events WHERE session_id = ?1 AND idem = ?2",
                    params![session.0, key],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(seq) = existing {
                return Ok(Appended {
                    seq: seq as u64,
                    duplicate: true,
                });
            }
        }

        let current: String = tx
            .query_row(
                "SELECT status FROM sessions WHERE id = ?1",
                params![session.0],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(session.clone()))?;
        let next = state::next_status(status_from_str(&current), event);

        let seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM events WHERE session_id = ?1",
            params![session.0],
            |r| r.get(0),
        )?;
        let now = now_ms();
        tx.execute(
            "INSERT INTO events (session_id, seq, ts_ms, kind, payload, idem) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![session.0, seq, now, kind, payload, idempotency_key],
        )?;
        tx.execute(
            "UPDATE sessions SET status = ?2, updated_ms = ?3 WHERE id = ?1",
            params![session.0, status_to_str(next), now],
        )?;
        tx.commit()?;
        Ok(Appended {
            seq: seq as u64,
            duplicate: false,
        })
    }

    /// Events with `seq > since`, oldest first.
    pub fn events_since(
        &self,
        session: &SessionId,
        since: u64,
    ) -> Result<Vec<(u64, SessionEvent)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT seq, payload FROM events WHERE session_id = ?1 AND seq > ?2 ORDER BY seq",
        )?;
        let rows = stmt.query_map(params![session.0, since as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (seq, payload) = row?;
            out.push((seq as u64, serde_json::from_str(&payload)?));
        }
        Ok(out)
    }

    /// Highest `seq` in the session's log (0 when empty).
    pub fn last_seq(&self, session: &SessionId) -> Result<u64> {
        let seq: i64 = self.conn().query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM events WHERE session_id = ?1",
            params![session.0],
            |r| r.get(0),
        )?;
        Ok(seq as u64)
    }

    /// Current snapshot plus the `seq` it is valid at.
    pub fn snapshot(&self, session: &SessionId) -> Result<(SessionSnapshot, u64)> {
        let bot: String = self
            .conn()
            .query_row(
                "SELECT bot FROM sessions WHERE id = ?1",
                params![session.0],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(session.clone()))?;
        let events = self.events_since(session, 0)?;
        let seq = events.last().map(|(s, _)| *s).unwrap_or(0);
        let snap = state::fold(session.clone(), BotId(bot), events.iter().map(|(_, e)| e));
        Ok((snap, seq))
    }

    pub fn list_sessions(&self) -> Result<Vec<SessionSummary>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT s.id, s.bot, s.status, s.workspace, s.updated_ms, o.bot
             FROM sessions s LEFT JOIN sessions o ON o.id = s.origin
             ORDER BY s.updated_ms DESC, s.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SessionSummary {
                id: SessionId(r.get(0)?),
                bot: BotId(r.get(1)?),
                status: status_from_str(&r.get::<_, String>(2)?),
                workspace: r.get(3)?,
                peer: r.get::<_, Option<String>>(5)?.map(BotId),
                updated_at_ms: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wot_protocol::{Role, TurnId};

    fn bot() -> BotId {
        BotId("test".into())
    }

    #[test]
    fn seq_is_gap_free_and_idempotent() {
        let s = Store::open_in_memory().unwrap();
        let id = s.create_session(&bot(), None).unwrap();
        let t = TurnId::new();
        let a = s
            .append(
                &id,
                &SessionEvent::UserMessage {
                    turn: t.clone(),
                    text: "a".into(),
                },
                Some("k1"),
            )
            .unwrap();
        let dup = s
            .append(
                &id,
                &SessionEvent::UserMessage {
                    turn: t.clone(),
                    text: "a".into(),
                },
                Some("k1"),
            )
            .unwrap();
        let b = s
            .append(
                &id,
                &SessionEvent::AssistantTextDelta {
                    turn: t,
                    text: "b".into(),
                },
                None,
            )
            .unwrap();
        assert_eq!((a.seq, a.duplicate), (1, false));
        assert_eq!((dup.seq, dup.duplicate), (1, true));
        assert_eq!((b.seq, b.duplicate), (2, false));
        assert_eq!(s.events_since(&id, 0).unwrap().len(), 2);
        assert_eq!(s.events_since(&id, 1).unwrap().len(), 1);
    }

    #[test]
    fn snapshot_and_status_track_the_log() {
        let s = Store::open_in_memory().unwrap();
        let id = s.create_session(&bot(), None).unwrap();
        let t = TurnId::new();
        s.append(
            &id,
            &SessionEvent::UserMessage {
                turn: t.clone(),
                text: "hi".into(),
            },
            None,
        )
        .unwrap();
        s.append(
            &id,
            &SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: "yo".into(),
            },
            None,
        )
        .unwrap();
        assert_eq!(s.list_sessions().unwrap()[0].status, SessionStatus::Running);
        s.append(&id, &SessionEvent::TurnCompleted { turn: t }, None)
            .unwrap();

        let (snap, seq) = s.snapshot(&id).unwrap();
        assert_eq!(seq, 3);
        assert_eq!(snap.status, SessionStatus::Idle);
        assert_eq!(snap.messages.len(), 2);
        assert_eq!(snap.messages[1].role, Role::Assistant);
    }

    #[test]
    fn unknown_session_is_not_found() {
        let s = Store::open_in_memory().unwrap();
        let err = s
            .append(&SessionId::new(), &SessionEvent::Resumed, None)
            .unwrap_err();
        assert!(matches!(err, StoreError::NotFound(_)));
    }

    #[test]
    fn persists_across_reopen_in_wal_mode() {
        let path = std::env::temp_dir().join(format!("wot-store-{}.db", SessionId::new()));
        let id = {
            let s = Store::open(&path).unwrap();
            let id = s.create_session(&bot(), None).unwrap();
            s.append(&id, &SessionEvent::Resumed, None).unwrap();
            id
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(s.events_since(&id, 0).unwrap().len(), 1);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
    }

    #[test]
    fn workspace_roundtrips_and_old_databases_are_migrated() {
        let s = Store::open_in_memory().unwrap();
        let id = s.create_session(&bot(), Some("/work/a")).unwrap();
        assert_eq!(
            s.session_info(&id).unwrap(),
            (bot(), Some("/work/a".into()))
        );
        assert_eq!(
            s.list_sessions().unwrap()[0].workspace.as_deref(),
            Some("/work/a")
        );
        assert!(matches!(
            s.session_info(&SessionId::new()),
            Err(StoreError::NotFound(_))
        ));

        // A database written before the workspace column existed.
        let path = std::env::temp_dir().join(format!("wot-mig-{}.db", SessionId::new()));
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, bot TEXT NOT NULL, status TEXT NOT NULL,
                    created_ms INTEGER NOT NULL, updated_ms INTEGER NOT NULL);
                 INSERT INTO sessions VALUES ('old', 'default', 'idle', 1, 1);",
            )
            .unwrap();
        }
        let s = Store::open(&path).unwrap();
        let list = s.list_sessions().unwrap();
        assert_eq!(
            (list[0].id.0.as_str(), list[0].workspace.clone()),
            ("old", None)
        );
        s.create_session(&bot(), Some("/x")).unwrap();
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
    }
}
