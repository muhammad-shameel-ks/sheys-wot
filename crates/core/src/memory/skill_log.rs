//! The skill change log and usage counters (stored beside the memories).

use std::collections::HashMap;

use rusqlite::{OptionalExtension, params, params_from_iter};

use super::{GLOBAL, MemoryStore, Result};
use crate::skills::{Change, ChangeKind, Outcome, Scope, Stats, StatsByKey};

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
    source       TEXT,
    base_wins    INTEGER NOT NULL DEFAULT 0,
    base_fails   INTEGER NOT NULL DEFAULT 0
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

/// Columns added after the first release. Each runs once; a failure means it already exists.
pub(super) const MIGRATIONS: [&str; 2] = [
    "ALTER TABLE skill_changes ADD COLUMN base_wins INTEGER NOT NULL DEFAULT 0",
    "ALTER TABLE skill_changes ADD COLUMN base_fails INTEGER NOT NULL DEFAULT 0",
];

const COLS: &str = "id, bot, name, scope, kind, description, body, previous, reason, reverted, \
                    created_ms, source, base_wins, base_fails";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Change> {
    let scope: String = r.get(3)?;
    let kind: String = r.get(4)?;
    Ok(Change {
        id: r.get(0)?,
        bot: r.get(1)?,
        name: r.get(2)?,
        scope: Scope::parse(&scope),
        kind: match kind.as_str() {
            "update" => ChangeKind::Update,
            "archive" => ChangeKind::Archive,
            _ => ChangeKind::Create,
        },
        description: r.get(5)?,
        body: r.get(6)?,
        previous: r.get(7)?,
        reason: r.get(8)?,
        reverted: r.get::<_, i64>(9)? != 0,
        created_ms: r.get(10)?,
        source: r.get(11)?,
        base_wins: r.get(12)?,
        base_fails: r.get(13)?,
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
        // The skill's ratings right now, so a later review can tell whether the change helped.
        let owner = match scope {
            Scope::Wot => bot,
            Scope::Shared => GLOBAL,
        };
        let (base, _) = self.get_stats(owner, name)?;
        let conn = self.conn();
        conn.execute(
            "INSERT INTO skill_changes
               (bot,name,scope,kind,description,body,previous,reason,created_ms,source,base_wins,base_fails)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                bot,
                name,
                scope.as_str(),
                kind.as_str(),
                description,
                body,
                previous,
                reason,
                now,
                source,
                base.wins,
                base.fails
            ],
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

    /// Un-reverted creates/updates made by the background review or dream pass, newest first.
    pub fn passive_changes(&self, bot: &str, since_ms: i64) -> Result<Vec<Change>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLS} FROM skill_changes
             WHERE (bot=?1 OR scope='shared') AND reverted=0 AND created_ms>?2
               AND kind IN ('create','update') AND source IN ('review','dream')
             ORDER BY id DESC"
        ))?;
        let rows = stmt.query_map(params![bot, since_ms], row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn changes_since(&self, bot: &str, since_ms: i64) -> Result<u32> {
        Ok(self.conn().query_row(
            "SELECT COUNT(*) FROM skill_changes WHERE bot=?1 AND created_ms>?2",
            params![bot, since_ms],
            |r| r.get(0),
        )?)
    }

    /// Append a note to a change's reason (e.g. why it was reverted automatically).
    pub fn append_reason(&self, id: i64, note: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE skill_changes SET reason = reason || ?2 WHERE id=?1",
            params![id, note],
        )?;
        Ok(())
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
                "SELECT loads, wins, fails, last_note, last_used_ms
                 FROM skill_stats WHERE owner=?1 AND name=?2",
                params![owner, name],
                |r| {
                    Ok((
                        Stats {
                            loads: r.get(0)?,
                            wins: r.get(1)?,
                            fails: r.get(2)?,
                            last_used_ms: r.get(4)?,
                        },
                        r.get(3)?,
                    ))
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    /// Counters for many `(owner, name)` keys in one query (missing keys are
    /// simply absent): the skill-index pass asks about every skill at once
    /// instead of one query (and one filesystem scope check) per skill.
    pub fn get_stats_bulk(&self, keys: &[(String, String)]) -> Result<StatsByKey> {
        let mut out = HashMap::with_capacity(keys.len());
        if keys.is_empty() {
            return Ok(out);
        }
        // Bind every key as parameters (never interpolated): (owner, name)
        // row values against a VALUES list built from placeholders only.
        let placeholders = keys.iter().map(|_| "(?,?)").collect::<Vec<_>>().join(",");
        let flat: Vec<&str> = keys
            .iter()
            .flat_map(|(o, n)| [o.as_str(), n.as_str()])
            .collect();
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT owner, name, loads, wins, fails, last_note, last_used_ms
             FROM skill_stats WHERE (owner, name) IN (VALUES {placeholders})"
        ))?;
        let rows = stmt.query_map(params_from_iter(flat), |r| {
            Ok((
                (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                (
                    Stats {
                        loads: r.get(2)?,
                        wins: r.get(3)?,
                        fails: r.get(4)?,
                        last_used_ms: r.get(6)?,
                    },
                    r.get::<_, Option<String>>(5)?,
                ),
            ))
        })?;
        for row in rows {
            let (key, stats) = row?;
            out.insert(key, stats);
        }
        Ok(out)
    }

    /// How many messages wait to be dreamed over, and when the newest arrived.
    pub fn undigested_summary(&self, bot: &str) -> Result<(u32, i64)> {
        Ok(self.conn().query_row(
            "SELECT COUNT(*), COALESCE(MAX(ts_ms), 0) FROM messages WHERE bot=?1 AND digested=0",
            params![bot],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
}
