//! The skill change log and usage counters (stored beside the memories).

use rusqlite::{OptionalExtension, params};

use super::{MemoryStore, Result};
use crate::skills::{Change, ChangeKind, Outcome, Scope, Stats};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS skill_changes (
    id           INTEGER PRIMARY KEY,
    bot          TEXT NOT NULL,
    name         TEXT NOT NULL,
    scope        TEXT NOT NULL,
    kind         TEXT NOT NULL,
    description  TEXT NOT NULL,
    body         TEXT NOT NULL,
    previous     TEXT,
    reason       TEXT NOT NULL,
    reverted     INTEGER NOT NULL DEFAULT 0,
    created_ms   INTEGER NOT NULL,
    source       TEXT
);
CREATE INDEX IF NOT EXISTS skill_changes_bot ON skill_changes(bot, created_ms);
CREATE TABLE IF NOT EXISTS skill_stats (
    owner        TEXT NOT NULL,
    name         TEXT NOT NULL,
    loads        INTEGER NOT NULL DEFAULT 0,
    wins         INTEGER NOT NULL DEFAULT 0,
    fails        INTEGER NOT NULL DEFAULT 0,
    last_note    TEXT,
    last_used_ms INTEGER,
    PRIMARY KEY (owner, name)
);
";

const COLS: &str =
    "id, bot, name, scope, kind, description, body, previous, reason, reverted, created_ms, source";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Change> {
    let scope: String = r.get(3)?;
    let kind: String = r.get(4)?;
    Ok(Change {
        id: r.get(0)?,
        bot: r.get(1)?,
        name: r.get(2)?,
        scope: Scope::parse(&scope),
        kind: if kind == "update" {
            ChangeKind::Update
        } else {
            ChangeKind::Create
        },
        description: r.get(5)?,
        body: r.get(6)?,
        previous: r.get(7)?,
        reason: r.get(8)?,
        reverted: r.get::<_, i64>(9)? != 0,
        created_ms: r.get(10)?,
        source: r.get(11)?,
    })
}

impl MemoryStore {
    #[allow(clippy::too_many_arguments)]
    pub fn add_change(
        &self,
        bot: &str,
        name: &str,
        scope: Scope,
        kind: ChangeKind,
        description: &str,
        body: &str,
        previous: Option<&str>,
        reason: &str,
        source: Option<&str>,
        now: i64,
    ) -> Result<Change> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO skill_changes (bot,name,scope,kind,description,body,previous,reason,created_ms,source)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![bot, name, scope.as_str(), kind.as_str(), description, body, previous, reason, now, source],
        )?;
        let id = conn.last_insert_rowid();
        Ok(conn.query_row(
            &format!("SELECT {COLS} FROM skill_changes WHERE id=?1"),
            params![id],
            row,
        )?)
    }

    pub fn get_change(&self, id: i64) -> Result<Option<Change>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM skill_changes WHERE id=?1"),
                params![id],
                row,
            )
            .optional()?)
    }

    /// Newest first: this wot's changes plus changes to shared skills by anyone.
    pub fn list_changes(&self, bot: &str, limit: usize) -> Result<Vec<Change>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLS} FROM skill_changes WHERE bot=?1 OR scope='shared' ORDER BY id DESC LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![bot, i64::try_from(limit).unwrap_or(50)], row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn changes_since(&self, bot: &str, since_ms: i64) -> Result<u32> {
        Ok(self.conn().query_row(
            "SELECT COUNT(*) FROM skill_changes WHERE bot=?1 AND created_ms>?2",
            params![bot, since_ms],
            |r| r.get(0),
        )?)
    }

    pub fn mark_reverted(&self, id: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE skill_changes SET reverted=1 WHERE id=?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn bump_stats(
        &self,
        owner: &str,
        name: &str,
        what: Outcome,
        note: Option<&str>,
    ) -> Result<()> {
        let now = super::now_ms();
        let (l, w, f) = match what {
            Outcome::Load => (1, 0, 0),
            Outcome::Win => (0, 1, 0),
            Outcome::Fail => (0, 0, 1),
        };
        self.conn().execute(
            "INSERT INTO skill_stats (owner,name,loads,wins,fails,last_note,last_used_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(owner,name) DO UPDATE SET
               loads=loads+?3, wins=wins+?4, fails=fails+?5,
               last_note=COALESCE(?6, last_note), last_used_ms=?7",
            params![owner, name, l, w, f, note, now],
        )?;
        Ok(())
    }

    /// Counters plus the most recent note (what went wrong, usually).
    pub fn get_stats(&self, owner: &str, name: &str) -> Result<(Stats, Option<String>)> {
        Ok(self
            .conn()
            .query_row(
                "SELECT loads, wins, fails, last_note FROM skill_stats WHERE owner=?1 AND name=?2",
                params![owner, name],
                |r| {
                    Ok((
                        Stats {
                            loads: r.get(0)?,
                            wins: r.get(1)?,
                            fails: r.get(2)?,
                        },
                        r.get(3)?,
                    ))
                },
            )
            .optional()?
            .unwrap_or_default())
    }
}
