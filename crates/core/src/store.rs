//! Append-only SQLite (WAL) event log. The single source of truth.
//!
//! * `seq` is per-session, gap-free and monotonic (clients resume with `since_seq`).
//! * Appends are idempotent on `(session, idempotency_key)`.

use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use wot_protocol::{
    BotId, QueuedMessage, RunInfo, RunStatus, SessionEvent, SessionId, SessionSnapshot,
    SessionStatus, SessionSummary,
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

/// A snapshot, its `seq`, and the parsed log it was folded from.
pub type SnapshotWithEvents = (SessionSnapshot, u64, Vec<(u64, SessionEvent)>);

/// One of a single bot's sessions, for the `sessions` tool's `list` action.
/// Unlike [`SessionSummary`] (the UI list), the title is the first user
/// message's first line for every kind, and counts are included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotSession {
    pub id: SessionId,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub status: SessionStatus,
    pub created_ms: i64,
    pub updated_ms: i64,
    pub event_count: u64,
    pub user_message_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Appended {
    pub seq: u64,
    /// True when `idempotency_key` was already recorded; nothing was written.
    pub duplicate: bool,
}

pub struct Store {
    conn: Mutex<Connection>,
    /// Test-only count of full-log loads (`events_since`), so perf tests can
    /// assert the agent loop loads the log once per run, not once per step.
    #[cfg(test)]
    events_since_calls: std::sync::atomic::AtomicUsize,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
    id         TEXT PRIMARY KEY,
    bot        TEXT NOT NULL,
    status     TEXT NOT NULL,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL,
    workspace  TEXT,
    origin     TEXT,
    kind       TEXT
);
CREATE TABLE IF NOT EXISTS runs (
    id             TEXT PRIMARY KEY,
    bot            TEXT NOT NULL,
    kind           TEXT NOT NULL,
    job_id         TEXT,
    name           TEXT NOT NULL,
    task           TEXT NOT NULL,
    status         TEXT NOT NULL,
    report         TEXT NOT NULL DEFAULT '',
    session_id     TEXT,
    parent_session TEXT,
    started_ms     INTEGER NOT NULL,
    finished_ms    INTEGER
);
CREATE INDEX IF NOT EXISTS runs_job ON runs(job_id, started_ms);
CREATE INDEX IF NOT EXISTS runs_bot ON runs(bot, started_ms);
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
    let has_kind = conn
        .prepare("PRAGMA table_info(sessions)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<std::result::Result<Vec<_>, _>>()?
        .iter()
        .any(|c| c == "kind");
    if !has_kind {
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN kind TEXT;")?;
    }
    Ok(())
}

/// First line of the opening message, cut to a list-friendly length.
fn chat_title(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let mut title: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        title.push('…');
    }
    title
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

fn run_status_to_str(s: RunStatus) -> String {
    serde_json::to_value(s)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "failed".into())
}

fn run_status_from_str(s: &str) -> RunStatus {
    serde_json::from_value(serde_json::Value::String(s.to_owned())).unwrap_or(RunStatus::Failed)
}

fn status_from_str(s: &str) -> SessionStatus {
    serde_json::from_value(serde_json::Value::String(s.to_owned())).unwrap_or(SessionStatus::Idle)
}

/// The `kind` column value for a serialized event: its serde tag. Internally
/// tagged enums serialize the tag first, so the hot path is a prefix scan;
/// anything unexpected falls back to a full parse rather than guessing.
fn kind_tag(payload: &str) -> String {
    if let Some(rest) = payload.strip_prefix("{\"type\":\"")
        && let Some(end) = rest.find('"')
    {
        return rest[..end].to_owned();
    }
    serde_json::from_str::<serde_json::Value>(payload)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_owned))
        .unwrap_or_else(|| "unknown".into())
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
            #[cfg(test)]
            events_since_calls: std::sync::atomic::AtomicUsize::new(0),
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

    /// Create a quick chat (`kind = chat`) working in `workspace`.
    /// Its working directory is `<chats_root>/<session id>` (the caller creates it).
    pub fn create_chat_session(&self, bot: &BotId, chats_root: &Path) -> Result<SessionId> {
        let id = SessionId::new();
        let workspace = chats_root.join(&id.0);
        self.conn().execute(
            "INSERT INTO sessions (id, bot, status, created_ms, updated_ms, workspace, kind) VALUES (?1, ?2, ?3, ?4, ?4, ?5, 'chat')",
            params![
                id.0,
                bot.0,
                status_to_str(SessionStatus::Idle),
                now_ms(),
                workspace.to_string_lossy()
            ],
        )?;
        Ok(id)
    }

    /// Remove a session and its whole event log. Only for sessions nobody needs any more
    /// (an abandoned quick chat); returns whether a row existed.
    pub fn delete_session(&self, session: &SessionId) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM events WHERE session_id = ?1",
            params![session.0],
        )?;
        let n = tx.execute("DELETE FROM sessions WHERE id = ?1", params![session.0])?;
        tx.commit()?;
        Ok(n > 0)
    }

    /// Debug reset: erase every session, event and run row. The tables
    /// stay (and the connection stays open), so the daemon keeps serving;
    /// `VACUUM` reclaims the pages afterwards. Idempotent.
    pub fn wipe_all(&self) -> Result<()> {
        {
            let mut conn = self.conn();
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute("DELETE FROM events", [])?;
            tx.execute("DELETE FROM runs", [])?;
            tx.execute("DELETE FROM sessions", [])?;
            tx.commit()?;
        }
        // Best effort: reclaim space. Fails harmlessly for in-memory DBs.
        let _ = self.conn().execute_batch("VACUUM");
        Ok(())
    }

    /// Quick chats that never received a message, with their scratch directories.
    pub fn empty_chats(&self) -> Result<Vec<(SessionId, Option<String>)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT s.id, s.workspace FROM sessions s
             WHERE s.kind = 'chat'
               AND NOT EXISTS (SELECT 1 FROM events e WHERE e.session_id = s.id)",
        )?;
        let rows = stmt.query_map([], |r| Ok((SessionId(r.get(0)?), r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Mark a session as a sub-agent (`sub`) or job (`job`) run.
    pub fn set_session_kind(&self, session: &SessionId, kind: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE sessions SET kind = ?2 WHERE id = ?1",
            params![session.0, kind],
        )?;
        Ok(())
    }

    /// `sub` / `job` for sub-agent and job-run sessions, `None` for ordinary chats.
    pub fn session_kind(&self, session: &SessionId) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT kind FROM sessions WHERE id = ?1",
                params![session.0],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    pub fn create_run(&self, r: &RunInfo) -> Result<()> {
        self.conn().execute(
            "INSERT INTO runs (id, bot, kind, job_id, name, task, status, report, session_id, parent_session, started_ms, finished_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                r.id,
                r.bot,
                r.kind,
                r.job_id,
                r.name,
                r.task,
                run_status_to_str(r.status),
                r.report,
                r.session,
                r.parent_session,
                r.started_ms,
                r.finished_ms
            ],
        )?;
        Ok(())
    }

    pub fn finish_run(&self, id: &str, status: RunStatus, report: &str, now: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE runs SET status = ?2, report = ?3, finished_ms = ?4 WHERE id = ?1",
            params![id, run_status_to_str(status), report, now],
        )?;
        Ok(())
    }

    pub fn get_run(&self, id: &str) -> Result<Option<RunInfo>> {
        Ok(self
            .list_runs_where("WHERE id = ?1", params![id], 1)?
            .into_iter()
            .next())
    }

    /// Newest first. `job` and `bot` narrow the list.
    pub fn list_runs(
        &self,
        job: Option<&str>,
        bot: Option<&str>,
        limit: u32,
    ) -> Result<Vec<RunInfo>> {
        self.list_runs_where(
            "WHERE (?1 IS NULL OR job_id = ?1) AND (?2 IS NULL OR bot = ?2)",
            params![job, bot],
            limit,
        )
    }

    fn list_runs_where(
        &self,
        filter: &str,
        args: impl rusqlite::Params,
        limit: u32,
    ) -> Result<Vec<RunInfo>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT id, bot, kind, job_id, name, task, status, report, session_id, parent_session, started_ms, finished_ms
             FROM runs {filter} ORDER BY started_ms DESC, id DESC LIMIT {limit}"
        ))?;
        let rows = stmt.query_map(args, |r| {
            Ok(RunInfo {
                id: r.get(0)?,
                bot: r.get(1)?,
                kind: r.get(2)?,
                job_id: r.get(3)?,
                name: r.get(4)?,
                task: r.get(5)?,
                status: run_status_from_str(&r.get::<_, String>(6)?),
                report: r.get(7)?,
                session: r.get(8)?,
                parent_session: r.get(9)?,
                started_ms: r.get(10)?,
                finished_ms: r.get(11)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Keep only the newest `keep` runs of a job.
    pub fn prune_runs(&self, job_id: &str, keep: u32) -> Result<()> {
        self.conn().execute(
            "DELETE FROM runs WHERE job_id = ?1 AND id NOT IN
             (SELECT id FROM runs WHERE job_id = ?1 ORDER BY started_ms DESC, id DESC LIMIT ?2)",
            params![job_id, keep],
        )?;
        Ok(())
    }

    /// Runs left `running` by a daemon that died: they cannot finish any more.
    pub fn fail_orphaned_runs(&self, now: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE runs SET status = 'failed', report = 'interrupted: the daemon restarted', finished_ms = ?1
             WHERE status = 'running'",
            params![now],
        )?)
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

    /// The wot's main (user-visible) session: the newest ordinary session —
    /// no kind (not a quick chat or a sub/job run) and no origin (not a
    /// legacy peer session another wot opened). Bot-to-bot deliveries land
    /// here so the user can open the chat they already see (and approve).
    pub fn find_main_session(&self, bot: &BotId) -> Result<Option<SessionId>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT id FROM sessions WHERE bot = ?1 AND kind IS NULL AND origin IS NULL ORDER BY updated_ms DESC, id DESC LIMIT 1",
                params![bot.0],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(SessionId))
    }

    /// The session `bot` already has with `origin` as its sender, if any.
    /// Legacy peer sessions from before bot-to-bot deliveries moved to the
    /// target's main session; routing no longer creates or reuses these.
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
        // One serialization serves both the stored payload and the `kind`
        // column (previously `to_value` + `to_string` walked the event twice).
        let payload = serde_json::to_string(event)?;
        let kind = kind_tag(&payload);

        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        if let Some(key) = idempotency_key {
            let existing: Option<i64> = {
                let mut stmt = tx
                    .prepare_cached("SELECT seq FROM events WHERE session_id = ?1 AND idem = ?2")?;
                stmt.query_row(params![session.0, key], |r| r.get(0))
                    .optional()?
            };
            if let Some(seq) = existing {
                return Ok(Appended {
                    seq: seq as u64,
                    duplicate: true,
                });
            }
        }

        let current: String = {
            let mut stmt = tx.prepare_cached("SELECT status FROM sessions WHERE id = ?1")?;
            stmt.query_row(params![session.0], |r| r.get(0))
                .optional()?
                .ok_or_else(|| StoreError::NotFound(session.clone()))?
        };
        let next = state::next_status(status_from_str(&current), event);

        let seq: i64 = {
            let mut stmt = tx.prepare_cached(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM events WHERE session_id = ?1",
            )?;
            stmt.query_row(params![session.0], |r| r.get(0))?
        };
        let now = now_ms();
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO events (session_id, seq, ts_ms, kind, payload, idem) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            stmt.execute(params![session.0, seq, now, kind, payload, idempotency_key])?;
        }
        {
            let mut stmt = tx
                .prepare_cached("UPDATE sessions SET status = ?2, updated_ms = ?3 WHERE id = ?1")?;
            stmt.execute(params![session.0, status_to_str(next), now])?;
        }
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
        #[cfg(test)]
        self.events_since_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(self
            .events_since_timed(session, since)?
            .into_iter()
            .map(|(seq, _, ev)| (seq, ev))
            .collect())
    }

    /// Like [`Self::events_since`], but each event also carries its stored
    /// append time (`events.ts_ms`, stamped in `append`). Snapshot assembly
    /// uses this so history keeps real timestamps; the agent loop and other
    /// consumers keep the untimed shape above.
    pub fn events_since_timed(
        &self,
        session: &SessionId,
        since: u64,
    ) -> Result<Vec<(u64, i64, SessionEvent)>> {
        // Collect the raw payload strings under the lock, then release it
        // before JSON parsing (the expensive part) so appends are not
        // stalled behind it. Row order is preserved in the Vec.
        let rows: Vec<(i64, i64, String)> = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT seq, ts_ms, payload FROM events WHERE session_id = ?1 AND seq > ?2 ORDER BY seq",
            )?;
            let mapped = stmt.query_map(params![session.0, since as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            mapped.collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut out = Vec::with_capacity(rows.len());
        for (seq, ts_ms, payload) in rows {
            out.push((seq as u64, ts_ms, serde_json::from_str(&payload)?));
        }
        Ok(out)
    }

    /// Test-only: how many `events_since` loads this store has served.
    #[cfg(test)]
    pub fn events_since_calls_for_test(&self) -> usize {
        self.events_since_calls
            .load(std::sync::atomic::Ordering::SeqCst)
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
        let (snap, seq, _) = self.snapshot_with_events(session)?;
        Ok((snap, seq))
    }

    /// Like [`Self::snapshot`], but also returns the parsed log the snapshot
    /// was folded from, so a caller that needs the events (the daemon's
    /// usage enrichment) does not load and parse them all a second time.
    /// The events are the untimed `(seq, event)` pairs of
    /// [`Self::events_since`] over the whole log.
    pub fn snapshot_with_events(&self, session: &SessionId) -> Result<SnapshotWithEvents> {
        let bot: String = self
            .conn()
            .query_row(
                "SELECT bot FROM sessions WHERE id = ?1",
                params![session.0],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(session.clone()))?;
        let timed = self.events_since_timed(session, 0)?;
        let seq = timed.last().map(|(s, _, _)| *s).unwrap_or(0);
        let snap = state::fold_numbered_timed(
            session.clone(),
            BotId(bot),
            timed.iter().map(|(s, ts, e)| (*s, *ts, e)),
        );
        let events = timed.into_iter().map(|(s, _, e)| (s, e)).collect();
        Ok((snap, seq, events))
    }

    /// Text of the session's last assistant message in the active
    /// (post-`Rewound`) log — the same message a full snapshot fold ends
    /// with — without loading the whole log. `None` when the log has no
    /// assistant text (or no such session).
    ///
    /// A turn's deltas always merge into one message in the fold (tool
    /// events add no message, and a user message starts a new turn), so
    /// the last assistant message is the concatenation of the active
    /// deltas of the turn owning the latest active delta. The active
    /// window is fixed by the latest `Rewound`: `seq <= to_seq OR
    /// seq > rewound_seq`, mirroring the fold's pruning.
    pub fn last_assistant_text(&self, session: &SessionId) -> Result<Option<String>> {
        let conn = self.conn();
        let rewound: Option<(i64, i64)> = conn
            .query_row(
                "SELECT seq, json_extract(payload, '$.to_seq') FROM events
                 WHERE session_id = ?1 AND kind = 'rewound' ORDER BY seq DESC LIMIT 1",
                params![session.0],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        let (rewound_seq, kept_to) = rewound.unwrap_or((0, i64::MAX));
        let turn: Option<String> = conn
            .query_row(
                "SELECT json_extract(payload, '$.turn') FROM events
                 WHERE session_id = ?1 AND kind = 'assistant_text_delta'
                   AND (seq <= ?2 OR seq > ?3)
                 ORDER BY seq DESC LIMIT 1",
                params![session.0, kept_to, rewound_seq],
                |r| r.get(0),
            )
            .optional()?;
        let Some(turn) = turn else {
            return Ok(None);
        };
        let mut stmt = conn.prepare(
            "SELECT json_extract(payload, '$.text') FROM events
             WHERE session_id = ?1 AND kind = 'assistant_text_delta'
               AND json_extract(payload, '$.turn') = ?2
               AND (seq <= ?3 OR seq > ?4)
             ORDER BY seq",
        )?;
        let rows = stmt.query_map(params![session.0, turn, kept_to, rewound_seq], |r| {
            r.get::<_, String>(0)
        })?;
        let mut text = String::new();
        for row in rows {
            text.push_str(&row?);
        }
        Ok(Some(text))
    }

    /// Messages still waiting in the session's queue, oldest first — the
    /// same fold a snapshot performs (`MessageQueued` appends,
    /// `MessageDequeued` removes by id; `Rewound` does not prune the
    /// queue there either), but reading only the two queue kinds.
    pub fn queued_messages(&self, session: &SessionId) -> Result<Vec<QueuedMessage>> {
        let payloads: Vec<String> = {
            let conn = self.conn();
            let mut stmt = conn.prepare(
                "SELECT payload FROM events
                 WHERE session_id = ?1 AND kind IN ('message_queued', 'message_dequeued')
                 ORDER BY seq",
            )?;
            let rows = stmt.query_map(params![session.0], |r| r.get::<_, String>(0))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut queue: Vec<QueuedMessage> = Vec::new();
        for payload in &payloads {
            match serde_json::from_str::<SessionEvent>(payload)? {
                SessionEvent::MessageQueued { id, text } => queue.push(QueuedMessage { id, text }),
                SessionEvent::MessageDequeued { id, .. } => queue.retain(|q| q.id != id),
                _ => {}
            }
        }
        Ok(queue)
    }

    pub fn list_sessions(&self) -> Result<Vec<SessionSummary>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT s.id, s.bot, s.status, s.workspace, s.updated_ms, o.bot, s.kind,
                    CASE WHEN s.kind = 'chat' THEN
                      (SELECT json_extract(e.payload, '$.text') FROM events e
                        WHERE e.session_id = s.id AND e.kind = 'user_message'
                        ORDER BY e.seq LIMIT 1) END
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
                kind: r.get(6)?,
                title: r
                    .get::<_, Option<String>>(7)?
                    .map(|t| chat_title(&t))
                    .filter(|t| !t.is_empty()),
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// One bot's sessions only, newest first — the privacy boundary for the
    /// `sessions` tool lives here (and in its ownership check before reads):
    /// `bot` is enforced in SQL, never taken from the caller of the tool.
    /// `kind` narrows to one stored kind (`chat`/`sub`/`job`); `None` = all.
    pub fn list_sessions_for(
        &self,
        bot: &BotId,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotSession>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT s.id, s.status, s.kind, s.created_ms, s.updated_ms,
                    (SELECT json_extract(e.payload, '$.text') FROM events e
                      WHERE e.session_id = s.id AND e.kind = 'user_message'
                      ORDER BY e.seq LIMIT 1),
                    (SELECT COUNT(*) FROM events e WHERE e.session_id = s.id),
                    (SELECT COUNT(*) FROM events e WHERE e.session_id = s.id
                      AND e.kind = 'user_message')
             FROM sessions s
             WHERE s.bot = ?1 AND (?2 IS NULL OR s.kind = ?2)
             ORDER BY s.updated_ms DESC, s.id DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![
                bot.0,
                kind,
                i64::try_from(limit.clamp(1, 500)).unwrap_or(50)
            ],
            |r| {
                Ok(BotSession {
                    id: SessionId(r.get(0)?),
                    status: status_from_str(&r.get::<_, String>(1)?),
                    kind: r.get(2)?,
                    created_ms: r.get(3)?,
                    updated_ms: r.get(4)?,
                    title: r
                        .get::<_, Option<String>>(5)?
                        .map(|t| chat_title(&t))
                        .filter(|t| !t.is_empty()),
                    event_count: r.get::<_, i64>(6)? as u64,
                    user_message_count: r.get::<_, i64>(7)? as u64,
                })
            },
        )?;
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
    fn quick_chats_have_a_kind_a_title_and_can_be_swept_when_empty() {
        let s = Store::open_in_memory().unwrap();
        let root = Path::new("/data/chats");
        let empty = s.create_chat_session(&bot(), root).unwrap();
        let used = s.create_chat_session(&bot(), root).unwrap();
        let plain = s.create_session(&bot(), None).unwrap();
        s.append(
            &used,
            &SessionEvent::UserMessage {
                turn: TurnId::new(),
                text: "\n  plan my week\nsecond line".into(),
            },
            None,
        )
        .unwrap();

        assert_eq!(s.session_kind(&used).unwrap().as_deref(), Some("chat"));
        let (_, ws) = s.session_info(&used).unwrap();
        assert_eq!(ws.unwrap(), format!("/data/chats/{}", used.0));
        let list = s.list_sessions().unwrap();
        let title = |id: &SessionId| list.iter().find(|x| x.id == *id).unwrap().title.clone();
        assert_eq!(title(&used).as_deref(), Some("plan my week"));
        assert_eq!(title(&empty), None);
        assert_eq!(title(&plain), None);

        let swept: Vec<_> = s
            .empty_chats()
            .unwrap()
            .into_iter()
            .map(|(i, _)| i)
            .collect();
        assert_eq!(swept, std::slice::from_ref(&empty));
        assert!(s.delete_session(&empty).unwrap());
        assert!(!s.delete_session(&empty).unwrap());
        assert!(s.snapshot(&empty).is_err());
    }

    #[test]
    fn find_main_session_ignores_chats_runs_and_peer_origins_and_picks_newest() {
        let s = Store::open_in_memory().unwrap();
        let other = BotId("other".into());

        // None -> the caller creates a main, which then is found.
        assert_eq!(s.find_main_session(&bot()).unwrap(), None);

        // Everything that is not a main: a quick chat, sub/job runs, and a
        // peer session another wot opened (origin set).
        let chat = s
            .create_chat_session(&bot(), Path::new("/data/chats"))
            .unwrap();
        let sub = s.create_session(&bot(), None).unwrap();
        s.set_session_kind(&sub, "sub").unwrap();
        let job = s.create_session(&bot(), None).unwrap();
        s.set_session_kind(&job, "job").unwrap();
        let sender = s.create_session(&other, None).unwrap();
        let peer = s.create_session_from(&bot(), None, Some(&sender)).unwrap();
        let _ = (chat, sub, job, peer);
        assert_eq!(
            s.find_main_session(&bot()).unwrap(),
            None,
            "chats, runs and peer-origin sessions are not mains"
        );

        let main = s.create_session(&bot(), None).unwrap();
        assert_eq!(s.find_main_session(&bot()).unwrap(), Some(main.clone()));

        // Newest updated wins (stamps set directly: creation order can land
        // in the same millisecond).
        let newer = s.create_session(&bot(), None).unwrap();
        {
            let conn = s.conn();
            conn.execute(
                "UPDATE sessions SET updated_ms = 100 WHERE id = ?1",
                params![main.0],
            )
            .unwrap();
            conn.execute(
                "UPDATE sessions SET updated_ms = 200 WHERE id = ?1",
                params![newer.0],
            )
            .unwrap();
        }
        assert_eq!(s.find_main_session(&bot()).unwrap(), Some(newer));
        // Another wot's main is its own.
        assert_eq!(s.find_main_session(&other).unwrap(), Some(sender));
    }

    #[test]
    fn list_sessions_for_is_bot_scoped_with_titles_and_counts() {
        let s = Store::open_in_memory().unwrap();
        let ada = BotId("ada".into());
        let bob = BotId("bob".into());
        let mine = s.create_session(&ada, None).unwrap();
        let theirs = s.create_session(&bob, None).unwrap();
        s.append(
            &mine,
            &SessionEvent::UserMessage {
                turn: TurnId::new(),
                text: "  plan the migration\nsecond line".into(),
            },
            None,
        )
        .unwrap();
        s.append(&mine, &SessionEvent::Resumed, None).unwrap();
        s.append(
            &theirs,
            &SessionEvent::UserMessage {
                turn: TurnId::new(),
                text: "bob only".into(),
            },
            None,
        )
        .unwrap();

        let got = s.list_sessions_for(&ada, None, 10).unwrap();
        assert_eq!(got.len(), 1, "bob's session is not ada's: {got:?}");
        assert_eq!(got[0].id, mine);
        assert_eq!(got[0].title.as_deref(), Some("plan the migration"));
        assert_eq!(got[0].event_count, 2);
        assert_eq!(got[0].user_message_count, 1);
        assert!(got[0].created_ms > 0 && got[0].updated_ms >= got[0].created_ms);

        s.set_session_kind(&mine, "chat").unwrap();
        assert_eq!(s.list_sessions_for(&ada, Some("sub"), 10).unwrap().len(), 0);
        assert_eq!(
            s.list_sessions_for(&ada, Some("chat"), 10).unwrap().len(),
            1
        );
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
    fn snapshot_and_timed_events_carry_stored_timestamps() {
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
        s.append(&id, &SessionEvent::TurnCompleted { turn: t }, None)
            .unwrap();

        let timed = s.events_since_timed(&id, 0).unwrap();
        assert_eq!(timed.len(), 3);
        assert!(timed.iter().all(|(_, ts, _)| *ts > 0));
        assert!(timed.windows(2).all(|w| w[0].1 <= w[1].1));

        let (snap, _) = s.snapshot(&id).unwrap();
        assert_eq!(snap.messages[0].ts_ms, timed[0].1);
        // Completion ts (third event), not the last delta's.
        assert_eq!(snap.messages[1].ts_ms, timed[2].1);
        assert!(snap.messages[1].ts_ms >= snap.messages[0].ts_ms);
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

    fn compacted(method: wot_protocol::CompactMethod, frames: Vec<String>) -> SessionEvent {
        SessionEvent::Compacted {
            method,
            summary: "guide".into(),
            first_kept_seq: 1,
            tokens_before: 9_000,
            tokens_after: 2_000,
            files_read: vec![],
            files_modified: vec![],
            frames,
            archive: "the full archive".into(),
            saved_memories: 1,
            focus: None,
            manual: false,
        }
    }

    #[test]
    fn snapshot_with_events_matches_snapshot_and_the_log() {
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
        s.append(&id, &SessionEvent::TurnCompleted { turn: t }, None)
            .unwrap();

        let (snap, seq) = s.snapshot(&id).unwrap();
        let (snap2, seq2, events) = s.snapshot_with_events(&id).unwrap();
        assert_eq!(seq, seq2);
        assert_eq!(
            serde_json::to_string(&snap).unwrap(),
            serde_json::to_string(&snap2).unwrap(),
            "snapshot JSON is identical with or without the threaded events"
        );
        assert_eq!(events, s.events_since(&id, 0).unwrap());
    }

    #[test]
    fn kind_column_matches_the_serde_tag_and_frames_survive_in_the_db() {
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
        s.append(&id, &SessionEvent::Resumed, None).unwrap();
        s.append(
            &id,
            &compacted(
                wot_protocol::CompactMethod::Snap,
                vec!["QUJD".repeat(100), "REVG".repeat(100)],
            ),
            None,
        )
        .unwrap();

        // Scoped so the connection guard drops before `events_since` below
        // locks it again (the store mutex is not reentrant).
        let rows: Vec<(String, String)> = {
            let conn = s.conn();
            let mut stmt = conn
                .prepare("SELECT kind, payload FROM events WHERE session_id = ?1 ORDER BY seq")
                .unwrap();
            stmt.query_map(params![id.0], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<std::result::Result<_, _>>()
                .unwrap()
        };
        for (kind, payload) in &rows {
            let tag = serde_json::from_str::<serde_json::Value>(payload).unwrap()["type"]
                .as_str()
                .unwrap()
                .to_owned();
            assert_eq!(&tag, kind, "kind column must track the payload tag");
        }

        // The model-facing reload keeps the full snap payload.
        let events = s.events_since(&id, 0).unwrap();
        match &events[2].1 {
            SessionEvent::Compacted {
                frames, archive, ..
            } => {
                assert_eq!(frames.len(), 2);
                assert!(frames.iter().all(|f| f.len() == 400));
                assert_eq!(archive, "the full archive");
            }
            other => panic!("expected compacted, got {other:?}"),
        }
    }

    #[test]
    fn last_assistant_text_matches_the_fold_on_a_mixed_log() {
        let s = Store::open_in_memory().unwrap();
        let id = s.create_session(&bot(), None).unwrap();
        let (t1, t2, t3) = (TurnId::new(), TurnId::new(), TurnId::new());
        let say = |turn: &TurnId, text: &str| SessionEvent::AssistantTextDelta {
            turn: turn.clone(),
            text: text.into(),
        };
        s.append(
            &id,
            &SessionEvent::UserMessage {
                turn: t1.clone(),
                text: "hi".into(),
            },
            None,
        )
        .unwrap(); // 1
        s.append(&id, &say(&t1, "@bob hel"), None).unwrap(); // 2
        s.append(&id, &say(&t1, "lo"), None).unwrap(); // 3
        s.append(
            &id,
            &SessionEvent::MessageQueued {
                id: "q1".into(),
                text: "later".into(),
            },
            None,
        )
        .unwrap(); // 4
        s.append(
            &id,
            &compacted(wot_protocol::CompactMethod::Summary, vec![]),
            None,
        )
        .unwrap(); // 5
        s.append(
            &id,
            &SessionEvent::UserMessage {
                turn: t2.clone(),
                text: "again".into(),
            },
            None,
        )
        .unwrap(); // 6
        s.append(&id, &say(&t2, "bad answer"), None).unwrap(); // 7
        s.append(&id, &SessionEvent::TurnCompleted { turn: t2 }, None)
            .unwrap(); // 8
        // Rewind away the second turn: the fold's last assistant text is t1's.
        s.append(&id, &SessionEvent::Rewound { to_seq: 3 }, None)
            .unwrap(); // 9

        let fold_last = |s: &Store| {
            let events = s.events_since(&id, 0).unwrap();
            let snap =
                state::fold_numbered(id.clone(), bot(), events.iter().map(|(seq, e)| (*seq, e)));
            snap.messages
                .iter()
                .rev()
                .find(|m| m.role == Role::Assistant)
                .map(|m| m.text.clone())
        };
        assert_eq!(fold_last(&s).as_deref(), Some("@bob hello"));
        assert_eq!(
            s.last_assistant_text(&id).unwrap().as_deref(),
            fold_last(&s).as_deref()
        );

        // A fresh delta after the rewind becomes the new last message.
        s.append(&id, &say(&t3, "fresh"), None).unwrap(); // 10
        assert_eq!(
            s.last_assistant_text(&id).unwrap().as_deref(),
            fold_last(&s).as_deref()
        );
        assert_eq!(
            s.last_assistant_text(&id).unwrap().as_deref(),
            Some("fresh")
        );

        // No assistant text anywhere: None, for known and unknown sessions.
        let empty = s.create_session(&bot(), None).unwrap();
        assert_eq!(s.last_assistant_text(&empty).unwrap(), None);
        assert_eq!(s.last_assistant_text(&SessionId::new()).unwrap(), None);
    }

    #[test]
    fn queued_messages_matches_the_fold_including_rewinds() {
        let s = Store::open_in_memory().unwrap();
        let id = s.create_session(&bot(), None).unwrap();
        let queued = |id_: &str, text: &str| SessionEvent::MessageQueued {
            id: id_.into(),
            text: text.into(),
        };
        s.append(&id, &queued("q1", "one"), None).unwrap(); // 1
        s.append(&id, &queued("q2", "two"), None).unwrap(); // 2
        s.append(
            &id,
            &SessionEvent::MessageDequeued {
                id: "q1".into(),
                sent: true,
            },
            None,
        )
        .unwrap(); // 3
        s.append(
            &id,
            &compacted(wot_protocol::CompactMethod::Summary, vec![]),
            None,
        )
        .unwrap(); // 4
        // The snapshot fold does not prune the queue on rewind; the helper
        // must agree (queue is still [q2] here).
        s.append(&id, &SessionEvent::Rewound { to_seq: 1 }, None)
            .unwrap(); // 5

        assert_eq!(
            s.queued_messages(&id).unwrap(),
            s.snapshot(&id).unwrap().0.queue
        );
        assert_eq!(
            s.queued_messages(&id).unwrap()[0].text,
            "two",
            "only q2 remains"
        );

        s.append(
            &id,
            &SessionEvent::MessageDequeued {
                id: "q2".into(),
                sent: false,
            },
            None,
        )
        .unwrap();
        assert!(s.queued_messages(&id).unwrap().is_empty());
        assert!(s.queued_messages(&SessionId::new()).unwrap().is_empty());
    }
}
