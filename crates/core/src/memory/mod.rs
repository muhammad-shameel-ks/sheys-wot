//! Long-term memory for wots.
//!
//! Three layers, all namespaced per wot:
//!
//! 1. **Core blocks** (`blocks`): two small capped Markdown files (`USER.md`, `MEMORY.md`) that are
//!    always in the system prompt, frozen per session so provider prompt caching keeps working.
//! 2. **Archival memories** (this module): facts, preferences, procedures and episodes in SQLite,
//!    searched with FTS5/BM25 (optionally fused with embeddings via reciprocal rank fusion) and
//!    re-ranked by recency decay, importance and how often they were useful. A newer fact
//!    *supersedes* an older one instead of contradicting it; nothing is ever silently deleted.
//! 3. **Transcript index**: every message of every session, searchable ("did we discuss X?") and
//!    the raw material for the idle-time `dream` pass (`dream`).
//!
//! Everything recalled is *data*, never instructions; the tool layer labels it that way.

pub mod blocks;
pub mod dream;
pub mod git;
pub mod recall;
pub mod skill_log;

use std::path::Path;
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;

use rusqlite::{Connection, OptionalExtension, params};

/// Turns text into a vector for semantic recall. Optional: without one, recall is keyword (BM25)
/// only. Implementations should return `None` on failure so memory keeps working offline.
pub trait Embedder: Send + Sync {
    fn embed<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Option<Vec<f32>>>;
}

/// The `(name, description)` index a session's system prompt was built with, shared with the agent.
pub type KnownSkills = Arc<std::sync::Mutex<Vec<(String, String)>>>;

/// Everything the `memory` tool needs for one wot and one session.
#[derive(Clone)]
pub struct MemoryCtx {
    pub store: Arc<MemoryStore>,
    pub blocks: blocks::Blocks,
    pub skills: crate::skills::Skills,
    pub bot: String,
    pub session: String,
    pub embedder: Option<Arc<dyn Embedder>>,
    /// The skill index this session's system prompt was built with; when the real index drifts
    /// from it, the difference is attached to the next user message (see `SkillsChanged`).
    pub known_skills: Option<KnownSkills>,
    /// A sub-agent may look things up (recall, load skills) but not change anything.
    pub read_only: bool,
}

impl std::fmt::Debug for MemoryCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryCtx")
            .field("bot", &self.bot)
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

/// `YYYY-MM-DD` (UTC) for a millisecond timestamp.
pub fn fmt_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mth = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mth <= 2 { y + 1 } else { y };
    format!("{y:04}-{mth:02}-{d:02}")
}

/// The `bot` value of memories shared by every wot (not a valid wot name).
pub const GLOBAL: &str = "*";

pub type Result<T> = std::result::Result<T, MemoryError>;

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("memory database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("{0}")]
    Invalid(String),
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

const MAX_TEXT_CHARS: usize = 2000;
const MAX_TAGS: usize = 8;
const DAY_MS: f64 = 86_400_000.0;
/// Reciprocal-rank-fusion constant (the standard value).
const RRF_K: f64 = 60.0;
const CANDIDATES: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A durable statement about the world or the user's setup.
    Fact,
    Preference,
    /// How to do something ("deploys go through `just ship`").
    Procedure,
    /// Something that happened. Decays with time; the others do not.
    Episode,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Fact => "fact",
            Kind::Preference => "preference",
            Kind::Procedure => "procedure",
            Kind::Episode => "episode",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "fact" => Kind::Fact,
            "preference" => Kind::Preference,
            "procedure" => Kind::Procedure,
            "episode" => Kind::Episode,
            _ => return None,
        })
    }

    /// Half-life in days; `None` means the memory does not fade.
    fn half_life_days(self) -> Option<f64> {
        match self {
            Kind::Episode => Some(30.0),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    pub id: i64,
    pub bot: String,
    pub kind: Kind,
    pub text: String,
    pub tags: Vec<String>,
    pub importance: u8,
    pub created_ms: i64,
    pub updated_ms: i64,
    pub last_used_ms: Option<i64>,
    pub use_count: u32,
    pub superseded_by: Option<i64>,
    pub forgotten: bool,
    pub source_session: Option<String>,
}

impl Memory {
    /// Shared by every wot rather than private to one.
    pub fn is_global(&self) -> bool {
        self.bot == GLOBAL
    }
}

#[derive(Debug, Clone, Default)]
pub struct NewMemory {
    /// Share with every wot (facts about the user) instead of keeping it private.
    pub global: bool,
    pub kind: Option<Kind>,
    pub text: String,
    pub tags: Vec<String>,
    /// 1 (trivia) to 5 (critical); defaults to 3.
    pub importance: Option<u8>,
    pub source_session: Option<String>,
    /// Older memories this one replaces.
    pub supersedes: Vec<i64>,
    pub embedding: Option<Vec<f32>>,
}

#[derive(Debug, Clone)]
pub struct Added {
    pub id: i64,
    /// An identical active memory already existed; it was refreshed instead of duplicated.
    pub duplicate: bool,
    pub superseded: Vec<i64>,
    /// Active memories that look related, so the caller can reconcile contradictions.
    pub related: Vec<Memory>,
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub memory: Memory,
    pub score: f64,
}

#[derive(Debug, Clone, Default)]
pub struct SearchOpts<'a> {
    pub limit: usize,
    /// Also return memories that were superseded (the history of a fact).
    pub include_history: bool,
    pub embedding: Option<&'a [f32]>,
}

#[derive(Debug, Clone)]
pub struct MessageHit {
    pub session: String,
    pub turn: String,
    pub role: String,
    pub text: String,
    pub ts_ms: i64,
}

#[derive(Debug, Clone)]
pub struct StoredMessage {
    pub id: i64,
    pub session: String,
    pub role: String,
    pub text: String,
    pub ts_ms: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub active: u32,
    pub superseded: u32,
    pub messages: u32,
    pub undigested: u32,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS memories (
    id             INTEGER PRIMARY KEY,
    bot            TEXT NOT NULL,
    kind           TEXT NOT NULL,
    text           TEXT NOT NULL,
    tags           TEXT NOT NULL DEFAULT '',
    importance     INTEGER NOT NULL DEFAULT 3,
    created_ms     INTEGER NOT NULL,
    updated_ms     INTEGER NOT NULL,
    last_used_ms   INTEGER,
    use_count      INTEGER NOT NULL DEFAULT 0,
    superseded_by  INTEGER,
    forgotten_ms   INTEGER,
    source_session TEXT,
    embedding      BLOB
);
CREATE INDEX IF NOT EXISTS memories_bot ON memories(bot, superseded_by, forgotten_ms);
CREATE VIRTUAL TABLE IF NOT EXISTS memories_fts USING fts5(
    text, tags, content='memories', content_rowid='id', tokenize='porter unicode61'
);
CREATE TRIGGER IF NOT EXISTS memories_ai AFTER INSERT ON memories BEGIN
    INSERT INTO memories_fts(rowid, text, tags) VALUES (new.id, new.text, new.tags);
END;
CREATE TRIGGER IF NOT EXISTS memories_ad AFTER DELETE ON memories BEGIN
    INSERT INTO memories_fts(memories_fts, rowid, text, tags) VALUES ('delete', old.id, old.text, old.tags);
END;
CREATE TRIGGER IF NOT EXISTS memories_au AFTER UPDATE OF text, tags ON memories BEGIN
    INSERT INTO memories_fts(memories_fts, rowid, text, tags) VALUES ('delete', old.id, old.text, old.tags);
    INSERT INTO memories_fts(rowid, text, tags) VALUES (new.id, new.text, new.tags);
END;

CREATE TABLE IF NOT EXISTS messages (
    id        INTEGER PRIMARY KEY,
    bot       TEXT NOT NULL,
    session   TEXT NOT NULL,
    turn      TEXT NOT NULL,
    role      TEXT NOT NULL,
    text      TEXT NOT NULL,
    ts_ms     INTEGER NOT NULL,
    digested  INTEGER NOT NULL DEFAULT 0,
    UNIQUE (session, turn, role)
);
CREATE INDEX IF NOT EXISTS messages_bot ON messages(bot, digested, ts_ms);
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    text, content='messages', content_rowid='id', tokenize='porter unicode61'
);
CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;
CREATE TRIGGER IF NOT EXISTS messages_au AFTER UPDATE OF text ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO messages_fts(rowid, text) VALUES (new.id, new.text);
END;
";

const MEMORY_COLS: &str = "id, bot, kind, text, tags, importance, created_ms, updated_ms, \
     last_used_ms, use_count, superseded_by, forgotten_ms, source_session";

fn row_to_memory(r: &rusqlite::Row<'_>) -> rusqlite::Result<Memory> {
    let tags: String = r.get(4)?;
    Ok(Memory {
        id: r.get(0)?,
        bot: r.get(1)?,
        kind: Kind::parse(&r.get::<_, String>(2)?).unwrap_or(Kind::Fact),
        text: r.get(3)?,
        tags: tags.split_whitespace().map(str::to_owned).collect(),
        importance: u8::try_from(r.get::<_, i64>(5)?).unwrap_or(3),
        created_ms: r.get(6)?,
        updated_ms: r.get(7)?,
        last_used_ms: r.get(8)?,
        use_count: u32::try_from(r.get::<_, i64>(9)?).unwrap_or(0),
        superseded_by: r.get(10)?,
        forgotten: r.get::<_, Option<i64>>(11)?.is_some(),
        source_session: r.get(12)?,
    })
}

/// Turn free text into a safe FTS5 query: quoted terms joined with OR (BM25 weighs them).
/// Returns `None` when nothing searchable is left.
fn fts_query(text: &str) -> Option<String> {
    let mut terms: Vec<String> = Vec::new();
    for raw in text.split(|c: char| !c.is_alphanumeric()) {
        let t = raw.to_lowercase();
        if t.is_empty() || (t.chars().count() < 2 && !t.chars().all(|c| c.is_ascii_digit())) {
            continue;
        }
        if !terms.contains(&t) {
            terms.push(t);
        }
        if terms.len() >= 16 {
            break;
        }
    }
    if terms.is_empty() {
        None
    } else {
        Some(
            terms
                .iter()
                .map(|t| format!("\"{t}\""))
                .collect::<Vec<_>>()
                .join(" OR "),
        )
    }
}

fn encode_vec(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn decode_vec(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

fn cosine(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (f64::from(*x), f64::from(*y));
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

/// Text that looks like a credential must never be written to long-term memory.
pub fn looks_secret(text: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "sk-",
        "sk_",
        "ghp_",
        "gho_",
        "ghu_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "AIza",
        "eyJ",
    ];
    if text.contains("-----BEGIN ") {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    for key in [
        "password", "passwd", "secret", "api key", "api_key", "token",
    ] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(key) {
            let after = &text[from + pos + key.len()..];
            let after = after.trim_start_matches([' ', '"', '\'']);
            if let Some(rest) = after.strip_prefix([':', '=']) {
                let value: String = rest
                    .trim_start()
                    .chars()
                    .take_while(|c| !c.is_whitespace())
                    .collect();
                if value.chars().count() >= 8 {
                    return true;
                }
            }
            from += pos + key.len();
        }
    }
    text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '(' | ')'))
        .any(|tok| {
            PREFIXES.iter().any(|p| {
                tok.strip_prefix(p).is_some_and(|rest| {
                    rest.chars().count() >= 16
                        && rest
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
                })
            })
        })
}

pub struct MemoryStore {
    conn: Mutex<Connection>,
}

impl MemoryStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(skill_log::SCHEMA)?;
        for m in skill_log::MIGRATIONS {
            let _ = conn.execute(m, []); // fails harmlessly when the column already exists
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().expect("memory db mutex poisoned")
    }

    /// Erase one wot's private memories, transcript index and skill
    /// history (shared `*` rows stay). Used when the wot is deleted.
    pub fn delete_bot(&self, bot: &str) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM skill_changes WHERE bot = ?1", [bot])?;
        tx.execute("DELETE FROM skill_stats WHERE owner = ?1", [bot])?;
        tx.execute("DELETE FROM messages WHERE bot = ?1", [bot])?;
        tx.execute("DELETE FROM memories WHERE bot = ?1", [bot])?;
        tx.commit()?;
        Ok(())
    }

    /// Debug reset: erase every memory, transcript message and skill
    /// change/stat. FTS indexes follow their tables via the delete
    /// triggers; `VACUUM` reclaims the pages. Idempotent.
    pub fn wipe_all(&self) -> Result<()> {
        {
            let mut conn = self.conn();
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM skill_changes", [])?;
            tx.execute("DELETE FROM skill_stats", [])?;
            tx.execute("DELETE FROM messages", [])?;
            tx.execute("DELETE FROM memories", [])?;
            tx.commit()?;
        }
        let _ = self.conn().execute_batch("VACUUM");
        Ok(())
    }

    pub fn get(&self, bot: &str, id: i64) -> Result<Option<Memory>> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {MEMORY_COLS} FROM memories WHERE id = ?1 AND bot IN (?2, '*')"),
                params![id, bot],
                row_to_memory,
            )
            .optional()?)
    }

    /// Store a memory. Identical active text is refreshed rather than duplicated; `supersedes`
    /// retires older memories (they stay searchable as history).
    pub fn add(&self, bot: &str, new: NewMemory, now: i64) -> Result<Added> {
        let writer = bot;
        let bot = if new.global { GLOBAL } else { bot };
        let text = new.text.trim().to_owned();
        if text.is_empty() {
            return Err(MemoryError::Invalid("the memory text is empty".into()));
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(MemoryError::Invalid(format!(
                "a memory is at most {MAX_TEXT_CHARS} characters; split it or summarize"
            )));
        }
        if looks_secret(&text) {
            return Err(MemoryError::Invalid(
                "that looks like a credential; secrets are never stored in memory".into(),
            ));
        }
        let importance = new.importance.unwrap_or(3);
        if !(1..=5).contains(&importance) {
            return Err(MemoryError::Invalid("importance is 1 to 5".into()));
        }
        let kind = new.kind.unwrap_or(Kind::Fact);
        let tags: Vec<String> = new
            .tags
            .iter()
            .map(|t| {
                t.trim()
                    .to_lowercase()
                    .chars()
                    .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                    .collect::<String>()
            })
            .filter(|t| !t.is_empty())
            .take(MAX_TAGS)
            .collect();

        let (id, duplicate, superseded) = {
            let mut conn = self.conn();
            let tx = conn.transaction()?;

            let existing: Option<i64> = tx
                .query_row(
                    "SELECT id FROM memories WHERE bot = ?1 AND lower(text) = lower(?2)
                     AND superseded_by IS NULL AND forgotten_ms IS NULL",
                    params![bot, text],
                    |r| r.get(0),
                )
                .optional()?;
            let (id, duplicate) = if let Some(id) = existing {
                tx.execute(
                    "UPDATE memories SET updated_ms = ?1, importance = max(importance, ?2) WHERE id = ?3",
                    params![now, importance, id],
                )?;
                (id, true)
            } else {
                tx.execute(
                    "INSERT INTO memories (bot, kind, text, tags, importance, created_ms, updated_ms, source_session, embedding)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8)",
                    params![
                        bot,
                        kind.as_str(),
                        text,
                        tags.join(" "),
                        importance,
                        now,
                        new.source_session,
                        new.embedding.as_deref().map(encode_vec),
                    ],
                )?;
                (tx.last_insert_rowid(), false)
            };

            let mut superseded = Vec::new();
            for old in &new.supersedes {
                if *old == id {
                    continue;
                }
                let changed = tx.execute(
                    "UPDATE memories SET superseded_by = ?1, updated_ms = ?2
                     WHERE id = ?3 AND bot IN (?4, '*') AND superseded_by IS NULL AND forgotten_ms IS NULL",
                    params![id, now, old, writer],
                )?;
                if changed > 0 {
                    superseded.push(*old);
                }
            }
            if !new.supersedes.is_empty() && superseded.is_empty() && !duplicate {
                // Nothing to retire means the ids were wrong; do not store a half-applied update.
                return Err(MemoryError::Invalid(format!(
                    "none of the ids in `supersedes` ({}) is an active memory of yours",
                    new.supersedes
                        .iter()
                        .map(i64::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            tx.commit()?;
            (id, duplicate, superseded)
        };

        let related = self
            .search(
                bot,
                &text,
                &SearchOpts {
                    limit: 4,
                    ..SearchOpts::default()
                },
                now,
            )?
            .into_iter()
            .map(|h| h.memory)
            .filter(|m| m.id != id)
            .take(3)
            .collect();
        Ok(Added {
            id,
            duplicate,
            superseded,
            related,
        })
    }

    /// Share a private memory with every wot, or make a global one private to `bot`.
    pub fn move_memory(&self, bot: &str, id: i64, to_global: bool) -> Result<bool> {
        let (from, to) = if to_global {
            (bot, GLOBAL)
        } else {
            (GLOBAL, bot)
        };
        Ok(self.conn().execute(
            "UPDATE memories SET bot = ?1 WHERE id = ?2 AND bot = ?3 AND forgotten_ms IS NULL",
            params![to, id, from],
        )? > 0)
    }

    /// Mark a memory as wrong or unwanted. It disappears from recall but the row is kept.
    pub fn forget(&self, bot: &str, id: i64, now: i64) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE memories SET forgotten_ms = ?1 WHERE id = ?2 AND bot IN (?3, '*') AND forgotten_ms IS NULL",
            params![now, id, bot],
        )? > 0)
    }

    /// Undo a [`forget`](Self::forget): clear `forgotten_ms` so the memory is
    /// recallable again. Only a forgotten fact visible to `bot` (its own, or a
    /// shared `'*'` one) can be restored; anything else is `Ok(false)`, the
    /// same not-found shape as `forget`.
    pub fn restore_fact(&self, bot: &str, id: i64) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE memories SET forgotten_ms = NULL WHERE id = ?1 AND bot IN (?2, '*') AND forgotten_ms IS NOT NULL",
            params![id, bot],
        )? > 0)
    }

    /// Alias for [`restore_fact`](Self::restore_fact), symmetric with `forget`.
    pub fn restore(&self, bot: &str, id: i64) -> Result<bool> {
        self.restore_fact(bot, id)
    }

    /// Record that these memories were useful (reinforces them against decay).
    pub fn touch(&self, ids: &[i64], now: i64) -> Result<()> {
        let conn = self.conn();
        for id in ids {
            conn.execute(
                "UPDATE memories SET use_count = use_count + 1, last_used_ms = ?1 WHERE id = ?2",
                params![now, id],
            )?;
        }
        Ok(())
    }

    /// Newest-first listing (active only unless `include_history`).
    pub fn list(&self, bot: &str, include_history: bool, limit: usize) -> Result<Vec<Memory>> {
        let sql = format!(
            "SELECT {MEMORY_COLS} FROM memories WHERE bot IN (?1, '*') AND forgotten_ms IS NULL {} \
             ORDER BY importance DESC, updated_ms DESC LIMIT ?2",
            if include_history {
                ""
            } else {
                "AND superseded_by IS NULL"
            }
        );
        let conn = self.conn();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![bot, i64::try_from(limit).unwrap_or(i64::MAX)],
            row_to_memory,
        )?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Hybrid search: BM25 over text and tags (plus embeddings when given), merged with reciprocal
    /// rank fusion, then scaled by recency decay, importance and past usefulness.
    pub fn search(
        &self,
        bot: &str,
        query: &str,
        opts: &SearchOpts<'_>,
        now: i64,
    ) -> Result<Vec<Hit>> {
        let limit = opts.limit.clamp(1, 50);
        let history_filter = if opts.include_history {
            ""
        } else {
            "AND m.superseded_by IS NULL"
        };

        let mut lists: Vec<Vec<i64>> = Vec::new();
        if let Some(q) = fts_query(query) {
            let sql = format!(
                "SELECT m.id FROM memories_fts JOIN memories m ON m.id = memories_fts.rowid
                 WHERE memories_fts MATCH ?1 AND m.bot IN (?2, '*') AND m.forgotten_ms IS NULL {history_filter}
                 ORDER BY bm25(memories_fts, 1.0, 2.0) LIMIT {CANDIDATES}"
            );
            let conn = self.conn();
            let mut stmt = conn.prepare(&sql)?;
            let ids = stmt
                .query_map(params![q, bot], |r| r.get::<_, i64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            lists.push(ids);
        }
        if let Some(qv) = opts.embedding {
            let sql = format!(
                "SELECT m.id, m.embedding FROM memories m
                 WHERE m.bot IN (?1, '*') AND m.forgotten_ms IS NULL AND m.embedding IS NOT NULL {history_filter}"
            );
            let conn = self.conn();
            let mut stmt = conn.prepare(&sql)?;
            let mut scored: Vec<(i64, f64)> = stmt
                .query_map(params![bot], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
                })?
                .filter_map(std::result::Result::ok)
                .map(|(id, blob)| (id, cosine(qv, &decode_vec(&blob))))
                .filter(|(_, s)| *s > 0.2)
                .collect();
            scored.sort_by(|a, b| b.1.total_cmp(&a.1));
            lists.push(
                scored
                    .into_iter()
                    .take(CANDIDATES)
                    .map(|(id, _)| id)
                    .collect(),
            );
        }

        let mut fused: Vec<(i64, f64)> = Vec::new();
        for list in &lists {
            for (rank, id) in list.iter().enumerate() {
                let add = 1.0 / (RRF_K + rank as f64 + 1.0);
                match fused.iter_mut().find(|(i, _)| i == id) {
                    Some((_, s)) => *s += add,
                    None => fused.push((*id, add)),
                }
            }
        }

        // One bulk fetch for every candidate instead of a mutex +
        // prepare + query per hit (`get` in a loop, up to ~100x). The
        // `bot IN (?, '*')` filter is the same one `get` applies.
        let by_id: std::collections::HashMap<i64, Memory> = if fused.is_empty() {
            std::collections::HashMap::new()
        } else {
            let placeholders = fused.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            let sql = format!(
                "SELECT {MEMORY_COLS} FROM memories WHERE id IN ({placeholders}) AND bot IN (?, '*')"
            );
            let conn = self.conn();
            let mut stmt = conn.prepare(&sql)?;
            let mut params: Vec<rusqlite::types::Value> = fused
                .iter()
                .map(|(id, _)| rusqlite::types::Value::Integer(*id))
                .collect();
            params.push(rusqlite::types::Value::Text(bot.to_owned()));
            let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), row_to_memory)?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
                .into_iter()
                .map(|m| (m.id, m))
                .collect()
        };

        let mut hits = Vec::with_capacity(fused.len());
        for (id, rrf) in fused {
            let Some(m) = by_id.get(&id).cloned() else {
                continue;
            };
            let reference = m.last_used_ms.map_or(m.updated_ms, |u| u.max(m.updated_ms));
            let age_days = ((now - reference).max(0) as f64) / DAY_MS;
            let decay = m
                .kind
                .half_life_days()
                .map_or(1.0, |h| 0.5f64.powf(age_days / h).max(0.1));
            let importance = 0.7 + 0.15 * f64::from(m.importance);
            let usefulness = 1.0 + 0.1 * f64::from(m.use_count).ln_1p();
            let superseded_penalty = if m.superseded_by.is_some() { 0.5 } else { 1.0 };
            hits.push(Hit {
                score: rrf * decay * importance * usefulness * superseded_penalty,
                memory: m,
            });
        }
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then(b.memory.id.cmp(&a.memory.id))
        });
        hits.truncate(limit);
        Ok(hits)
    }

    // ---- transcript index ----

    /// Index (or refresh) one message. A message that changed is marked undigested again.
    pub fn index_message(
        &self,
        bot: &str,
        session: &str,
        turn: &str,
        role: &str,
        text: &str,
        ts_ms: i64,
    ) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.conn().execute(
            "INSERT INTO messages (bot, session, turn, role, text, ts_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(session, turn, role) DO UPDATE SET
                digested = CASE WHEN messages.text = excluded.text THEN messages.digested ELSE 0 END,
                text = excluded.text",
            params![bot, session, turn, role, text, ts_ms],
        )?;
        Ok(())
    }

    /// Full-text search over past conversations (the "did we discuss X?" tool).
    pub fn search_messages(&self, bot: &str, query: &str, limit: usize) -> Result<Vec<MessageHit>> {
        let Some(q) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT m.session, m.turn, m.role, snippet(messages_fts, 0, '', '', ' … ', 40), m.ts_ms
             FROM messages_fts JOIN messages m ON m.id = messages_fts.rowid
             WHERE messages_fts MATCH ?1 AND m.bot = ?2
             ORDER BY bm25(messages_fts) LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![q, bot, i64::try_from(limit.clamp(1, 50)).unwrap_or(10)],
            |r| {
                Ok(MessageHit {
                    session: r.get(0)?,
                    turn: r.get(1)?,
                    role: r.get(2)?,
                    text: r.get(3)?,
                    ts_ms: r.get(4)?,
                })
            },
        )?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Oldest messages not yet consolidated by a dream pass.
    pub fn undigested(&self, bot: &str, limit: usize) -> Result<Vec<StoredMessage>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, session, role, text, ts_ms FROM messages
             WHERE bot = ?1 AND digested = 0 ORDER BY ts_ms, id LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![bot, i64::try_from(limit).unwrap_or(i64::MAX)],
            |r| {
                Ok(StoredMessage {
                    id: r.get(0)?,
                    session: r.get(1)?,
                    role: r.get(2)?,
                    text: r.get(3)?,
                    ts_ms: r.get(4)?,
                })
            },
        )?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn mark_digested(&self, ids: &[i64]) -> Result<()> {
        let conn = self.conn();
        for id in ids {
            conn.execute(
                "UPDATE messages SET digested = 1 WHERE id = ?1",
                params![id],
            )?;
        }
        Ok(())
    }

    pub fn stats(&self, bot: &str) -> Result<Stats> {
        let conn = self.conn();
        let n = |sql: &str| -> Result<u32> {
            Ok(
                u32::try_from(conn.query_row(sql, params![bot], |r| r.get::<_, i64>(0))?)
                    .unwrap_or(0),
            )
        };
        Ok(Stats {
            active: n(
                "SELECT count(*) FROM memories WHERE bot = ?1 AND superseded_by IS NULL AND forgotten_ms IS NULL",
            )?,
            superseded: n(
                "SELECT count(*) FROM memories WHERE bot = ?1 AND superseded_by IS NOT NULL AND forgotten_ms IS NULL",
            )?,
            messages: n("SELECT count(*) FROM messages WHERE bot = ?1")?,
            undigested: n("SELECT count(*) FROM messages WHERE bot = ?1 AND digested = 0")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_800_000_000_000;
    const DAY: i64 = 86_400_000;

    fn store() -> MemoryStore {
        MemoryStore::open_in_memory().unwrap()
    }

    fn fact(text: &str) -> NewMemory {
        NewMemory {
            text: text.into(),
            ..NewMemory::default()
        }
    }

    fn ids(hits: &[Hit]) -> Vec<i64> {
        hits.iter().map(|h| h.memory.id).collect()
    }

    fn q<'a>(limit: usize) -> SearchOpts<'a> {
        SearchOpts {
            limit,
            ..SearchOpts::default()
        }
    }

    #[test]
    fn dates_format_as_iso() {
        assert_eq!(fmt_date(0), "1970-01-01");
        assert_eq!(fmt_date(1_800_000_000_000), "2027-01-15");
        assert_eq!(fmt_date(951_782_400_000), "2000-02-29");
        assert_eq!(fmt_date(-86_400_000), "1969-12-31");
    }

    #[test]
    fn fts_queries_are_sanitized() {
        assert_eq!(
            fts_query("Hello, World!"),
            Some("\"hello\" OR \"world\"".into())
        );
        // operators and quotes cannot escape the quoting
        assert_eq!(
            fts_query("a\" OR NEAR(x) * -y"),
            Some("\"or\" OR \"near\"".into())
        );
        assert_eq!(fts_query("   ?!  "), None);
        assert_eq!(fts_query("2 b"), Some("\"2\"".into()));
    }

    #[test]
    fn stemming_finds_related_word_forms() {
        let s = store();
        s.add("ada", fact("The user deploys with Docker containers"), T0)
            .unwrap();
        let hits = s.search("ada", "deployed container", &q(5), T0).unwrap();
        assert_eq!(
            hits.len(),
            1,
            "porter stemming matches deploys/deployed and containers/container"
        );
    }

    #[test]
    fn memories_are_namespaced_per_wot() {
        let s = store();
        s.add("ada", fact("ada likes rust"), T0).unwrap();
        s.add("bob", fact("bob likes rust too"), T0).unwrap();
        let a = s.search("ada", "rust", &q(5), T0).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].memory.bot, "ada");
        assert!(
            s.get("bob", a[0].memory.id).unwrap().is_none(),
            "ids do not leak across wots"
        );
        assert!(!s.forget("bob", a[0].memory.id, T0).unwrap());
    }

    #[test]
    fn a_newer_fact_supersedes_instead_of_contradicting() {
        let s = store();
        let old = s.add("ada", fact("The user lives in Berlin"), T0).unwrap();
        let new = s
            .add(
                "ada",
                NewMemory {
                    text: "The user lives in Lisbon".into(),
                    supersedes: vec![old.id],
                    ..NewMemory::default()
                },
                T0 + DAY,
            )
            .unwrap();
        assert_eq!(new.superseded, vec![old.id]);

        let now = s
            .search("ada", "where does the user live", &q(5), T0 + 2 * DAY)
            .unwrap();
        assert_eq!(ids(&now), vec![new.id], "only the current fact is recalled");

        let hist = s
            .search(
                "ada",
                "where does the user live",
                &SearchOpts {
                    limit: 5,
                    include_history: true,
                    embedding: None,
                },
                T0 + 2 * DAY,
            )
            .unwrap();
        assert_eq!(hist.len(), 2);
        assert_eq!(
            hist[0].memory.id, new.id,
            "current fact outranks the superseded one"
        );
        assert_eq!(hist[1].memory.superseded_by, Some(new.id));
    }

    #[test]
    fn superseding_with_bad_ids_is_rejected_atomically() {
        let s = store();
        let err = s
            .add(
                "ada",
                NewMemory {
                    text: "something new".into(),
                    supersedes: vec![999],
                    ..NewMemory::default()
                },
                T0,
            )
            .unwrap_err();
        assert!(err.to_string().contains("supersedes"));
        assert_eq!(s.stats("ada").unwrap().active, 0, "nothing was stored");
    }

    #[test]
    fn adding_related_memory_reports_candidates_to_reconcile() {
        let s = store();
        let a = s
            .add("ada", fact("The project uses PostgreSQL 15"), T0)
            .unwrap();
        let b = s
            .add("ada", fact("The project database is PostgreSQL 16 now"), T0)
            .unwrap();
        assert!(
            b.related.iter().any(|m| m.id == a.id),
            "the older, conflicting fact is surfaced"
        );
        assert!(b.related.iter().all(|m| m.id != b.id));
    }

    #[test]
    fn duplicates_are_refreshed_not_repeated() {
        let s = store();
        let a = s.add("ada", fact("Prefers tabs"), T0).unwrap();
        let b = s.add("ada", fact("  prefers TABS "), T0 + DAY).unwrap();
        assert!(b.duplicate);
        assert_eq!(a.id, b.id);
        assert_eq!(s.stats("ada").unwrap().active, 1);
    }

    #[test]
    fn forgotten_memories_vanish_from_recall_and_listing() {
        let s = store();
        let a = s
            .add("ada", fact("The wifi password hint is the dog's name"), T0)
            .unwrap();
        assert!(s.forget("ada", a.id, T0).unwrap());
        assert!(s.search("ada", "wifi", &q(5), T0).unwrap().is_empty());
        assert!(s.list("ada", true, 10).unwrap().is_empty());
        assert!(
            !s.forget("ada", a.id, T0).unwrap(),
            "second forget is a no-op"
        );
    }

    #[test]
    fn forgotten_memories_can_be_restored_by_their_owner_only() {
        let s = store();
        let a = s
            .add("ada", fact("The wifi password hint is the dog's name"), T0)
            .unwrap();
        let shared = s
            .add(
                "ada",
                NewMemory {
                    global: true,
                    text: "The user lives in Berlin".into(),
                    ..NewMemory::default()
                },
                T0,
            )
            .unwrap();
        assert!(!s.restore_fact("ada", a.id).unwrap(), "not forgotten yet");
        assert!(s.forget("ada", a.id, T0).unwrap());
        assert!(
            s.forget("bob", shared.id, T0).unwrap(),
            "shared can be forgotten"
        );
        // Another wot's private memory is not-found, exactly like forget.
        assert!(!s.restore_fact("bob", a.id).unwrap());
        assert!(!s.restore_fact("ada", 999).unwrap());
        // The owner restores her own; any wot restores a shared one.
        assert!(s.restore_fact("ada", a.id).unwrap());
        assert!(s.restore("bob", shared.id).unwrap());
        assert!(!s.get("ada", a.id).unwrap().unwrap().forgotten);
        assert_eq!(s.search("ada", "wifi", &q(5), T0).unwrap().len(), 1);
        assert_eq!(
            s.search("ada", "Berlin", &q(5), T0).unwrap().len(),
            1,
            "the restored shared memory is recallable again"
        );
    }

    #[test]
    fn episodes_fade_but_facts_do_not() {
        let s = store();
        let fact_id = s
            .add("ada", fact("The release branch is called stable"), T0)
            .unwrap()
            .id;
        let ep_id = s
            .add(
                "ada",
                NewMemory {
                    kind: Some(Kind::Episode),
                    text: "Debugged the stable release branch build".into(),
                    ..NewMemory::default()
                },
                T0,
            )
            .unwrap()
            .id;
        let soon = s.search("ada", "stable branch", &q(5), T0 + DAY).unwrap();
        let late = s
            .search("ada", "stable branch", &q(5), T0 + 365 * DAY)
            .unwrap();
        let score = |hits: &[Hit], id| hits.iter().find(|h| h.memory.id == id).unwrap().score;
        assert!(
            score(&late, fact_id) == score(&soon, fact_id),
            "facts do not decay"
        );
        assert!(
            score(&late, ep_id) < score(&soon, ep_id) * 0.2,
            "a year-old episode is mostly faded"
        );
        assert_eq!(
            late[0].memory.id, fact_id,
            "the fact outranks the stale episode"
        );
        assert!(
            late.iter().any(|h| h.memory.id == ep_id),
            "but the episode is still findable"
        );
    }

    #[test]
    fn importance_and_use_break_ties() {
        let s = store();
        let low = s
            .add(
                "ada",
                NewMemory {
                    text: "deploy notes: staging".into(),
                    importance: Some(1),
                    ..NewMemory::default()
                },
                T0,
            )
            .unwrap()
            .id;
        let high = s
            .add(
                "ada",
                NewMemory {
                    text: "deploy notes: production".into(),
                    importance: Some(5),
                    ..NewMemory::default()
                },
                T0,
            )
            .unwrap()
            .id;
        let hits = s.search("ada", "deploy notes", &q(5), T0).unwrap();
        assert_eq!(ids(&hits), vec![high, low]);
        // use reinforces
        for _ in 0..30 {
            s.touch(&[low], T0).unwrap();
        }
        let hits = s.search("ada", "deploy notes", &q(5), T0).unwrap();
        assert!(
            hits.iter()
                .find(|h| h.memory.id == low)
                .unwrap()
                .memory
                .use_count
                == 30
        );
    }

    #[test]
    fn secrets_are_never_stored() {
        let s = store();
        for bad in [
            "my key is sk-abcdefghijklmnop1234",
            "the token: ghp_abcdefghijklmnopqrstu",
            "password = hunter2hunter2",
            "-----BEGIN RSA PRIVATE KEY-----",
            "use AKIAABCDEFGHIJKLMNOP for s3",
        ] {
            assert!(s.add("ada", fact(bad), T0).is_err(), "{bad}");
        }
        for fine in [
            "The user's password manager is Bitwarden",
            "Use tokens sparingly",
            "sk is a prefix",
        ] {
            assert!(s.add("ada", fact(fine), T0).is_ok(), "{fine}");
        }
    }

    #[test]
    fn input_is_validated() {
        let s = store();
        assert!(s.add("ada", fact("   "), T0).is_err());
        assert!(
            s.add("ada", fact(&"x".repeat(MAX_TEXT_CHARS + 1)), T0)
                .is_err()
        );
        assert!(
            s.add(
                "ada",
                NewMemory {
                    text: "x".into(),
                    importance: Some(9),
                    ..NewMemory::default()
                },
                T0
            )
            .is_err()
        );
    }

    #[test]
    fn embeddings_are_fused_with_keywords() {
        let s = store();
        // No shared words with the query, but a close vector.
        let semantic = s
            .add(
                "ada",
                NewMemory {
                    text: "Ships releases on Fridays".into(),
                    embedding: Some(vec![1.0, 0.0, 0.0]),
                    ..NewMemory::default()
                },
                T0,
            )
            .unwrap()
            .id;
        let keyword = s
            .add(
                "ada",
                NewMemory {
                    text: "Deployment checklist lives in the wiki".into(),
                    embedding: Some(vec![0.0, 1.0, 0.0]),
                    ..NewMemory::default()
                },
                T0,
            )
            .unwrap()
            .id;
        let qv = [0.9f32, 0.1, 0.0];
        let kw_only = s.search("ada", "deployment", &q(5), T0).unwrap();
        assert_eq!(ids(&kw_only), vec![keyword]);
        let hybrid = s
            .search(
                "ada",
                "deployment",
                &SearchOpts {
                    limit: 5,
                    include_history: false,
                    embedding: Some(&qv),
                },
                T0,
            )
            .unwrap();
        assert!(
            ids(&hybrid).contains(&semantic),
            "the vector match is found"
        );
        assert!(ids(&hybrid).contains(&keyword), "the keyword match is kept");
    }

    #[test]
    fn transcript_search_and_digest_tracking() {
        let s = store();
        s.index_message(
            "ada",
            "s1",
            "t1",
            "user",
            "Let's migrate the billing service to Rust",
            T0,
        )
        .unwrap();
        s.index_message(
            "ada",
            "s1",
            "t1",
            "assistant",
            "Sure, starting with the invoice module",
            T0 + 1,
        )
        .unwrap();
        s.index_message(
            "bob",
            "s9",
            "t1",
            "user",
            "billing is bob's secret topic",
            T0,
        )
        .unwrap();
        s.index_message("ada", "s1", "t2", "user", "   ", T0)
            .unwrap(); // blank: skipped

        let hits = s.search_messages("ada", "billing migration", 5).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].text.contains("billing"));
        assert_eq!(hits[0].session, "s1");
        assert_eq!(s.stats("ada").unwrap().messages, 2);

        let pending = s.undigested("ada", 10).unwrap();
        assert_eq!(pending.len(), 2);
        s.mark_digested(&[pending[0].id]).unwrap();
        assert_eq!(s.undigested("ada", 10).unwrap().len(), 1);

        // Re-indexing identical text keeps it digested; changed text makes it pending again.
        s.index_message(
            "ada",
            "s1",
            "t1",
            "user",
            "Let's migrate the billing service to Rust",
            T0,
        )
        .unwrap();
        assert_eq!(s.undigested("ada", 10).unwrap().len(), 1);
        s.index_message(
            "ada",
            "s1",
            "t1",
            "user",
            "Let's migrate billing to Go instead",
            T0,
        )
        .unwrap();
        assert_eq!(s.undigested("ada", 10).unwrap().len(), 2);
        assert!(
            s.search_messages("ada", "rust", 5).unwrap().is_empty(),
            "the FTS index followed the update"
        );
    }

    #[test]
    fn persists_in_a_file() {
        let dir = std::env::temp_dir().join(format!("wot-mem-{}", wot_protocol::TurnId::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("memory.db");
        {
            let s = MemoryStore::open(&path).unwrap();
            s.add("ada", fact("remember the milk"), T0).unwrap();
        }
        let s = MemoryStore::open(&path).unwrap();
        assert_eq!(s.search("ada", "milk", &q(3), T0).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn bulk_fetch_preserves_ranking_and_bot_scope() {
        // Many candidates: the bulk `id IN (...)` fetch must return the
        // same fused ranking (importance breaks the BM25/RRF ties here,
        // id desc breaks score ties) and never another wot's rows.
        let s = store();
        let mut expected: Vec<i64> = Vec::new();
        for i in 0..30i64 {
            let importance = u8::try_from(i % 5 + 1).unwrap();
            let id = s
                .add(
                    "ada",
                    NewMemory {
                        text: format!("commonword deploy note number {i}"),
                        importance: Some(importance),
                        ..NewMemory::default()
                    },
                    T0,
                )
                .unwrap()
                .id;
            expected.push(id);
        }
        s.add("bob", fact("commonword bob private deploy note"), T0)
            .unwrap();
        let hits = s.search("ada", "commonword deploy", &q(50), T0).unwrap();
        assert_eq!(hits.len(), 30, "every candidate fetched: {:?}", ids(&hits));
        assert!(hits.iter().all(|h| h.memory.bot == "ada"));
        // Scores are ordered descending (id desc on ties, as before).
        for w in hits.windows(2) {
            assert!(
                w[0].score > w[1].score
                    || (w[0].score == w[1].score && w[0].memory.id > w[1].memory.id),
                "ordering broken: {:?} then {:?}",
                (w[0].memory.id, w[0].score),
                (w[1].memory.id, w[1].score)
            );
        }
        // Importance-5 notes lead (importance scales the fused score).
        assert_eq!(hits[0].memory.importance, 5);
        let top: Vec<i64> = hits
            .iter()
            .filter(|h| h.memory.importance == 5)
            .map(|h| h.memory.id)
            .collect();
        assert_eq!(top.len(), 6);
        assert!(top.iter().all(|id| expected.contains(id)));
    }
}
