//! Memory + Skills pages: per-wot core notes, archival facts, and skills
//! with their background-learning change log. Thin renderers over
//! `list_memory` / `list_skills` replies; every mutation is followed by a
//! re-list (daemon acks are generic, socket order makes this correct).
use crate::*;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

// ------------------------------------------------------------------- model

#[derive(Clone, Debug, Default)]
pub struct MemoryBlock {
    pub name: String,
    pub text: String,
    pub cap_bytes: u32,
    pub shared: bool,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct MemoryFact {
    pub id: i64,
    pub kind: String,
    pub text: String,
    pub tags: Vec<String>,
    pub importance: u8,
    pub updated_at_ms: i64,
    pub use_count: u32,
    pub shared: bool,
    pub superseded_by: Option<i64>,
    pub source: Option<String>,
    pub score: Option<f64>,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct HistoryHit {
    pub session: String,
    pub role: String,
    pub text: String,
    pub ts_ms: i64,
}

/// One deferred forget (B-B1): the row is already muted locally, but no
/// `forget_memory` op has been sent yet, so Undo can still cancel it for
/// real. The fact snapshot + bot are kept so the flush — whenever a later
/// library entry point runs it — targets the wot the user pressed Forget
/// on, even if `loaded_bot` has since changed.
#[derive(Clone, Debug)]
pub struct PendingForget {
    pub fact: MemoryFact,
    pub bot: String,
    pub deadline: Instant,
}

/// How long Forget waits before the `forget_memory` op is actually sent.
/// Undo inside this window cancels the pending entry and no op is ever
/// sent; until the flush (or the cancel) really happens the status line
/// must not claim "Forgotten" or "Restored" (built-review B-B1/OQ5).
pub const FORGET_UNDO_WINDOW: Duration = Duration::from_secs(5);

pub struct MemoryState {
    pub loaded_bot: String,
    pub status: String,
    pub blocks: Vec<MemoryBlock>,
    /// Editor drafts parallel to `blocks`; rebuilt when the bot changes,
    /// resized (preserving unsaved edits) when blocks load.
    pub block_drafts: Vec<TextEdit>,
    pub drafts_for_bot: String,
    pub facts: Vec<MemoryFact>,
    pub history: Vec<HistoryHit>,
    pub stats_active: u32,
    pub stats_superseded: u32,
    pub stats_messages: u32,
    pub stats_undigested: u32,
    /// A `list_memory` request is in flight (set by refresh, cleared on reply).
    pub loading: bool,
    /// The last `list_memory` send failed before reaching the daemon.
    pub load_failed: bool,
    pub query: TextEdit,
    /// Deferred forgets awaiting the undo window (B-B1). Rows stay in
    /// `facts` and render muted while pending; list replies keep entries
    /// pending (the daemon still has the fact, so there is nothing to
    /// resurrect) until the flush sends the op and clears the entry, or
    /// Undo cancels it and no op is ever sent.
    pub pending_forget: Vec<PendingForget>,
    /// Master-detail selection (M3): the explicitly clicked fact id.
    /// `None` (or an id no longer in the filtered list) resolves to the
    /// first filtered fact — see `mem_resolved_selection`.
    pub selected_fact: Option<i64>,
    /// Segment counts snapshot from the last *unfiltered* (empty-query)
    /// list reply, so search never shrinks the segment counts: search
    /// filters the list, the counts always describe every loaded fact.
    /// `[0; 4]` (never loaded unfiltered) falls back to counting `facts`.
    pub counts_all: [usize; 4],
    /// Measured fact-row widths (fact id → laid-out row width in window
    /// points), fed by each row's `on_layout_tx` (B-D2). The 3-line
    /// clamp budgets against the measured width once reported; before
    /// the first report `memory_clamp_width` falls back to the tier
    /// formula.
    pub row_widths: HashMap<i64, f32>,
    /// Cached segment-filter result (indices into `facts`), recomputed
    /// in poll by `ensure_memory_filtered` when its fingerprint
    /// (query, segment, facts/pending fields) changes — the view no
    /// longer refilters per frame, and `virtual_rows` keys/builders
    /// read this vec by index.
    pub filtered_idx: Vec<usize>,
    /// Parallel `(id, superseded, pending-forgotten)` for the filtered
    /// facts, for `mem_resolved_selection` without rescanning facts.
    pub filtered_state: Vec<(i64, bool, bool)>,
    /// Fold-site generation (F2): bumped wherever `facts` is replaced
    /// or mutated in production (list replies, demo seed, forget
    /// flush, offline share flip), so the poll-time ensure can skip
    /// re-deriving the filter without hashing every fact per poll.
    pub facts_gen: u64,
    /// True once `ensure_memory_filtered` has validated the cache
    /// this poll (hit or recompute); the view trusts it instead of
    /// re-hashing the facts to check freshness.
    pub filtered_fresh: bool,
    /// Snapshot of the inputs the cached filter was computed from
    /// (generation, length, first/last fact fields, trimmed query,
    /// segment, loaded bot, pending-forget bot/id pairs). A steady
    /// poll compares these O(1)-ish fields — no per-fact hashing.
    pub filtered_key_gen: u64,
    pub filtered_key_len: usize,
    pub filtered_key_first: Option<(i64, String, bool, bool)>,
    pub filtered_key_last: Option<(i64, String, bool, bool)>,
    pub filtered_key_query: String,
    pub filtered_key_seg: String,
    pub filtered_key_bot: String,
    pub filtered_key_pending: Vec<(String, i64)>,
    pub filtered_key_valid: bool,
    /// Bumped on every filter recompute; doubles as the virtual
    /// list's `virtual_rows_version` input (with the selection).
    pub filtered_gen: u64,
    /// Measured width of the `memory-panes` container (reported by its
    /// `on_layout_tx`). Below `MEM_PANES_WIDE_MIN_W` the list and detail
    /// stack vertically so the narrow Settings-modal pane never crushes
    /// the detail to zero. `0.0` (not measured yet) renders the safe
    /// stacked layout for one frame.
    pub panes_w: f32,
}

impl Default for MemoryState {
    fn default() -> Self {
        Self {
            loaded_bot: String::new(),
            status: String::new(),
            blocks: Vec::new(),
            block_drafts: Vec::new(),
            drafts_for_bot: String::new(),
            facts: Vec::new(),
            history: Vec::new(),
            stats_active: 0,
            stats_superseded: 0,
            stats_messages: 0,
            stats_undigested: 0,
            loading: false,
            load_failed: false,
            query: TextEdit::new(""),
            pending_forget: Vec::new(),
            selected_fact: None,
            counts_all: [0; 4],
            row_widths: HashMap::new(),
            filtered_idx: Vec::new(),
            filtered_state: Vec::new(),
            facts_gen: 0,
            filtered_fresh: false,
            filtered_key_gen: 0,
            filtered_key_len: 0,
            filtered_key_first: None,
            filtered_key_last: None,
            filtered_key_query: String::new(),
            filtered_key_seg: String::new(),
            filtered_key_bot: String::new(),
            filtered_key_pending: Vec::new(),
            filtered_key_valid: false,
            filtered_gen: 0,
            panes_w: 0.0,
        }
    }
}

// ------------------------------------------------------- pending forget
//
// B-B1 truthful Undo: Forget only marks a row pending (muted locally, no
// op sent); Undo cancels the pending entry, so no op is ever sent and the
// row simply renders normally again. The `forget_memory` op goes out only
// when the undo window expires and `flush_expired_pending_forgets` runs.
// These helpers are pure (no `State`, no daemon): the whole state machine
// is unit-testable with explicit `now` values and no sleeping.

/// Record a pending forget for `(bot, fact.id)`. Re-marking replaces the
/// existing entry (one pending forget per fact per wot; ids are per-wot
/// rows, so the same numeric id pending on two wots must not collide).
fn mark_forget(pending: &mut Vec<PendingForget>, fact: MemoryFact, bot: String, now: Instant) {
    pending.retain(|p| !(p.bot == bot && p.fact.id == fact.id));
    pending.push(PendingForget {
        fact,
        bot,
        deadline: now + FORGET_UNDO_WINDOW,
    });
}

/// Cancel a pending forget (Undo). Returns true when an entry was removed;
/// a cancelled entry can never become flushable afterwards.
fn cancel_undo(pending: &mut Vec<PendingForget>, bot: &str, id: i64) -> bool {
    let before = pending.len();
    pending.retain(|p| !(p.bot == bot && p.fact.id == id));
    pending.len() != before
}

/// Ids whose undo window has expired at `now` (peek only; does not drain).
fn expired_flush_ids(pending: &[PendingForget], now: Instant) -> Vec<i64> {
    pending
        .iter()
        .filter(|p| now >= p.deadline)
        .map(|p| p.fact.id)
        .collect()
}

/// Drain every pending forget whose deadline has passed at `now`.
fn take_expired_forgets(pending: &mut Vec<PendingForget>, now: Instant) -> Vec<PendingForget> {
    let mut expired: Vec<PendingForget> = Vec::new();
    let mut keep: Vec<PendingForget> = Vec::new();
    for p in pending.drain(..) {
        if now >= p.deadline {
            expired.push(p);
        } else {
            keep.push(p);
        }
    }
    *pending = keep;
    expired
}

/// True when `(loaded_bot, id)` has a pending (not yet sent) forget.
fn is_pending_forget(s: &State, id: i64) -> bool {
    let bot = &s.library.memory.loaded_bot;
    s.library
        .memory
        .pending_forget
        .iter()
        .any(|p| &p.bot == bot && p.fact.id == id)
}

/// Send the `forget_memory` op for every pending forget whose undo window
/// has expired at `now`, removing flushed rows for the loaded wot and
/// re-listing so the daemon reply confirms them gone. Returns true when
/// at least one forget was flushed. A failed send requeues the entry
/// (its deadline is already past, so the next entry point retries)
/// instead of claiming the fact is forgotten.
///
/// Expiry ticks: this runs at every library entry point that receives a
/// `&mut State` — `handle_memory` (every memory/dreamed reply),
/// `refresh_memory` (search submit/clear, Retry, share, core-note save,
/// bot-chip switch), `memory_on_open` (navigating back to the page), the
/// segmented filter and Dream now presses — and on the poll-time idle
/// tick `tick_memory` (B-C1), which main.rs calls every poll drain cycle
/// with a `&mut State`. So a pending forget resolves at its 5s deadline
/// even while the user sits idle on this page, with no interaction
/// needed; the entry-point ticks above remain as backstops.
fn flush_expired_pending_forgets(s: &mut State, now: Instant) -> bool {
    if expired_flush_ids(&s.library.memory.pending_forget, now).is_empty() {
        return false;
    }
    let expired = take_expired_forgets(&mut s.library.memory.pending_forget, now);
    let mut flushed_current: Option<i64> = None;
    let mut any_sent = false;
    for p in expired {
        let fid = p.fact.id;
        let bot = p.bot.clone();
        let is_current_bot = bot == s.library.memory.loaded_bot;
        // Offline/demo: local rows are the only truth (the seed path the
        // old card used). Connected with a bot: send the real op.
        let sent = if !s.connected || bot.is_empty() {
            true
        } else {
            send_op(
                s,
                serde_json::json!({ "type": "forget_memory", "bot": bot, "id": fid }),
            )
        };
        if sent {
            any_sent = true;
            if is_current_bot {
                s.library.memory.facts.retain(|f| f.id != fid);
                s.library.memory.facts_gen = s.library.memory.facts_gen.wrapping_add(1);
                flushed_current = Some(fid);
            }
        } else {
            s.library.memory.pending_forget.push(p);
        }
    }
    match flushed_current {
        Some(fid) => {
            s.library.memory.status = format!("Forgot #{fid}.");
            if s.connected {
                // Confirm with the daemon list; the row is already out of
                // the local list, so no reply can resurrect it as normal.
                refresh_memory(s);
            }
            true
        }
        None => any_sent,
    }
}

/// Poll-time idle tick (B-C1, built2 OQ1): main.rs calls this every poll
/// drain cycle, so an expired pending forget flushes at its 5s deadline
/// while the user sits idle on the Memory page instead of lingering as
/// "Forgotten + Undo" until the next interaction. Cheap when idle has
/// nothing pending: an empty `pending_forget` returns before any clock
/// read, allocation or send. When entries exist it delegates to
/// `flush_expired_pending_forgets`, which sends one `forget_memory` op
/// per expired entry (requeueing on send failure) and clears the flushed
/// rows; unexpired entries stay pending and undoable.
pub fn tick_memory(s: &mut State) {
    if s.library.memory.pending_forget.is_empty() {
        return;
    }
    flush_expired_pending_forgets(s, Instant::now());
}

/// Demo-only (M3 scenes): mark fact `id` pending-forgotten with a far
/// deadline so proof frames show the forgotten row without the 5s undo
/// window expiring mid-snap. Never called on live data paths.
pub fn demo_mark_pending_forget(s: &mut State, id: i64) {
    let bot = s.library.memory.loaded_bot.clone();
    let fact = s.library.memory.facts.iter().find(|f| f.id == id).cloned();
    if let Some(fact) = fact {
        s.library
            .memory
            .pending_forget
            .retain(|p| !(p.bot == bot && p.fact.id == id));
        s.library.memory.pending_forget.push(PendingForget {
            fact,
            bot,
            deadline: Instant::now() + Duration::from_secs(3600),
        });
    }
}

/// Undo a pending forget for the loaded wot (shared by the pinned
/// undo bar, forgotten rows and the detail pane). Past the deadline
/// the window is closed: flush the real op instead of pretending Undo
/// still works; inside it, cancel the pending entry so no op is ever
/// sent — "Kept", never "Restored".
fn mem_do_undo(st: &mut State, fid: i64) {
    let bot = st.library.memory.loaded_bot.clone();
    let window_closed = st
        .library
        .memory
        .pending_forget
        .iter()
        .any(|p| p.bot == bot && p.fact.id == fid && Instant::now() >= p.deadline);
    if window_closed {
        flush_expired_pending_forgets(st, Instant::now());
    } else if cancel_undo(&mut st.library.memory.pending_forget, &bot, fid) {
        st.library.memory.status = format!("Kept #{fid}.");
    }
}

/// Share/unshare toggle (existing `move_memory` handler, shared by the
/// detail actions): connected sends the op and re-lists; offline/demo
/// flips the local row. Status is set before the re-list, as before.
fn mem_do_share(st: &mut State, fid: i64, was_shared: bool) {
    let bot = st.library.memory.loaded_bot.clone();
    if bot.is_empty() {
        return;
    }
    if st.connected {
        let _ = send_op(
            st,
            serde_json::json!({
                "type": "move_memory", "bot": bot, "id": fid,
                "shared": !was_shared,
            }),
        );
    } else if let Some(x) = st.library.memory.facts.iter_mut().find(|x| x.id == fid) {
        x.shared = !was_shared;
        st.library.memory.facts_gen = st.library.memory.facts_gen.wrapping_add(1);
    }
    st.library.memory.status = if was_shared {
        format!("#{fid} is now private.")
    } else {
        format!("#{fid} is now shared with every wot.")
    };
    refresh_memory(st);
}

/// Forget (existing B-B1 handler): mark pending only — no
/// `forget_memory` op is sent here, so Undo (pinned bar / row) cancels
/// a real pending entry inside the undo window.
fn mem_do_forget(st: &mut State, fid: i64) {
    let bot = st.library.memory.loaded_bot.clone();
    let snapshot = st
        .library
        .memory
        .facts
        .iter()
        .find(|x| x.id == fid)
        .cloned();
    if let Some(fact) = snapshot {
        mark_forget(
            &mut st.library.memory.pending_forget,
            fact,
            bot,
            Instant::now(),
        );
    }
    st.library.memory.status = format!("Will forget #{fid} \u{2014} Undo keeps it.");
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub body: String,
    pub scope: String,
    pub updated_at_ms: i64,
    pub loads: u32,
    pub wins: u32,
    pub fails: u32,
    pub last_note: Option<String>,
    pub pinned: bool,
    pub stale: bool,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct SkillChange {
    pub id: i64,
    pub bot: String,
    pub name: String,
    pub scope: String,
    pub kind: String,
    pub reverted: bool,
    pub description: String,
    pub body: String,
    pub reason: String,
    pub diff: String,
    pub created_at_ms: i64,
    pub source: Option<String>,
}

pub struct SkillsState {
    pub loaded_bot: String,
    pub status: String,
    pub skills: Vec<SkillInfo>,
    pub changes: Vec<SkillChange>,
    /// Live table filter (search pill above the skills table).
    pub query: TextEdit,
    /// Optional scope filter (`None` = all, or `"private"`, `"shared"`).
    pub filter_scope: Option<String>,
    /// Show only pinned skills when true.
    pub filter_pinned: bool,
    /// Show only stale skills when true.
    pub filter_stale: bool,
    /// Cached `skill_visible_indices` result (indices into `skills`),
    /// recomputed in poll by `ensure_skills_visible` on fingerprint
    /// change; the virtual table reads it by index.
    pub visible_idx: Vec<usize>,
    /// Fold-site generation (F2): bumped wherever `skills` is
    /// replaced/mutated in production (list replies, demo seed,
    /// offline pin/share/delete).
    pub skills_gen: u64,
    /// Fold-site generation for `changes` (F8): bumped on list
    /// replies, the demo seed, and offline reverts.
    pub changes_gen: u64,
    /// True once `ensure_skills_visible` validated the cache this
    /// poll; the view trusts it instead of re-hashing every skill.
    pub visible_fresh: bool,
    /// Cache-input snapshot (generation, length, first/last names,
    /// query, loaded bot) — compared O(1)-ish per poll, no hashing.
    pub visible_key_gen: u64,
    pub visible_key_len: usize,
    pub visible_key_first: Option<String>,
    pub visible_key_last: Option<String>,
    pub visible_key_query: String,
    pub visible_key_scope: Option<String>,
    pub visible_key_pinned: bool,
    pub visible_key_stale: bool,
    pub visible_key_bot: String,
    pub visible_key_valid: bool,
    /// Bumped on recompute; part of the virtual rows version.
    pub visible_gen: u64,
    /// Order-independent fingerprint of the `skill/`+`delskill/`
    /// expanded keys (row content depends on them).
    pub expanded_fp: u64,
    /// Same over `change/` keys (change-card expanded state, F8).
    pub changes_expanded_fp: u64,
    /// Measured width of the `skills-table` card (reported by its
    /// `on_layout_tx`). Narrow Settings-modal panes switch rows to the
    /// stacked compact layout instead of starving Name/Actions.
    /// `0.0` (not measured yet) renders the safe compact layout.
    pub table_w: f32,
}

impl Default for SkillsState {
    fn default() -> Self {
        Self {
            loaded_bot: String::new(),
            status: String::new(),
            skills: Vec::new(),
            changes: Vec::new(),
            query: TextEdit::new(""),
            filter_scope: None,
            filter_pinned: false,
            filter_stale: false,
            visible_idx: Vec::new(),
            skills_gen: 0,
            changes_gen: 0,
            visible_fresh: false,
            visible_key_gen: 0,
            visible_key_len: 0,
            visible_key_first: None,
            visible_key_last: None,
            visible_key_query: String::new(),
            visible_key_scope: None,
            visible_key_pinned: false,
            visible_key_stale: false,
            visible_key_bot: String::new(),
            visible_key_valid: false,
            visible_gen: 0,
            expanded_fp: 0,
            changes_expanded_fp: 0,
            table_w: 0.0,
        }
    }
}

#[derive(Default)]
pub struct LibraryState {
    pub memory: MemoryState,
    pub skills: SkillsState,
}

// -------------------------------------------------------------- json helpers

fn field_u32(v: &Value, key: &str) -> u32 {
    get(v, key).as_u64().unwrap_or(0) as u32
}

fn field_i64(v: &Value, key: &str) -> i64 {
    get(v, key).as_i64().unwrap_or(0)
}

fn field_bool(v: &Value, key: &str) -> bool {
    get(v, key).as_bool().unwrap_or(false)
}

fn field_opt_str(v: &Value, key: &str) -> Option<String> {
    get(v, key).as_str().map(|s| s.to_string())
}

fn field_opt_i64(v: &Value, key: &str) -> Option<i64> {
    get(v, key).as_i64()
}

fn field_opt_f64(v: &Value, key: &str) -> Option<f64> {
    get(v, key).as_f64()
}

fn str_array(v: &Value, key: &str) -> Vec<String> {
    get(v, key)
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn toggle_key(s: &mut State, key: &str) {
    if !s.expanded.remove(key) {
        s.expanded.insert(key.to_string());
    }
}

// ------------------------------------------------------------------ refresh

pub fn refresh_memory(s: &mut State) {
    // B-B1 expiry tick (see `flush_expired_pending_forgets`): search,
    // Retry, share, core-note save and bot-chip switches all land here,
    // so an expired pending forget flushes before the re-list goes out.
    flush_expired_pending_forgets(s, Instant::now());
    if !s.connected {
        return;
    }
    let bot = s.library.memory.loaded_bot.clone();
    if bot.is_empty() {
        return;
    }
    let q = s.library.memory.query.text.trim().to_string();
    let query: Option<String> = if q.is_empty() { None } else { Some(q) };
    s.library.memory.loading = true;
    s.library.memory.load_failed = false;
    if !send_op(
        s,
        serde_json::json!({ "type": "list_memory", "bot": bot, "query": query }),
    ) {
        s.library.memory.loading = false;
        s.library.memory.load_failed = true;
        s.library.memory.status =
            "Couldn't load memories \u{2014} check the connection, then try Retry.".into();
    }
}

pub fn refresh_skills(s: &mut State) {
    if !s.connected {
        return;
    }
    let bot = s.library.skills.loaded_bot.clone();
    if bot.is_empty() {
        return;
    }
    let _ = send_op(s, serde_json::json!({ "type": "list_skills", "bot": bot }));
}

fn submit_memory_search(st: &mut State, _tx: &mut Tx) {
    refresh_memory(st);
}

// ----------------------------------------------------------------- on open

pub fn memory_on_open(s: &mut State) {
    // Navigating back to this page is an expiry tick for pending
    // forgets (flush uses each entry's own bot, so do this before
    // `loaded_bot` switches to the newly displayed wot).
    flush_expired_pending_forgets(s, Instant::now());
    let new_bot = s.display_bot();
    let old_bot = s.library.memory.loaded_bot.clone();
    // Per-wot ids collide across wots: a selection (or armed share
    // confirm) from the previous wot must not carry into this one.
    s.library.memory.selected_fact =
        mem_selection_for_bot_change(s.library.memory.selected_fact, &old_bot, &new_bot);
    if old_bot != new_bot {
        s.expanded.retain(|k| !k.starts_with("memsharearm:"));
    }
    s.library.memory.loaded_bot = new_bot;
    s.library.memory.drafts_for_bot.clear();
    s.library.memory.block_drafts.clear();
    if !s.connected {
        seed_memory_demo(s);
    } else {
        refresh_memory(s);
    }
}

pub fn skills_on_open(s: &mut State) {
    s.library.skills.loaded_bot = s.display_bot();
    if !s.connected {
        seed_skills_demo(s);
    } else {
        refresh_skills(s);
    }
}

// ----------------------------------------------------------------- handlers

pub fn handle_memory(s: &mut State, msg: &Value) -> bool {
    // B-B1 expiry tick: every memory/dreamed reply first flushes any
    // pending forget whose undo window has expired (sending the real
    // `forget_memory` op), then folds the reply. Unexpired entries stay
    // pending through the fold below.
    flush_expired_pending_forgets(s, Instant::now());
    match get_str(msg, "type").as_str() {
        "memory" => {
            let blocks: Vec<MemoryBlock> = get(msg, "blocks")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|b| MemoryBlock {
                            name: get_str(b, "name"),
                            text: get_str(b, "text"),
                            cap_bytes: field_u32(b, "cap_bytes"),
                            shared: field_bool(b, "shared"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let facts: Vec<MemoryFact> = get(msg, "facts")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|f| MemoryFact {
                            id: field_i64(f, "id"),
                            kind: get_str(f, "kind"),
                            text: get_str(f, "text"),
                            tags: str_array(f, "tags"),
                            importance: field_u32(f, "importance") as u8,
                            updated_at_ms: field_i64(f, "updated_at_ms"),
                            use_count: field_u32(f, "use_count"),
                            shared: field_bool(f, "shared"),
                            superseded_by: field_opt_i64(f, "superseded_by"),
                            source: field_opt_str(f, "source"),
                            score: field_opt_f64(f, "score"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            // Pending forgets (B-B1) are deliberately NOT pruned by this
            // reply: the daemon still holds those facts (no op sent yet),
            // and a query-filtered reply may omit them without cancelling
            // Undo. Entries clear only at the flush (op sent) or on Undo
            // (op never sent) — never silently here, or a later unfiltered
            // reply would resurrect the row as normal with no pending op.
            let history: Vec<HistoryHit> = get(msg, "history")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|h| HistoryHit {
                            session: get_str(h, "session"),
                            role: get_str(h, "role"),
                            text: get_str(h, "text"),
                            ts_ms: field_i64(h, "ts_ms"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let stats = get(msg, "stats").clone();

            let m = &mut s.library.memory;
            // Drafts: rebuild for a new bot, resize preserving edits otherwise.
            if m.drafts_for_bot != m.loaded_bot || m.block_drafts.is_empty() {
                let bot = m.loaded_bot.clone();
                m.block_drafts = blocks
                    .iter()
                    .map(|b| TextEdit::new(b.text.clone()))
                    .collect();
                m.drafts_for_bot = bot;
            } else {
                while m.block_drafts.len() < blocks.len() {
                    let i = m.block_drafts.len();
                    m.block_drafts.push(TextEdit::new(blocks[i].text.clone()));
                }
                m.block_drafts.truncate(blocks.len());
            }
            m.blocks = blocks;
            m.facts = facts;
            m.facts_gen = m.facts_gen.wrapping_add(1);
            m.history = history;
            m.loading = false;
            m.load_failed = false;
            m.stats_active = field_u32(&stats, "active");
            m.stats_superseded = field_u32(&stats, "superseded");
            m.stats_messages = field_u32(&stats, "messages");
            m.stats_undigested = field_u32(&stats, "undigested");
            // Unfiltered replies refresh the segment-count snapshot;
            // search replies leave it alone (counts stay unfiltered).
            if m.query.text.trim().is_empty() {
                m.counts_all = memory_segment_counts(&m.facts);
            }
            true
        }
        "dreamed" => {
            let report = get(msg, "report").clone();
            s.library.memory.status = format!(
                "Dreamed: +{} added, {} superseded, {} forgotten, {} skills changed, {} digested, {} rejected",
                field_u32(&report, "added"),
                field_u32(&report, "superseded"),
                field_u32(&report, "forgotten"),
                field_u32(&report, "skills_changed"),
                field_u32(&report, "digested"),
                field_u32(&report, "rejected"),
            );
            refresh_memory(s);
            true
        }
        _ => false,
    }
}

pub fn handle_skills(s: &mut State, msg: &Value) -> bool {
    match get_str(msg, "type").as_str() {
        "skills" => {
            let skills: Vec<SkillInfo> = get(msg, "skills")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|k| SkillInfo {
                            name: get_str(k, "name"),
                            description: get_str(k, "description"),
                            body: get_str(k, "body"),
                            scope: get_str(k, "scope"),
                            updated_at_ms: field_i64(k, "updated_at_ms"),
                            loads: field_u32(k, "loads"),
                            wins: field_u32(k, "wins"),
                            fails: field_u32(k, "fails"),
                            last_note: field_opt_str(k, "last_note"),
                            pinned: field_bool(k, "pinned"),
                            stale: field_bool(k, "stale"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let changes: Vec<SkillChange> = get(msg, "changes")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|ch| SkillChange {
                            id: field_i64(ch, "id"),
                            bot: get_str(ch, "bot"),
                            name: get_str(ch, "name"),
                            scope: get_str(ch, "scope"),
                            kind: get_str(ch, "kind"),
                            reverted: field_bool(ch, "reverted"),
                            description: get_str(ch, "description"),
                            body: get_str(ch, "body"),
                            reason: get_str(ch, "reason"),
                            diff: get_str(ch, "diff"),
                            created_at_ms: field_i64(ch, "created_at_ms"),
                            source: field_opt_str(ch, "source"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            s.library.skills.skills = skills;
            s.library.skills.skills_gen = s.library.skills.skills_gen.wrapping_add(1);
            s.library.skills.changes = changes;
            s.library.skills.changes_gen = s.library.skills.changes_gen.wrapping_add(1);
            true
        }
        "tidied" => {
            let archived = str_array(msg, "archived");
            let reverted = str_array(msg, "reverted");
            let stale = field_u32(msg, "stale");
            let mut status = format!("Tidied: archived {}, stale {}", archived.len(), stale);
            if !reverted.is_empty() {
                status.push_str(&format!(", {} background edits undone", reverted.len()));
            }
            status.push('.');
            s.library.skills.status = status;
            refresh_skills(s);
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------- demo seeds

fn seed_memory_demo(s: &mut State) {
    if s.library.memory.loaded_bot.is_empty() {
        let b = s.display_bot();
        s.library.memory.loaded_bot = b;
    }
    // Demo timestamps are relative to now (jobs_page pattern) so the
    // fact footer age reads as a real span, not the epoch.
    let now = now_ms();
    let user_text = "Name: Armand. Timezone: Europe/Paris.\nPrefers morning launches and short, direct updates.";
    let memory_text = "Working on the Pendel Arc launch.\nReviewers care about honest numbers — never round them up.";
    let m = &mut s.library.memory;
    m.blocks = vec![
        MemoryBlock {
            name: "user".into(),
            text: user_text.into(),
            cap_bytes: 8192,
            shared: true,
        },
        MemoryBlock {
            name: "memory".into(),
            text: memory_text.into(),
            cap_bytes: 8192,
            shared: false,
        },
    ];
    m.block_drafts = vec![TextEdit::new(user_text), TextEdit::new(memory_text)];
    m.drafts_for_bot = m.loaded_bot.clone();
    // M3 demo seed: mixed kinds/shared/stars, one superseded (#9).
    // Demo-only #14 is marked pending-forgotten by the memory-v3 scenes
    // (`demo_mark_pending_forget`), never by this seed, so the plain
    // demo page still shows it as a normal fact.
    m.facts = vec![
        MemoryFact {
            id: 12,
            kind: "fact".into(),
            text: "Pendel Arc launched on Thursday; launch emails get the most opens at 9 AM in Europe/Paris, so launches always land before the morning review.".into(),
            tags: vec!["launch".into()],
            importance: 5,
            updated_at_ms: now - 5 * 3_600_000,
            use_count: 12,
            shared: true,
            superseded_by: None,
            source: Some("demo-launch".into()),
            score: None,
        },
        MemoryFact {
            id: 11,
            kind: "preference".into(),
            text: "Prefers short, direct updates with the numbers up front.".into(),
            tags: vec!["style".into()],
            importance: 4,
            updated_at_ms: now - 2 * 86_400_000,
            use_count: 7,
            shared: false,
            superseded_by: None,
            source: Some("dream".into()),
            score: None,
        },
        MemoryFact {
            id: 9,
            kind: "episode".into(),
            text: "The first launch email draft was too long and had to be cut in half.".into(),
            tags: vec!["launch".into()],
            importance: 2,
            updated_at_ms: now - 12 * 86_400_000,
            use_count: 1,
            shared: false,
            superseded_by: Some(12),
            source: None,
            score: None,
        },
        MemoryFact {
            id: 14,
            kind: "episode".into(),
            text: "Early subject lines leaned on superlatives and had to be rewritten plainly.".into(),
            tags: vec!["launch".into()],
            importance: 3,
            updated_at_ms: now - 9 * 86_400_000,
            use_count: 2,
            shared: false,
            superseded_by: None,
            source: Some("demo-launch".into()),
            score: None,
        },
    ];
    m.facts_gen = m.facts_gen.wrapping_add(1);
    m.filtered_fresh = false;
    m.history = vec![HistoryHit {
        session: "demo-launch".into(),
        role: "user".into(),
        text: "schedule it for 9 AM since that's when the last launch email got the most opens"
            .into(),
        ts_ms: 1,
    }];
    m.query.clear();
    m.counts_all = memory_segment_counts(&m.facts);
    m.stats_active = 12;
    m.stats_superseded = 3;
    m.stats_messages = 480;
    m.stats_undigested = 6;
    m.loading = false;
    m.load_failed = false;
    m.status = "Demo data — wotd not connected.".into();
}

fn seed_skills_demo(s: &mut State) {
    if s.library.skills.loaded_bot.is_empty() {
        let b = s.display_bot();
        s.library.skills.loaded_bot = b;
    }
    let bot = s.library.skills.loaded_bot.clone();
    let launch_body = "1. Check the last launch's open stats.\n2. Pick the best hour.\n3. Schedule and confirm with the user.";
    s.library.skills.skills = vec![
        SkillInfo {
            name: "launch-email".into(),
            description: "Schedule launch emails at the hour that historically got the most opens.".into(),
            body: launch_body.into(),
            scope: "shared".into(),
            updated_at_ms: 1,
            loads: 14,
            wins: 9,
            fails: 1,
            last_note: Some("Subject line was too long on the mobile preview.".into()),
            pinned: true,
            stale: false,
        },
        SkillInfo {
            name: "weekly-digest".into(),
            description: "Summarize the week's numbers into a short digest for the team.".into(),
            body: "Pull churn, signups and revenue, then write three bullets: what moved, why, what next.".into(),
            scope: "wot".into(),
            updated_at_ms: 1,
            loads: 3,
            wins: 0,
            fails: 0,
            last_note: None,
            pinned: false,
            stale: true,
        },
    ];
    s.library.skills.changes = vec![
        SkillChange {
            id: 41,
            bot: bot.clone(),
            name: "launch-email".into(),
            scope: "shared".into(),
            kind: "create".into(),
            reverted: false,
            description: "New skill: schedule launch emails at the best hour.".into(),
            body: launch_body.into(),
            reason: "Worked out a reusable launch-email procedure during the Pendel Arc launch."
                .into(),
            diff: String::new(),
            created_at_ms: 1,
            source: Some("review".into()),
        },
        SkillChange {
            id: 40,
            bot,
            name: "weekly-digest".into(),
            scope: "wot".into(),
            kind: "update".into(),
            reverted: true,
            description: "Tighten the digest format.".into(),
            body: "Pull churn, signups and revenue, then write three bullets.".into(),
            reason: "Background review shortened the digest, but it dropped the revenue line."
                .into(),
            diff:
                "- Write a full paragraph per metric\n+ Three bullets: what moved, why, what next"
                    .into(),
            created_at_ms: 1,
            source: Some("dream".into()),
        },
    ];
    s.library.skills.skills_gen = s.library.skills.skills_gen.wrapping_add(1);
    s.library.skills.changes_gen = s.library.skills.changes_gen.wrapping_add(1);
    s.library.skills.visible_fresh = false;
    s.library.skills.status = "Demo data — wotd not connected.".into();
}

// ------------------------------------------------------------- view helpers

fn section_label(key: &str, label: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .font(body(11.0, 600.0))
        .color(c(MUTED))
}

fn static_tag(key: &str, label: &str, fg: &str, bg: &str) -> El {
    el().key(key.to_string())
        .h(20.0)
        .px(8.0)
        .center()
        .radius(R_CHIP)
        .fill(c(bg))
        .border(1.0, c(BORDER2))
        .child(text(label.to_string()).font(body(10.5, 600.0)).color(c(fg)))
}

fn effective_bot(loaded: &str, s: &State) -> String {
    if loaded.is_empty() {
        s.display_bot()
    } else {
        loaded.to_string()
    }
}

fn bot_chips(s: &State, prefix: &str, active: &str, memory: bool) -> El {
    let mut r = row()
        .key(format!("{prefix}-bots"))
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y();
    for b in &s.bots {
        let id = b.id.clone();
        let is_memory = memory;
        r = r.child(mini_pill(
            &format!("{prefix}-bot/{}", b.id),
            &b.label(),
            active == b.id,
            move |st: &mut State| {
                if is_memory {
                    let old_bot = st.library.memory.loaded_bot.clone();
                    st.library.memory.selected_fact = mem_selection_for_bot_change(
                        st.library.memory.selected_fact,
                        &old_bot,
                        &id,
                    );
                    if old_bot != id {
                        st.expanded.retain(|k| !k.starts_with("memsharearm:"));
                    }
                    st.library.memory.loaded_bot = id.clone();
                    st.library.memory.drafts_for_bot.clear();
                    st.library.memory.block_drafts.clear();
                    if st.connected {
                        refresh_memory(st);
                    } else {
                        // Offline/demo has no list_memory reply: re-seed
                        // the demo rows for the newly picked wot so the
                        // head, facts and drafts all belong to it.
                        seed_memory_demo(st);
                    }
                } else {
                    st.library.skills.loaded_bot = id.clone();
                    st.library.skills.query.clear();
                    st.library.skills.query.focused = false;
                    refresh_skills(st);
                }
            },
        ));
    }
    if s.bots.is_empty() && !active.is_empty() {
        r = r.child(mini_pill(
            &format!("{prefix}-bot/current"),
            &s.bot_label(active),
            true,
            |_st: &mut State| {},
        ));
    }
    r
}

fn block_title(block: &MemoryBlock, tag: &str) -> String {
    let file = format!("{}.md", block.name.to_uppercase());
    match block.name.as_str() {
        "user" => format!("{file} — shared with every wot"),
        "memory" => {
            if block.shared {
                format!("{file} — shared with every wot")
            } else {
                format!("{file} — private to {tag}")
            }
        }
        _ => {
            if block.shared {
                format!("{file} — shared with every wot")
            } else {
                format!("{file} — private to {tag}")
            }
        }
    }
}

fn fact_source_label(source: &Option<String>) -> String {
    match source.as_deref() {
        Some("dream") => "dreamed".to_string(),
        Some(_) => "learned in a chat".to_string(),
        None => String::new(),
    }
}

/// Short source word for row micro-meta (`dreamed` / `learned`);
/// empty when the source was not recorded (honest omission).
fn fact_source_short(source: &Option<String>) -> String {
    match source.as_deref() {
        Some("dream") => "dreamed".to_string(),
        Some(_) => "learned".to_string(),
        None => String::new(),
    }
}

/// Bare age from `updated_at_ms` ("5 h ago", "2 d ago", "just now") —
/// the detail meta value with no "updated" prefix duplication. `None`
/// for a missing/zero timestamp so nothing is faked. Pure.
fn fact_age_label(updated_at_ms: i64, now_ms: i64) -> Option<String> {
    if updated_at_ms <= 0 {
        return None;
    }
    let ago_ms = now_ms.saturating_sub(updated_at_ms);
    let label = if ago_ms < 60_000 {
        "just now".to_string()
    } else if ago_ms < 3_600_000 {
        format!("{} m ago", ago_ms / 60_000)
    } else if ago_ms < 86_400_000 {
        format!("{} h ago", ago_ms / 3_600_000)
    } else if ago_ms < 604_800_000 {
        format!("{} d ago", ago_ms / 86_400_000)
    } else {
        format!("{} w ago", ago_ms / 604_800_000)
    };
    Some(label)
}

/// Compact age for row micro-meta (`5h`, `2d`, `now`). Pure.
fn fact_age_short(updated_at_ms: i64, now_ms: i64) -> Option<String> {
    if updated_at_ms <= 0 {
        return None;
    }
    let ago_ms = now_ms.saturating_sub(updated_at_ms);
    let label = if ago_ms < 60_000 {
        "now".to_string()
    } else if ago_ms < 3_600_000 {
        format!("{}m", ago_ms / 60_000)
    } else if ago_ms < 86_400_000 {
        format!("{}h", ago_ms / 3_600_000)
    } else if ago_ms < 604_800_000 {
        format!("{}d", ago_ms / 86_400_000)
    } else {
        format!("{}w", ago_ms / 604_800_000)
    };
    Some(label)
}

/// Row micro-meta in one glanceable string: `4/5 · 2d · dreamed`.
/// Parts are omitted honestly when unknown (no source, no timestamp).
/// Pure: the caller injects `now_ms`.
fn mem_row_meta(f: &MemoryFact, now_ms: i64) -> String {
    let mut parts = vec![format!("{}/5", f.importance.min(5))];
    if let Some(age) = fact_age_short(f.updated_at_ms, now_ms) {
        parts.push(age);
    }
    let source = fact_source_short(&f.source);
    if !source.is_empty() {
        parts.push(source);
    }
    parts.join(" \u{b7} ")
}

/// System clock in epoch ms, read only at render call sites (mirrors the
/// `now_ms` helpers in jobs_page.rs / secrets_page.rs).
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

fn change_source_label(s: &State, ch: &SkillChange) -> String {
    match ch.source.as_deref() {
        Some("dream") => "dream".to_string(),
        Some("review") => "background review".to_string(),
        Some("housekeeping") => "housekeeping".to_string(),
        _ => s.bot_tag(&ch.bot),
    }
}

// ---------------------------------------------------------------- memory view

// ------------------------------------------------------- memory fact rows
// Memory B (winner, variant_memory.rs which==2) ported to live data:
// hairline rows, drawn kind chip, neutral stars, hover/focus group-reveal
// actions (press-toggle tap fallback), measured-width 3-line clamp
// (B-D2, see the clamp fns), Forget->Undo.

/// Page column cap mirrored from main.rs (`page-width` col, max_w 980).
const MEM_PAGE_MAX_W: f32 = 980.0;
/// This page's horizontal padding (`memory-page` col below).
const MEM_PAGE_PX: f32 = 24.0;
/// Narrower framed tier the clamp budget holds 3 lines at.
const MEM_NARROW_TIER_W: f32 = 800.0;
/// Width below which the master-detail panes stack vertically. The
/// Settings modal pane is ~342 px of content at the older 900x600
/// geometry (~603 px now that the modal is wider); 680 keeps the detail
/// pane to a comfortable >= ~300 px beside the fixed 340 px list.
const MEM_PANES_WIDE_MIN_W: f32 = 680.0;
/// Fixed list width in the side-by-side (wide) layout.
const MEM_LIST_W: f32 = 340.0;
/// Heights of the stacked panes in the narrow layout (each scrolls).
const MEM_NARROW_LIST_H: f32 = 240.0;
const MEM_NARROW_DETAIL_H: f32 = 320.0;
/// Minimum widths in the Memory head row so flex_wrap moves the search
/// pill + Dream now onto their own line instead of crushing the pill
/// (its placeholder then wraps) in the narrow Settings-modal pane.
const MEM_HEAD_COL_MIN_W: f32 = 150.0;
const MEM_SEARCH_MIN_W: f32 = 160.0;

/// B17b/B-D2 clamp budget in characters for a row of the given width
/// at `font_px`: ~0.55*font_px per char average, 3 lines. The width is
/// the row's real laid-out width; `memory_clamp_width` resolves it
/// (measured first, tier fallback before the first report).
fn memory_clamp_budget_chars(row_w: f32, font_px: f32) -> usize {
    ((row_w.max(0.0) / (0.55 * font_px)).floor() as usize) * 3
}

/// Width the clamp budgets against (B-D2 measured clamp): the row's
/// measured width once its `on_layout_tx` has reported one, else the
/// tier formula single-sourced from the real width chain — main.rs
/// caps the page column at 980px, this page pads 24px per side, rows
/// are py-only, and the narrower framed tier (800px) holds 3 lines
/// before the first measure and at >=800px wide.
fn memory_clamp_width(s: &State, fid: i64) -> f32 {
    if let Some(&w) = s.library.memory.row_widths.get(&fid) {
        if w > 0.0 {
            return w;
        }
    }
    (MEM_PAGE_MAX_W - 2.0 * MEM_PAGE_PX).min(MEM_NARROW_TIER_W - 2.0 * MEM_PAGE_PX)
}

/// Head+tail preview for long facts (M3 rows): the first `head_chars`
/// (cut at a word boundary when one exists in the taken head) + "…" +
/// the last `tail_chars` (started at a word boundary when the first
/// space sits in its first half), so distinguishing tails ("opens at
/// 9 AM") stay visible without clicking. Text that fits head+ellipsis+
/// tail is returned unchanged. Pure.
fn mem_head_tail_preview(source: &str, head_chars: usize, tail_chars: usize) -> String {
    let head_n = head_chars.max(1);
    let tail_n = tail_chars.max(1);
    let total = source.chars().count();
    if total <= head_n + 1 + tail_n {
        return source.to_string();
    }
    let chars: Vec<char> = source.chars().collect();
    let head_raw: String = chars[..head_n].iter().collect();
    let head = match head_raw.rfind(' ') {
        Some(at) if at > 0 => head_raw[..at].trim_end().to_string(),
        _ => head_raw,
    };
    let tail_start = total - tail_n;
    let tail_raw: String = chars[tail_start..].iter().collect();
    let tail = match tail_raw.find(' ') {
        Some(at) if at > 0 && at < tail_n / 2 => tail_raw[at + 1..].to_string(),
        _ => tail_raw.trim_start().to_string(),
    };
    format!("{head}\u{2026}{tail}")
}

/// Word-span wrapping row (the main.rs `rich_text` mechanism): every word
/// is its own shrinkable span inside a `flex_wrap` row. Words over 28
/// chars are chunked into 28-char spans first, so long unbroken tokens
/// hard-break instead of running past the right edge. One colour for the
/// whole text: @mentions in fact text stay plain body colour.
fn mem_wrap_text(
    key: String,
    source: &str,
    color: Color,
    style: rune::TextStyle,
    centered: bool,
) -> El {
    let mut out = col().key(key.clone()).w_full().gap(0.0);
    for (pi, para) in source.split('\n').enumerate() {
        let mut prow = row()
            .key(format!("{key}/p{pi}"))
            .w_full()
            .flex_wrap()
            .gap(0.0);
        if centered {
            prow = prow.center();
        }
        if para.is_empty() {
            prow = prow.child(text(" ".to_string()).font(style).color(color));
        }
        for word in para.split_inclusive(' ') {
            let trailing_space = word.ends_with(' ');
            let core = word.trim_end_matches(' ');
            if core.is_empty() {
                continue;
            }
            if core.chars().count() <= 28 {
                prow = prow.child(
                    text(word.to_string())
                        .font(style)
                        .color(color)
                        .shrink()
                        .wrap_anywhere(),
                );
                continue;
            }
            let chars: Vec<char> = core.chars().collect();
            let chunks = chars.chunks(28).len();
            for (i, chunk) in chars.chunks(28).enumerate() {
                let mut piece: String = chunk.iter().collect();
                if i + 1 == chunks && trailing_space {
                    piece.push(' ');
                }
                prow = prow.child(
                    text(piece)
                        .font(style)
                        .color(color)
                        .shrink()
                        .wrap_anywhere(),
                );
            }
        }
        out = out.child(prow);
    }
    out
}

/// 16 px kind icon: Fact = filled circle, Preference = filled diamond
/// (Lucide `circle` / `diamond` geometry, prebuilt).
fn mem_kind_icon(key: String, is_preference: bool, fg: &str) -> El {
    let glyph = if is_preference {
        icons::Icon::DiamondFilled
    } else {
        icons::Icon::CircleFilled
    };
    icons::icon(&key, glyph, 16.0, c(fg))
}

/// Small neutral kind chip: drawn icon + word. Fact on SURFACE2/TEXT2;
/// Preference one surface step up (BUBBLE_BOT/TEXT) — no hue per kind.
/// Sizing (user-reported crowding fix): the old h24/px8 chip squeezed
/// "Preference" against its border; the standard chip is now min-height
/// 28, px 12, gap 8, radius 14, and the detail pane uses the same
/// component at 32px tall (radius 16).
fn mem_kind_chip_sized(key: String, kind_label: &str, forgotten: bool, height: f32) -> El {
    let is_preference = kind_label == "Preference";
    let (fill, line, glyph_fg, word_fg) = if forgotten {
        (SURFACE, BORDER, MUTED, MUTED)
    } else if is_preference {
        (BUBBLE_BOT, BORDER2, TEXT2, TEXT)
    } else {
        (SURFACE2, BORDER2, TEXT3, TEXT2)
    };
    let icon_key = format!("{key}-icon");
    row()
        .key(key)
        .h(height)
        .min_h(height)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(crate::R_CHIP)
        .fill(c(fill))
        .border(1.0, c(line))
        .child(mem_kind_icon(icon_key, is_preference, glyph_fg))
        .child(
            text(kind_label.to_string())
                .label(format!("Kind: {kind_label}"))
                .font(body(13.0, 600.0))
                .color(c(word_fg))
                .shrink(),
        )
}

/// Standard 28px kind chip.
fn mem_kind_chip(key: String, kind_label: &str, forgotten: bool) -> El {
    mem_kind_chip_sized(key, kind_label, forgotten, 28.0)
}

/// Large 32px kind chip for the detail pane header.
fn mem_kind_chip_large(key: String, kind_label: &str, forgotten: bool) -> El {
    mem_kind_chip_sized(key, kind_label, forgotten, 32.0)
}

/// Title-case kind word ("fact" -> "Fact", empty -> "Fact"), the one
/// naming style for chips, rows and meta.
fn mem_kind_label(kind: &str) -> String {
    let mut label = if kind.is_empty() {
        "Fact".to_string()
    } else {
        kind.to_string()
    };
    if let Some(first) = label.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    label
}

/// Importance stars as labelled data: five Lucide stars, filled in
/// TEXT2 and empty in TEXT3. No amber — the owner face is the only
/// saturated colour on the page.
fn mem_stars(key: String, importance: u8, forgotten: bool) -> El {
    let n = (importance.min(5)) as usize;
    let label = format!("Importance {} of 5", importance.min(5));
    let mut stars = row()
        .key(key.clone())
        .label(label)
        .gap(0.0)
        .center_y()
        .shrink();
    for i in 0..5 {
        let (glyph, colour) = if i < n {
            (
                icons::Icon::StarFilled,
                if forgotten { MUTED } else { TEXT2 },
            )
        } else {
            (icons::Icon::Star, if forgotten { MUTED } else { TEXT3 })
        };
        stars = stars.child(icons::icon(
            &format!("{key}-star-{i}"),
            glyph,
            12.0,
            c(colour),
        ));
    }
    stars
}

/// 16 px search icon (Lucide `search`), TEXT3.
pub(crate) fn mem_search_icon(key: &str) -> El {
    icons::icon(key, icons::Icon::Search, 16.0, c(TEXT3))
}

/// Quiet text action. `raised` is the neutral pill used for Undo (the
/// only raised action); per-button `hover_fill` is the kit's hover step.
fn mem_action(
    key: String,
    label: &str,
    fg: Color,
    raised: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let mut b = el()
        .key(key)
        .role("button")
        .label(label.to_string())
        .h(26.0)
        .px(8.0)
        .center()
        .radius(R_CHIP)
        .press_scale(0.97)
        .token_press_motion(
            motion::INSTANT,
            if raised { motion::POP } else { motion::SNAP },
        )
        .motion(motion::SNAP)
        .on_press(on_press);
    b = if raised {
        b.fill(c(SURFACE2))
            .border(1.0, c(BORDER2))
            .hover_fill(c(BUBBLE_BOT))
            .transition(enter_snap())
    } else {
        b.hover_fill(c(SURFACE2))
    };
    b.child(
        text(label.to_string())
            .font(body(13.0, if raised { 600.0 } else { 500.0 }))
            .color(fg),
    )
}

/// Memory-page section label at the 13px floor (B-B4; design: no reading
/// text below 13px). The shared `section_label` helper is 11px and also
/// serves Skills, so Memory uses this instead of resizing the shared one.
fn mem_section_label(key: &str, label: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .font(body(13.0, 600.0))
        .color(c(MUTED))
}

/// One detail-pane meta cell: muted 13px label above its value.
/// Values are built by the caller (text, stars, …) so each cell keeps
/// its own a11y label.
fn mem_meta_item(key: &str, label: &str, value: El) -> El {
    col()
        .key(key.to_string())
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(label.to_string())
                .key(format!("{key}-label"))
                .font(body(13.0, 600.0))
                .color(c(MUTED))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(value)
}

/// Visibility as a word in semibold body text, never a green pill
/// (design §3): "Shared" or "Private" on EVERY row at a glance —
/// including forgotten rows (muted there, but never suppressed).
fn mem_visibility_word(key: String, shared: bool, forgotten: bool) -> El {
    let (word, fg, label) = if forgotten {
        if shared {
            ("Shared", MUTED, "Shared with every wot")
        } else {
            ("Private", MUTED, "Private")
        }
    } else if shared {
        ("Shared", TEXT2, "Shared with every wot")
    } else {
        ("Private", TEXT3, "Private")
    };
    text(word.to_string())
        .key(key)
        .label(label.to_string())
        .font(body(13.0, 600.0))
        .color(c(fg))
        .shrink()
}

/// Selected filter segment; no `memseg:` key means All facts (default).
fn memory_segment(s: &State) -> &'static str {
    if s.expanded.contains("memseg:shared") {
        "shared"
    } else if s.expanded.contains("memseg:preferences") {
        "preferences"
    } else if s.expanded.contains("memseg:facts") {
        "facts"
    } else {
        "all"
    }
}

/// Segment predicate over the loaded fact fields (kind string, shared
/// flag). Facts = every non-preference kind (fact, episode, ...).
fn memory_fact_matches(segment: &str, kind: &str, shared: bool) -> bool {
    match segment {
        "facts" => kind != "preference",
        "preferences" => kind == "preference",
        "shared" => shared,
        _ => true,
    }
}

/// Segment counts over the loaded facts, in segment order
/// (all, facts, preferences, shared) for the segmented row labels.
fn memory_segment_counts(facts: &[MemoryFact]) -> [usize; 4] {
    let mut counts = [0usize; 4];
    for f in facts {
        counts[0] += 1;
        if f.kind == "preference" {
            counts[2] += 1;
        } else {
            counts[1] += 1;
        }
        if f.shared {
            counts[3] += 1;
        }
    }
    counts
}

/// Refilter-work counters (F2, test-only): bumped only when a filter
/// is actually recomputed, so tests can prove steady polls (and the
/// whole Chat page) do no fingerprint/filter work at all.
#[cfg(test)]
pub(crate) static MEMORY_FILTER_RECOMPUTES: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
pub(crate) static SKILLS_FILTER_RECOMPUTES: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Refresh the cached segment-filtered fact indices (MED 9) when the
/// cache inputs change. Called once per poll *on the Memory page
/// only* (F2 — the Chat page never fingerprints facts); the view then
/// trusts `filtered_fresh` instead of re-checking per frame. Steady
/// state compares the stored input snapshot (fold-site generation,
/// length, first/last fact fields, trimmed query, segment, loaded
/// bot, pending pairs) — O(1)-ish, no per-fact hashing. The
/// first/last/length fields also catch direct wholesale assignments
/// (demo/test seeds) that bypass the generation bumps.
pub fn ensure_memory_filtered(s: &mut State) {
    let seg = memory_segment(s);
    let m = &s.library.memory;
    // First/last field compares without cloning (hit path is alloc-free).
    let same_fact = |key: &Option<(i64, String, bool, bool)>, f: Option<&MemoryFact>| match (key, f)
    {
        (None, None) => true,
        (Some((id, kind, shared, sup)), Some(f)) => {
            *id == f.id
                && *kind == f.kind
                && *shared == f.shared
                && *sup == f.superseded_by.is_some()
        }
        _ => false,
    };
    let pending_hit = m.filtered_key_pending.len() == m.pending_forget.len()
        && m.filtered_key_pending
            .iter()
            .zip(&m.pending_forget)
            .all(|((bot, id), p)| bot == &p.bot && *id == p.fact.id);
    if m.filtered_key_valid
        && m.filtered_key_gen == m.facts_gen
        && m.filtered_key_len == m.facts.len()
        && same_fact(&m.filtered_key_first, m.facts.first())
        && same_fact(&m.filtered_key_last, m.facts.last())
        && m.filtered_key_query == m.query.text.trim()
        && m.filtered_key_seg == seg
        && m.filtered_key_bot == m.loaded_bot
        && pending_hit
    {
        s.library.memory.filtered_fresh = true;
        return;
    }
    let first = m
        .facts
        .first()
        .map(|f| (f.id, f.kind.clone(), f.shared, f.superseded_by.is_some()));
    let last = m
        .facts
        .last()
        .map(|f| (f.id, f.kind.clone(), f.shared, f.superseded_by.is_some()));
    #[cfg(test)]
    MEMORY_FILTER_RECOMPUTES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let filtered_idx: Vec<usize> = s
        .library
        .memory
        .facts
        .iter()
        .enumerate()
        .filter(|(_, f)| memory_fact_matches(seg, &f.kind, f.shared))
        .map(|(i, _)| i)
        .collect();
    let filtered_state: Vec<(i64, bool, bool)> = filtered_idx
        .iter()
        .map(|&i| {
            let f = &s.library.memory.facts[i];
            (f.id, f.superseded_by.is_some(), is_pending_forget(s, f.id))
        })
        .collect();
    let m = &mut s.library.memory;
    m.filtered_idx = filtered_idx;
    m.filtered_state = filtered_state;
    m.filtered_key_gen = m.facts_gen;
    m.filtered_key_len = m.facts.len();
    m.filtered_key_first = first;
    m.filtered_key_last = last;
    m.filtered_key_query = m.query.text.trim().to_string();
    m.filtered_key_seg = seg.to_string();
    m.filtered_key_bot = m.loaded_bot.clone();
    m.filtered_key_pending = m
        .pending_forget
        .iter()
        .map(|p| (p.bot.clone(), p.fact.id))
        .collect();
    m.filtered_key_valid = true;
    m.filtered_fresh = true;
    m.filtered_gen = m.filtered_gen.wrapping_add(1);
}

/// Refresh the cached skills table filter (`skill_visible_indices`)
/// and the expanded-keys fingerprints when either changes. Called
/// once per poll *on the Skills page only* (F2); the Skills table's
/// virtual rows read `visible_idx` and trust `visible_fresh`. Steady
/// state compares the stored input snapshot (fold-site generation,
/// length, first/last names, query, loaded bot) — no per-skill
/// hashing. The expanded-key sums are order-independent (HashSet
/// iteration order is unspecified) and stay poll-priced by the
/// expanded set size, which is user-paced, not data-paced.
pub fn ensure_skills_visible(s: &mut State) {
    // Order-independent: HashSet iteration order is unspecified.
    let mut efp: u64 = 0;
    let mut cfp: u64 = 0;
    for k in &s.expanded {
        if k.starts_with("skill/") || k.starts_with("delskill/") {
            efp = efp.wrapping_add(fnv_str(0x8422_3235_cbf2_9ce4, k));
        } else if k.starts_with("change/") {
            cfp = cfp.wrapping_add(fnv_str(0x8422_3235_cbf2_9ce4, k));
        }
    }
    s.library.skills.expanded_fp = efp;
    s.library.skills.changes_expanded_fp = cfp;
    let k = &s.library.skills;
    let same_name = |key: &Option<String>, item: Option<&SkillInfo>| match (key, item) {
        (None, None) => true,
        (Some(name), Some(sk)) => *name == sk.name,
        _ => false,
    };
    if k.visible_key_valid
        && k.visible_key_gen == k.skills_gen
        && k.visible_key_len == k.skills.len()
        && same_name(&k.visible_key_first, k.skills.first())
        && same_name(&k.visible_key_last, k.skills.last())
        && k.visible_key_query == k.query.text
        && k.visible_key_scope == k.filter_scope
        && k.visible_key_pinned == k.filter_pinned
        && k.visible_key_stale == k.filter_stale
        && k.visible_key_bot == k.loaded_bot
    {
        s.library.skills.visible_fresh = true;
        return;
    }
    #[cfg(test)]
    SKILLS_FILTER_RECOMPUTES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let first = k.skills.first().map(|sk| sk.name.clone());
    let last = k.skills.last().map(|sk| sk.name.clone());
    let query = k.query.text.clone();
    let fscope = k.filter_scope.clone();
    let fpinned = k.filter_pinned;
    let fstale = k.filter_stale;
    let bot = k.loaded_bot.clone();
    let sgen = k.skills_gen;
    let len = k.skills.len();
    s.library.skills.visible_idx = skill_filtered_indices(
        &s.library.skills.skills,
        &query,
        fscope.as_deref(),
        fpinned,
        fstale,
    );
    let k = &mut s.library.skills;
    k.visible_key_gen = sgen;
    k.visible_key_len = len;
    k.visible_key_first = first;
    k.visible_key_last = last;
    k.visible_key_query = query;
    k.visible_key_scope = fscope;
    k.visible_key_pinned = fpinned;
    k.visible_key_stale = fstale;
    k.visible_key_bot = bot;
    k.visible_key_valid = true;
    k.visible_fresh = true;
    k.visible_gen = k.visible_gen.wrapping_add(1);
}

/// Master-detail selection fallback (pure): the explicitly selected id
/// when it is still in the filtered list (an explicit click wins even
/// on a superseded/forgotten fact — the user asked for it), else the
/// first ACTIVE filtered fact (not superseded, not pending-forgotten),
/// else the first filtered fact, else `None`. Entries are
/// `(id, superseded, forgotten)`. Derived at render time, so changing
/// the filter/search never leaves a stale selection pointing at a fact
/// that is not shown, and the default never lands on a dead fact when
/// a live one is listed.
fn mem_resolved_selection(selected: Option<i64>, filtered: &[(i64, bool, bool)]) -> Option<i64> {
    if let Some(id) = selected {
        if filtered.iter().any(|(fid, _, _)| *fid == id) {
            return Some(id);
        }
    }
    filtered
        .iter()
        .find(|(_, superseded, forgotten)| !superseded && !forgotten)
        .map(|(fid, _, _)| *fid)
        .or_else(|| filtered.first().map(|(fid, _, _)| *fid))
}

/// Selection on a bot switch (pure): ids are per-wot rows, so a
/// selection from the previous wot must never carry over (it would
/// collide with an unrelated fact id on the new wot).
fn mem_selection_for_bot_change(
    selected: Option<i64>,
    old_bot: &str,
    new_bot: &str,
) -> Option<i64> {
    if old_bot == new_bot { selected } else { None }
}

/// Whole seconds left in the undo window, rounded up (a sub-second
/// remainder still reads as a second to undo). Pure.
fn mem_countdown_secs(deadline: Instant, now: Instant) -> u64 {
    let remaining = deadline.saturating_duration_since(now);
    remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0)
}

/// Short countdown label for the pinned undo bar (`5s`, `2m`, `1h` —
/// the hour form only shows for far demo deadlines; the real window
/// is seconds). Pure.
fn mem_countdown_label(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}h", secs / 3600)
    } else if secs >= 60 {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

/// The pending forget expiring soonest for `bot` (drives the pinned
/// undo bar). Pure.
fn mem_soonest_pending<'a>(pending: &'a [PendingForget], bot: &str) -> Option<&'a PendingForget> {
    pending
        .iter()
        .filter(|p| p.bot == bot)
        .min_by_key(|p| p.deadline)
}

/// Select a fact and reset the segment filter to All, so jumps
/// (Related / Superseded-by) land on a visible row even when the
/// current segment would hide the target.
fn mem_select_fact(st: &mut State, id: i64) {
    st.library.memory.selected_fact = Some(id);
    for other in ["all", "facts", "preferences", "shared"] {
        st.expanded.remove(&format!("memseg:{other}"));
    }
    st.expanded.insert("memseg:all".to_string());
}

/// Segmented kind filter: full-width neutral track, equal segments, one
/// stable-keyed raised pill whose slot is set by grow-weighted spacers,
/// so selection slides (REFLOW container, pill on SNAP) instead of
/// swapping discretely. Neutral always — never a wot colour.
fn memory_segmented(s: &State) -> El {
    let selected = memory_segment(s);
    let sel_idx: usize = match selected {
        "facts" => 1,
        "preferences" => 2,
        "shared" => 3,
        _ => 0,
    };
    let seg = |key: &str, id: &'static str, label: &str| {
        let is_selected = selected == id;
        let pressed_key = format!("memseg:{id}");
        el().key(key.to_string())
            .role("button")
            .label(label.to_string())
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(28.0)
            .center()
            .radius(R_CHIP)
            .motion(motion::SNAP)
            .on_press(move |st: &mut State| {
                // B-B1 expiry tick: switching the filter is a library
                // entry point, so an expired pending forget flushes here.
                flush_expired_pending_forgets(st, Instant::now());
                for other in ["all", "facts", "preferences", "shared"] {
                    st.expanded.remove(&format!("memseg:{other}"));
                }
                st.expanded.insert(pressed_key.clone());
            })
            .child(
                text(label.to_string())
                    .font(body(13.0, if is_selected { 600.0 } else { 500.0 }))
                    .color(c(if is_selected { TEXT } else { TEXT3 }))
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
    };
    let mut pill_row = row()
        .key("memory-filter-pillrow")
        .w_full()
        .h(36.0)
        .px(4.0)
        .gap(4.0)
        .center_y()
        .motion(motion::REFLOW);
    if sel_idx > 0 {
        pill_row = pill_row.child(
            el().key("memory-filter-pill-sp-before")
                .grow(sel_idx as f32)
                .h(28.0),
        );
    }
    pill_row = pill_row.child(
        el().key("memory-filter-pill")
            .grow(1.0)
            .h(28.0)
            .radius(R_INNER)
            .fill(c(BUBBLE_BOT))
            .motion(motion::SNAP)
            .transition(enter_snap()),
    );
    if sel_idx < 3 {
        pill_row = pill_row.child(
            el().key("memory-filter-pill-sp-after")
                .grow((3 - sel_idx) as f32)
                .h(28.0),
        );
    }
    // Counts describe ALL loaded facts (last unfiltered snapshot when
    // present); an active search filters the list, never the counts.
    let counts = if s.library.memory.counts_all[0] > 0 {
        s.library.memory.counts_all
    } else {
        memory_segment_counts(&s.library.memory.facts)
    };
    let label_all = format!("All facts \u{b7} {}", counts[0]);
    let label_facts = format!("Facts \u{b7} {}", counts[1]);
    let label_prefs = format!("Preferences \u{b7} {}", counts[2]);
    let label_shared = format!("Shared \u{b7} {}", counts[3]);
    let label_row = row()
        .key("memory-filter-labels")
        .w_full()
        .h(36.0)
        .px(4.0)
        .gap(4.0)
        .center_y()
        .child(seg("memory-filter-all", "all", &label_all))
        .child(seg("memory-filter-facts", "facts", &label_facts))
        .child(seg(
            "memory-filter-preferences",
            "preferences",
            &label_prefs,
        ))
        .child(seg("memory-filter-shared", "shared", &label_shared));
    el().key("memory-filter")
        .w_full()
        .h(36.0)
        .radius(R_CONTROL)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .motion(motion::REFLOW)
        .child(pill_row.absolute(0.0, 0.0))
        .child(label_row.absolute(0.0, 0.0))
}

/// Compact selectable memory row (M3 left pane, ~340px) built for
/// list-glance: top line is the 28px kind chip + an explicit visibility
/// word (Shared/Private on EVERY row, forgotten included) + #id; then
/// a 3-line head+tail preview so distinguishing tails stay visible;
/// then a micro-meta line (`★4 · 2d · dreamed`, SR label "Importance
/// 4 of 5") with tags and any superseded state. A pending-forgotten
/// row adds an always-visible Forgotten tag + Undo (never hover-only).
/// Clicking the row selects the fact (`selected_fact`).
fn mem_row(s: &State, f: &MemoryFact, idx: usize, selected: bool) -> El {
    let fid = f.id;
    let superseded = f.superseded_by.is_some();
    let forgotten = is_pending_forget(s, fid);
    let kind_label = mem_kind_label(&f.kind);
    // 3-line preview budget from the measured row width (capped at the
    // 340px pane's text width so the tier fallback cannot overfill),
    // rendered head+tail: ~budget-41 head chars + "…" + 40 tail chars.
    let clamp_w = memory_clamp_width(s, fid).min(300.0);
    let budget_3line = memory_clamp_budget_chars(clamp_w, 13.0).max(3);
    let tail_n = 40.min(budget_3line / 3).max(1);
    let head_n = budget_3line.saturating_sub(tail_n + 1).max(1);
    let preview = mem_head_tail_preview(&f.text, head_n, tail_n);

    let mut top = row()
        .key(format!("memrow-top/{fid}"))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(mem_kind_chip(
            format!("memrow-kind/{fid}"),
            &kind_label,
            forgotten,
        ))
        .child(mem_visibility_word(
            format!("memrow-vis/{fid}"),
            f.shared,
            forgotten,
        ));
    top = top
        .child(el().key(format!("memrow-spacer/{fid}")).grow(1.0))
        .child(
            text(format!("#{fid}"))
                .key(format!("memrow-id/{fid}"))
                .font(body(13.0, 400.0))
                .color(c(MUTED))
                .shrink(),
        );

    let mut micro = row()
        .key(format!("memrow-micro/{fid}"))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(mem_row_meta(f, now_ms()))
                .key(format!("memrow-meta/{fid}"))
                .label(format!("Importance {} of 5", f.importance.min(5)))
                .font(body(13.0, 400.0))
                .color(if forgotten { c(MUTED) } else { c(TEXT3) })
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if superseded {
        micro = micro.child(
            text("superseded".to_string())
                .key(format!("memrow-superseded/{fid}"))
                .font(body(13.0, 400.0))
                .color(c(MUTED))
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }
    micro = micro.child(el().key(format!("memrow-micro-spacer/{fid}")).grow(1.0));
    if !f.tags.is_empty() {
        let tags = f
            .tags
            .iter()
            .map(|t| format!("#{t}"))
            .collect::<Vec<_>>()
            .join(" ");
        micro = micro.child(
            text(tags)
                .key(format!("memrow-tags/{fid}"))
                .font(body(13.0, 400.0))
                .color(c(MUTED))
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }

    let mut col_el = col()
        .key(format!("memrow/{fid}"))
        .role("button")
        .label(format!("Select fact #{fid}"))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(6.0)
        .radius(R_CONTROL)
        .hover_fill(c(SURFACE2))
        .press_scale(0.99)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        // Capped: with virtual rows, deep rows mount on scroll — an
        // uncapped idx*0.03 delay would hide them for minutes.
        .enter_delay(idx.min(12) as f32 * 0.03)
        .on_press(move |st: &mut State| {
            st.library.memory.selected_fact = Some(fid);
        })
        .on_layout_tx(move |st: &mut State, rect: [f32; 4], tx: &mut Tx| {
            let w = rect[2];
            let old = st.library.memory.row_widths.get(&fid).copied();
            match old {
                Some(old) if (old - w).abs() <= 0.5 => tx.live_only(),
                _ => {
                    st.library.memory.row_widths.insert(fid, w);
                }
            }
        })
        .child(top)
        .child(mem_wrap_text(
            format!("memrow-text/{fid}"),
            &preview,
            if forgotten {
                c(MUTED)
            } else if superseded {
                c(TEXT3)
            } else {
                c(TEXT2)
            },
            body(13.0, 400.0),
            false,
        ))
        .child(micro);

    if forgotten {
        col_el = col_el.child(
            row()
                .key(format!("memrow-forgotline/{fid}"))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text("Forgotten".to_string())
                        .key(format!("memrow-forgotten/{fid}"))
                        .font(body(13.0, 600.0))
                        .color(c(MUTED))
                        .shrink(),
                )
                .child(el().key(format!("memrow-forgot-spacer/{fid}")).grow(1.0))
                .child(mem_action(
                    format!("memrow-undo/{fid}"),
                    "Undo",
                    c(TEXT),
                    true,
                    move |st: &mut State| mem_do_undo(st, fid),
                )),
        );
    }
    if selected {
        col_el = col_el.fill(c(SURFACE2)).border(1.0, c(BORDER2));
    } else {
        col_el = col_el.fill(c(SURFACE));
    }
    col_el
}

/// Ids of facts sharing at least one tag with `f` (excluding itself),
/// in list order — the detail pane's Related section. Pure.
fn mem_related_ids(facts: &[MemoryFact], f: &MemoryFact) -> Vec<i64> {
    if f.tags.is_empty() {
        return Vec::new();
    }
    facts
        .iter()
        .filter(|other| other.id != f.id && other.tags.iter().any(|t| f.tags.contains(t)))
        .map(|other| other.id)
        .collect()
}

/// Right-hand detail pane for the selected fact (M3): large kind chip
/// header (the chip says the kind — no duplicated Kind meta or
/// visibility word), full content, bare-valued meta grid, a Related
/// section (tag-sharing facts, clickable), a clickable Superseded-by
/// jump when present, provenance, and the real action row. Sharing
/// arms an inline confirm first; Forget goes through the deferred
/// pending-forget (Undo lives in the pinned bar + on the row).
/// Superseded facts keep their honest note + jump and no actions.
fn mem_detail_pane(s: &State, f: &MemoryFact) -> El {
    let fid = f.id;
    let superseded = f.superseded_by.is_some();
    let forgotten = is_pending_forget(s, fid);
    let kind_label = mem_kind_label(&f.kind);
    let bot = effective_bot(&s.library.memory.loaded_bot, s);

    let meta_text = |key: String, txt: String, fg: &str, wt: f32| {
        text(txt)
            .key(key)
            .font(body(13.0, wt))
            .color(c(fg))
            .shrink()
            .min_w(0.0)
            .truncate()
    };

    let head = row()
        .key(format!("memdetail-head/{fid}"))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(mem_kind_chip_large(
            format!("memdetail-kind/{fid}"),
            &kind_label,
            forgotten,
        ))
        .child(el().key(format!("memdetail-spacer/{fid}")).grow(1.0))
        .child(
            text(format!("#{fid}"))
                .key(format!("memdetail-id/{fid}"))
                .font(body(13.0, 400.0))
                .color(c(MUTED))
                .shrink(),
        );

    let mut pane = col()
        .key(format!("memdetail/{fid}"))
        .w_full()
        .px(16.0)
        .py(16.0)
        .gap(8.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .child(head)
        .child(mem_wrap_text(
            format!("memdetail-text/{fid}"),
            &f.text,
            if forgotten {
                c(MUTED)
            } else if superseded {
                c(TEXT3)
            } else {
                c(TEXT)
            },
            body(14.0, 400.0),
            false,
        ));

    if superseded {
        if let Some(by) = f.superseded_by {
            pane = pane.child(mem_wrap_text(
                format!("memdetail-superseded-note/{fid}"),
                &format!(
                    "Superseded \u{2014} replaced by #{by}. This is the old wording, kept for the record; it takes no actions."
                ),
                c(MUTED),
                body(13.0, 400.0),
                false,
            ));
            pane = pane.child(
                el().key(format!("memdetail-superseded-jump/{fid}"))
                    .role("button")
                    .label(format!("View fact #{by}"))
                    .px(8.0)
                    .py(6.0)
                    .radius(R_CHIP)
                    .hover_fill(c(SURFACE2))
                    .press_scale(0.99)
                    .motion(motion::SNAP)
                    .on_press(move |st: &mut State| mem_select_fact(st, by))
                    .child(
                        text(format!("Superseded by \u{2192} #{by}"))
                            .key(format!("memdetail-superseded-jump-text/{fid}"))
                            .font(body(13.0, 600.0))
                            .color(c(TEXT2))
                            .shrink(),
                    ),
            );
        }
    }
    if forgotten {
        pane = pane.child(mem_wrap_text(
            format!("memdetail-forgotten-note/{fid}"),
            "Forgotten \u{2014} Undo keeps it; nothing has been sent yet.",
            c(MUTED),
            body(13.0, 400.0),
            false,
        ));
    }

    let source = fact_source_label(&f.source);
    let importance_value = row()
        .key(format!("memdetail-importance/{fid}"))
        .gap(8.0)
        .min_w(0.0)
        .center_y()
        .child(mem_stars(
            format!("memdetail-stars/{fid}"),
            f.importance,
            forgotten,
        ))
        .child(meta_text(
            format!("memdetail-importance-n/{fid}"),
            format!("{} of 5", f.importance.min(5)),
            MUTED,
            400.0,
        ));
    let visibility = if f.shared {
        "All wots can use this".to_string()
    } else {
        format!("Private to {}", s.bot_tag(&bot))
    };
    let tags_value = if f.tags.is_empty() {
        None
    } else {
        Some(
            f.tags
                .iter()
                .map(|t| format!("#{t}"))
                .collect::<Vec<_>>()
                .join(" \u{b7} "),
        )
    };
    let grid = col()
        .key(format!("memdetail-meta/{fid}"))
        .w_full()
        .gap(8.0)
        .child(
            row()
                .key(format!("memdetail-meta-row1/{fid}"))
                .w_full()
                .gap(16.0)
                .child(mem_meta_item(
                    &format!("memdetail-meta-visibility/{fid}"),
                    "Visibility",
                    meta_text(
                        format!("memdetail-meta-visibility-v/{fid}"),
                        visibility,
                        TEXT2,
                        400.0,
                    ),
                ))
                .child(mem_meta_item(
                    &format!("memdetail-meta-importance/{fid}"),
                    "Importance",
                    importance_value,
                )),
        )
        .child(
            row()
                .key(format!("memdetail-meta-row2/{fid}"))
                .w_full()
                .gap(16.0)
                .child(mem_meta_item(
                    &format!("memdetail-meta-source/{fid}"),
                    "Source",
                    meta_text(
                        format!("memdetail-meta-source-v/{fid}"),
                        if source.is_empty() {
                            "\u{2014}".to_string()
                        } else {
                            source
                        },
                        TEXT2,
                        400.0,
                    ),
                ))
                .child(mem_meta_item(
                    &format!("memdetail-meta-updated/{fid}"),
                    "Updated",
                    meta_text(
                        format!("memdetail-meta-updated-v/{fid}"),
                        fact_age_label(f.updated_at_ms, now_ms())
                            .unwrap_or_else(|| "\u{2014}".to_string()),
                        TEXT2,
                        400.0,
                    ),
                )),
        )
        .child(
            row()
                .key(format!("memdetail-meta-row3/{fid}"))
                .w_full()
                .gap(16.0)
                .child(mem_meta_item(
                    &format!("memdetail-meta-recalled/{fid}"),
                    "Recalled",
                    meta_text(
                        format!("memdetail-meta-recalled-v/{fid}"),
                        format!("\u{d7}{}", f.use_count),
                        TEXT2,
                        400.0,
                    ),
                ))
                .child(match &tags_value {
                    Some(tags) => mem_meta_item(
                        &format!("memdetail-meta-tags/{fid}"),
                        "Tags",
                        meta_text(
                            format!("memdetail-meta-tags-v/{fid}"),
                            tags.clone(),
                            TEXT3,
                            400.0,
                        ),
                    ),
                    None => el()
                        .key(format!("memdetail-meta-tags-spacer/{fid}"))
                        .grow(1.0),
                }),
        );
    pane = pane.child(grid);

    // Related: facts sharing a tag, clickable to select (and reset the
    // segment filter so the target is visible).
    let related_ids = mem_related_ids(&s.library.memory.facts, f);
    if !related_ids.is_empty() {
        let mut related = col()
            .key(format!("memdetail-related/{fid}"))
            .w_full()
            .gap(2.0)
            .child(mem_section_label(
                &format!("memdetail-related-head/{fid}"),
                "Related",
            ));
        for rid in related_ids {
            if let Some(rf) = s.library.memory.facts.iter().find(|x| x.id == rid) {
                let rkind = mem_kind_label(&rf.kind);
                let rpreview = mem_head_tail_preview(&rf.text, 44, 15);
                related = related.child(
                    el().key(format!("memdetail-related/{rid}"))
                        .role("button")
                        .label(format!("View related fact #{rid}"))
                        .w_full()
                        .px(8.0)
                        .py(4.0)
                        .radius(R_CHIP)
                        .hover_fill(c(SURFACE2))
                        .press_scale(0.99)
                        .motion(motion::SNAP)
                        .on_press(move |st: &mut State| mem_select_fact(st, rid))
                        .child(
                            text(format!("#{rid} {rkind} \u{b7} {rpreview}"))
                                .key(format!("memdetail-related-text/{rid}"))
                                .font(body(13.0, 400.0))
                                .color(c(TEXT2))
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                );
            }
        }
        pane = pane.child(related);
    }

    // Action row: real buttons. Forgotten facts are handled by the
    // pinned undo bar (below the scrolling pane) and their row Undo;
    // superseded facts take no actions (note + jump above).
    if !forgotten && !superseded {
        let was_shared = f.shared;
        let arm_key = format!("memsharearm:{fid}");
        let armed = s.expanded.contains(&arm_key);
        if !was_shared && armed {
            let confirm_key = arm_key.clone();
            let cancel_key = arm_key.clone();
            pane = pane.child(
                row()
                    .key(format!("memdetail-actions/{fid}"))
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .flex_wrap()
                    .child(
                        text("Share with all wots?")
                            .key(format!("memdetail-share-confirm-text/{fid}"))
                            .font(body(13.0, 600.0))
                            .color(c(TEXT))
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(pill_button(
                        format!("memdetail-share-confirm/{fid}"),
                        "Confirm".into(),
                        false,
                        move |st: &mut State| {
                            st.expanded.remove(&confirm_key);
                            mem_do_share(st, fid, false);
                        },
                    ))
                    .child(pill_button(
                        format!("memdetail-share-cancel/{fid}"),
                        "Cancel".into(),
                        false,
                        move |st: &mut State| {
                            st.expanded.remove(&cancel_key);
                        },
                    )),
            );
        } else {
            let share_label = if was_shared {
                format!("Make private to {}", s.bot_tag(&bot))
            } else {
                "Share with every wot".to_string()
            };
            let arm_key_press = arm_key.clone();
            pane = pane.child(
                row()
                    .key(format!("memdetail-actions/{fid}"))
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .flex_wrap()
                    .child(pill_button(
                        format!("memdetail-share/{fid}"),
                        share_label,
                        false,
                        move |st: &mut State| {
                            if was_shared {
                                mem_do_share(st, fid, true);
                            } else {
                                // Sharing is the wide door: arm an inline
                                // confirm; the second click executes.
                                st.expanded.insert(arm_key_press.clone());
                            }
                        },
                    ))
                    .child(pill_button(
                        format!("memdetail-forget/{fid}"),
                        "Forget".into(),
                        false,
                        move |st: &mut State| mem_do_forget(st, fid),
                    )),
            );
        }
    }
    pane
}

/// Gentle float for the Empty state's centred owner bot: y 0 -> -4 -> 0
/// over 2.4s, repeating (the avatar-blink sequence pattern).
static MEM_FLOAT_BEATS: [Beat; 3] = [
    Beat::new(0.0).translate(0.0, 0.0),
    Beat::new(1.2).translate(0.0, -4.0),
    Beat::new(2.4).translate(0.0, 0.0),
];

/// Loading skeleton: two real-row-shaped rows (chip bar, meta bar, body
/// bars, bottom bar) at SURFACE2, opacity pulse paced at fps30.
fn memory_skeleton_rows() -> El {
    let bar = |key: &str, width: Option<f32>, height: f32, phase: f64| {
        let mut b = el()
            .key(key.to_string())
            .h(height)
            .radius(height / 2.0)
            .fill(c(SURFACE2));
        if crate::ambient_animations() {
            b = b.looping(LoopSpec::opacity(1.6, phase, 0.55, 1.0).fps(30.0));
        }
        b = match width {
            Some(w) => b.w(w),
            None => b.w_full(),
        };
        b
    };
    let skeleton_row = |suffix: &str, phase: f64| {
        col()
            .key(format!("memory-skel-row-{suffix}"))
            .w_full()
            .py(12.0)
            .gap(6.0)
            .child(
                row()
                    .key(format!("memory-skel-meta-{suffix}"))
                    .gap(8.0)
                    .center_y()
                    .child(bar(
                        &format!("memory-skel-chip-{suffix}"),
                        Some(72.0),
                        24.0,
                        phase,
                    ))
                    .child(bar(
                        &format!("memory-skel-metabar-{suffix}"),
                        Some(56.0),
                        10.0,
                        phase,
                    )),
            )
            .child(bar(
                &format!("memory-skel-body1-{suffix}"),
                None,
                12.0,
                phase,
            ))
            .child(bar(
                &format!("memory-skel-body2-{suffix}"),
                Some(120.0),
                12.0,
                phase,
            ))
            .child(bar(
                &format!("memory-skel-bottom-{suffix}"),
                Some(72.0),
                10.0,
                phase,
            ))
    };
    col()
        .key("memory-skeleton")
        .w_full()
        .gap(0.0)
        .child(skeleton_row("1", 0.0))
        .child(
            el().key("memory-skel-hairline")
                .w_full()
                .h(1.0)
                .fill(c(BORDER)),
        )
        .child(skeleton_row("2", 0.4))
}

/// Empty state: centred floating owner bot (56px hero, translate
/// sequence over the avatar breathe), name, one-line guide, one action.
fn memory_empty_state(s: &State, bot_name: &str) -> El {
    let bot_id = s.display_bot();
    let bot_id = if bot_id.is_empty() {
        "default".to_string()
    } else {
        bot_id
    };
    let face = match s.bot(&bot_id) {
        Some(b) => avatar(b, 56.0, 0, false),
        None => el()
            .key("memory-empty-face-fallback")
            .size(56.0, 56.0)
            .radius(28.0)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER2)),
    };
    let mut face_float = el().key("memory-empty-face-float").size(56.0, 56.0);
    if crate::ambient_animations() {
        face_float = face_float.sequence(Sequence::new(&MEM_FLOAT_BEATS).repeating());
    }
    let face_float = face_float.child(face);
    col()
        .key("memory-empty")
        .w_full()
        .py(24.0)
        .gap(6.0)
        .child(
            row()
                .key("memory-empty-face-row")
                .w_full()
                .center()
                .child(face_float),
        )
        .child(
            row()
                .key("memory-empty-name-row")
                .w_full()
                .mt(6.0)
                .center()
                .child(
                    text(bot_name.to_string())
                        .key("memory-empty-name")
                        .font(body(15.0, 600.0))
                        .color(c(TEXT))
                        .shrink(),
                ),
        )
        .child(mem_wrap_text(
            "memory-empty-text".to_string(),
            &format!(
                "No facts yet \u{2014} ask {bot_name} to remember something and it lands here."
            ),
            c(TEXT3),
            body(13.0, 400.0),
            true,
        ))
        .child(
            row()
                .key("memory-empty-btnrow")
                .w_full()
                .center()
                .child(mem_action(
                    "memory-empty-chat".to_string(),
                    "Go to chat",
                    c(TEXT2),
                    false,
                    |st: &mut State| {
                        settings_page::close(st);
                    },
                )),
        )
}

/// Search-pill border from the field's real focus state (B-B5, proof
/// frame B-C4): tapping the `memory-search` field sets
/// `TextEdit.focused`, and the pill then renders the 1.5px neutral
/// brightest-text ring in the shipped page — no specimen or faked state.
/// Unfocused keeps the 1px hairline-strong border.
fn memory_search_border(focused: bool) -> (f32, &'static str) {
    if focused { (1.5, TEXT) } else { (1.0, BORDER2) }
}

pub fn memory_view(s: &State) -> El {
    let m = &s.library.memory;
    let bot = effective_bot(&m.loaded_bot, s);

    let mut page = col()
        .key("memory-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(12.0);

    let bot_name = s.bot_label(&bot);
    let face = match s.bot(&bot) {
        Some(b) => avatar(b, 28.0, 0, false),
        None => el()
            .key("memory-owner-face-fallback")
            .size(28.0, 28.0)
            .radius(14.0)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER2)),
    };
    // Search pill: drawn icon inside, field transparent. Focus ring
    // (B-B5): `TextEdit.focused` exists in the kit (the Settings field
    // pattern, `field_border`: focused -> 1.5px TEXT border), so the
    // pill border switches to the neutral brightest outline while the
    // query field is focused — a real ring, not a faked specimen.
    let (search_border_w, search_border_c) = memory_search_border(m.query.focused);
    let field = text_input(&m.query, body(13.0, 400.0))
        .key("memory-search")
        .label("Search facts")
        .placeholder("Search facts", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .single_line()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(34.0)
        .px(0.0)
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.library.memory.query)
        .on_submit(submit_memory_search);
    let search_pill = row()
        .key("memory-search-pill")
        .w_full()
        .h(34.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(search_border_w, c(search_border_c))
        .motion(motion::SNAP)
        .child(mem_search_icon("memory-search-icon"))
        .child(field);
    let mut head_row = row()
        .key("memory-head")
        .w_full()
        .flex_wrap()
        .gap(12.0)
        .center_y()
        .child(face)
        .child(
            col()
                .key("memory-head-col")
                .grow(1.0)
                .shrink()
                .min_w(MEM_HEAD_COL_MIN_W)
                .gap(4.0)
                .child(
                    row()
                        .key("memory-subtitle")
                        .flex_wrap()
                        .gap(0.0)
                        .center_y()
                        .child(
                            text(bot_name.clone())
                                .key("memory-head-name")
                                .font(body(13.0, 600.0))
                                .color(c(TEXT2))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            text(" \u{b7} private unless marked shared")
                                .key("memory-head-sub")
                                .font(body(13.0, 400.0))
                                .color(c(TEXT3))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                ),
        )
        .child(
            // Search grows to the 240px cap at wide widths and keeps a
            // usable floor below that (flex_wrap moves it + Dream now to
            // the next line when the narrow pane cannot fit both).
            col()
                .key("memory-search-box")
                .grow(1.0)
                .shrink()
                .min_w(MEM_SEARCH_MIN_W)
                .max_w(240.0)
                .child(search_pill),
        );
    if !m.query.text.trim().is_empty() {
        head_row = head_row.child(mini_pill(
            "memory-search-clear",
            "Clear",
            false,
            |st: &mut State| {
                st.library.memory.query.clear();
                refresh_memory(st);
            },
        ));
    }
    head_row = head_row.child(pill_button(
        "memory-dream".into(),
        "Dream now".into(),
        false,
        move |st: &mut State| {
            // B-B1 expiry tick: Dream now is a library entry point too.
            flush_expired_pending_forgets(st, Instant::now());
            let b = st.library.memory.loaded_bot.clone();
            if b.is_empty() {
                return;
            }
            if st.connected {
                let _ = send_op(st, serde_json::json!({ "type": "dream", "bot": b }));
                st.library.memory.status = "Dreaming — reading recent conversations…".into();
            } else {
                st.library.memory.status = "Demo — connect wotd to dream.".into();
            }
        },
    ));
    page = page.child(head_row);
    // Wot switcher inside Settings > Memory (the sidebar is behind the
    // modal scrim, so this is the only in-place way to read another wot's
    // memory). Same row Skills/MCP/Secrets use; the memory branch resets
    // selection/drafts for the picked wot.
    page = page.child(bot_chips(s, "memory", &bot, true));

    if !m.status.is_empty() {
        page = page.child(
            text(m.status.clone())
                .key("memory-status")
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .w_full(),
        );
    }

    if m.stats_messages > 0 || m.stats_active > 0 || !m.facts.is_empty() {
        page = page.child(
            text(format!(
                "{} memories · {} superseded · {} messages indexed · {} not yet digested",
                m.stats_active, m.stats_superseded, m.stats_messages, m.stats_undigested
            ))
            .key("memory-stats")
            .font(body(13.0, 400.0))
            .color(c(TEXT3))
            .w_full()
            .wrap()
            .shrink()
            .min_w(0.0),
        );
    }

    // ---- facts first (B-B3): header -> search -> status/stats ->
    // segmented filter -> fact rows, so the first fact is legible at
    // 800px tall. Core notes render below the list (see after the list
    // states); history stays last.
    // ---- facts: segmented filter, then the list area (loading /
    // error / empty / no-results states replace the list in place).
    page = page.child(memory_segmented(s));
    // Core-notes anchor above the panes: jumps the page scroll to the
    // notes section below (`Tx::scroll_key_to`, the mcp-edit pattern).
    page = page.child(
        row()
            .key("memory-notes-anchor")
            .role("button")
            .label("Core notes — jump to USER.md and MEMORY.md")
            .h(28.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(R_CHIP)
            .hover_fill(c(SURFACE2))
            .press_scale(0.99)
            .motion(motion::SNAP)
            .on_press(|_st: &mut State, tx: &mut Tx| {
                tx.scroll_key_to("memory-notes-head", 16.0);
            })
            .child(
                text("Core notes \u{2193} USER.md \u{b7} MEMORY.md")
                    .key("memory-notes-anchor-text")
                    .font(body(13.0, 600.0))
                    .color(c(TEXT2))
                    .shrink(),
            ),
    );
    let seg = memory_segment(s);
    let query_text = m.query.text.trim().to_string();
    // Cached filter (poll-maintained, MED 9/F2). `cache_fresh` is the
    // flag poll's ensure set this cycle — the view trusts it instead
    // of re-hashing every fact per frame. A view rendered without a
    // preceding poll (`filtered_fresh` false) falls back to the
    // materialized list below instead of reading a stale cache.
    let cache_fresh = m.filtered_fresh;
    let filtered_empty = if cache_fresh {
        m.filtered_idx.is_empty()
    } else {
        !m.facts
            .iter()
            .any(|f| memory_fact_matches(seg, &f.kind, f.shared))
    };
    let nothing_loaded = m.facts.is_empty() && m.blocks.is_empty();
    let show_loading = m.loading && nothing_loaded;
    let show_error = !show_loading
        && nothing_loaded
        && (m.load_failed || (m.loading && !s.error_note.is_empty()));
    if show_loading {
        page = page.child(memory_skeleton_rows());
    } else if show_error {
        page = page.child(
            col()
                .key("memory-error")
                .w_full()
                .gap(6.0)
                .child(mem_wrap_text(
                    "memory-error-text".to_string(),
                    "Couldn't load memories.",
                    c(TEXT2),
                    body(13.0, 400.0),
                    false,
                ))
                .child(mem_wrap_text(
                    "memory-error-sub".to_string(),
                    "Nothing was changed. Try again.",
                    c(TEXT3),
                    body(13.0, 400.0),
                    false,
                ))
                .child(
                    row()
                        .key("memory-error-btnrow")
                        .w_full()
                        .justify_start()
                        .child(mem_action(
                            "memory-error-retry".to_string(),
                            "Retry",
                            c(TEXT2),
                            false,
                            |st: &mut State| {
                                st.error_note.clear();
                                refresh_memory(st);
                            },
                        )),
                ),
        );
    } else if m.facts.is_empty() && query_text.is_empty() {
        page = page.child(memory_empty_state(s, &bot_name));
    } else if filtered_empty {
        let (hint, button_label) = if query_text.is_empty() {
            ("No facts match this filter.".to_string(), "Show all facts")
        } else {
            (
                format!("No results for \u{201c}{query_text}\u{201d}."),
                "Clear search",
            )
        };
        let had_query = !query_text.is_empty();
        page = page.child(
            col()
                .key("memory-noresults")
                .w_full()
                .gap(6.0)
                .child(mem_wrap_text(
                    "memory-noresults-text".to_string(),
                    &hint,
                    c(TEXT2),
                    body(13.0, 400.0),
                    false,
                ))
                .child(
                    row()
                        .key("memory-noresults-btnrow")
                        .w_full()
                        .justify_start()
                        .child(mem_action(
                            "memory-noresults-clear".to_string(),
                            button_label,
                            c(TEXT2),
                            false,
                            move |st: &mut State| {
                                if had_query {
                                    st.library.memory.query.clear();
                                } else {
                                    for other in ["all", "facts", "preferences", "shared"] {
                                        st.expanded.remove(&format!("memseg:{other}"));
                                    }
                                    st.expanded.insert("memseg:all".to_string());
                                }
                                refresh_memory(st);
                            },
                        )),
                ),
        );
    } else {
        // M3 master-detail: LEFT selectable list (~340px, own scroll),
        // RIGHT detail pane for the resolved selection (own scroll,
        // with a pinned undo bar under it while a forget is pending).
        // Selection is derived (`mem_resolved_selection`): an explicit
        // click wins while still filtered in, else the first ACTIVE
        // filtered fact.
        let (resolved_id, selected_fact) = if cache_fresh {
            let rid = mem_resolved_selection(m.selected_fact, &m.filtered_state);
            let sf = rid.and_then(|id| m.facts.iter().find(|f| f.id == id));
            (rid, sf)
        } else {
            let filtered: Vec<&MemoryFact> = m
                .facts
                .iter()
                .filter(|f| memory_fact_matches(seg, &f.kind, f.shared))
                .collect();
            let filtered_state: Vec<(i64, bool, bool)> = filtered
                .iter()
                .map(|f| (f.id, f.superseded_by.is_some(), is_pending_forget(s, f.id)))
                .collect();
            let rid = mem_resolved_selection(m.selected_fact, &filtered_state);
            let sf = filtered.iter().find(|f| Some(f.id) == rid).copied();
            (rid, sf)
        };
        let list = if cache_fresh {
            // Virtualized fact rows (MED 9): only the mounted window is
            // built; keys are fact ids, builders read the cached
            // filtered indices. The pinned undo bar stays OUTSIDE this
            // list (a sibling in the detail pane below), never a row.
            let count = m.filtered_idx.len();
            let version = (
                m.filtered_gen,
                resolved_id.unwrap_or(i64::MIN),
                m.selected_fact.unwrap_or(i64::MIN),
                s.appearance_gen,
            );
            let row_h = 112.0 * theme::text_scale();
            col()
                .key("memory-facts")
                .w_full()
                .px(8.0)
                .py(8.0)
                .gap(4.0)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    count,
                    row_h,
                    |s: &State, i| {
                        s.library
                            .memory
                            .filtered_idx
                            .get(i)
                            .and_then(|&fi| s.library.memory.facts.get(fi))
                            .map(|f| std::borrow::Cow::Owned(format!("memrow/{}", f.id)))
                            .unwrap_or_else(|| std::borrow::Cow::Borrowed("memrow-missing"))
                    },
                    move |s: &State, i| match s
                        .library
                        .memory
                        .filtered_idx
                        .get(i)
                        .and_then(|&fi| s.library.memory.facts.get(fi))
                    {
                        Some(f) => mem_row(s, f, i, Some(f.id) == resolved_id),
                        None => el().key(format!("memrow-missing/{i}")).h(row_h),
                    },
                )
                .virtual_rows_version(version)
        } else {
            let filtered: Vec<&MemoryFact> = m
                .facts
                .iter()
                .filter(|f| memory_fact_matches(seg, &f.kind, f.shared))
                .collect();
            let mut list = col().key("memory-facts").w_full().px(8.0).py(8.0).gap(4.0);
            for (shown_idx, f) in filtered.iter().enumerate() {
                list = list.child(mem_row(s, f, shown_idx, Some(f.id) == resolved_id));
            }
            list
        };
        // Responsive master-detail: side-by-side when the pane is wide
        // enough, stacked (each pane full-width and its own scroll) when
        // the Settings modal leaves a narrow content column.
        let wide_panes = m.panes_w >= MEM_PANES_WIDE_MIN_W;
        let mut list_pane = col()
            .key("memory-list-pane")
            .shrink()
            .min_h(0.0)
            .radius(R_CARD)
            .fill(c(SURFACE))
            .border(1.0, c(BORDER2))
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(list);
        list_pane = if wide_panes {
            list_pane.w(MEM_LIST_W).h_full()
        } else {
            list_pane.w_full().h(MEM_NARROW_LIST_H)
        };
        let detail_scroll = col()
            .key("memory-detail-scroll")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(match selected_fact {
                Some(f) => mem_detail_pane(s, f),
                None => col()
                    .key("memdetail-empty")
                    .w_full()
                    .px(16.0)
                    .py(16.0)
                    .child(
                        text("Select a fact to see it here.")
                            .key("memdetail-empty-text")
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .shrink(),
                    ),
            });
        let mut detail_pane = col()
            .key("memory-detail-pane")
            .shrink()
            .min_h(0.0)
            .radius(R_CARD)
            .fill(c(SURFACE))
            .border(1.0, c(BORDER2));
        detail_pane = if wide_panes {
            detail_pane
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .child(detail_scroll)
        } else {
            detail_pane
                .w_full()
                .h(MEM_NARROW_DETAIL_H)
                .child(detail_scroll)
        };
        // Pinned undo bar: while any forget for this wot is pending it
        // stays at the pane bottom with its countdown + Undo, surviving
        // selection and filter changes (the soonest-expiring wins).
        let pending_bot = if m.loaded_bot.is_empty() {
            bot.clone()
        } else {
            m.loaded_bot.clone()
        };
        if let Some(pf) = mem_soonest_pending(&m.pending_forget, &pending_bot) {
            let pfid = pf.fact.id;
            let secs = mem_countdown_secs(pf.deadline, Instant::now());
            detail_pane = detail_pane
                .child(
                    el().key("memdetail-undobar-line")
                        .w_full()
                        .h(1.0)
                        .fill(c(BORDER2)),
                )
                .child(
                    row()
                        .key(format!("memdetail-undobar/{pfid}"))
                        .w_full()
                        .px(12.0)
                        .py(8.0)
                        .gap(8.0)
                        .center_y()
                        .fill(c(SURFACE2))
                        .child(
                            text(format!(
                                "Forgotten #{pfid} \u{2014} {} to undo",
                                mem_countdown_label(secs)
                            ))
                            .key(format!("memdetail-undobar-text/{pfid}"))
                            .font(body(13.0, 400.0))
                            .color(c(TEXT2))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                        )
                        .child(pill_button(
                            format!("memdetail-undobar-undo/{pfid}"),
                            "Undo".into(),
                            false,
                            move |st: &mut State| mem_do_undo(st, pfid),
                        )),
                );
        }
        let panes = if wide_panes {
            row()
                .key("memory-panes")
                .w_full()
                .h(400.0)
                .gap(16.0)
                .child(list_pane)
                .child(detail_pane)
        } else {
            col()
                .key("memory-panes")
                .w_full()
                .gap(16.0)
                .child(list_pane)
                .child(detail_pane)
        };
        page = page.child(
            panes.on_layout_tx(|st: &mut State, rect: [f32; 4], tx: &mut Tx| {
                let w = rect[2];
                let old = st.library.memory.panes_w;
                if old > 0.0 && (old - w).abs() <= 0.5 {
                    tx.live_only();
                } else {
                    st.library.memory.panes_w = w;
                }
            }),
        );
    }

    // ---- core notes (below the fact list, B-B3; editors + Save stay
    // wired exactly as before, and Save still re-lists via refresh).
    page = page.child(mem_section_label("memory-notes-head", "Core notes"));
    if m.blocks.is_empty() {
        page = page.child(
            text("No core notes loaded yet.")
                .key("memory-blocks-empty")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    }
    for (idx, block) in m.blocks.iter().enumerate() {
        let title = block_title(block, &s.bot_tag(&bot));
        let file = format!("{}.md", block.name.to_uppercase());
        let draft_len = m
            .block_drafts
            .get(idx)
            .map(|d| d.text.len())
            .unwrap_or(block.text.len());
        let mut head = row()
            .key(format!("block-head/{}", block.name))
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(title)
                    .key(format!("block-title/{}", block.name))
                    .font(body(14.0, 600.0))
                    .color(c(TEXT))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            );
        if block.shared {
            // B-B2: "Shared" is a word in semibold body text, never a
            // green pill — exactly as fact rows render it. No fill, no
            // border, no green.
            head = head.child(
                text("Shared".to_string())
                    .key(format!("block-shared/{}", block.name))
                    .font(body(13.0, 600.0))
                    .color(c(TEXT2))
                    .shrink(),
            );
        }
        if block.cap_bytes > 0 {
            head = head.child(
                text(format!("{draft_len} / {} bytes", block.cap_bytes))
                    .key(format!("block-count/{}", block.name))
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3)),
            );
        }

        let mut card = col()
            .key(format!("block/{}", block.name))
            .w_full()
            .radius(R_CARD)
            .fill(c(SURFACE))
            .border(1.0, c(BORDER2))
            .px(16.0)
            .py(14.0)
            .gap(10.0)
            .motion(motion::SNAP)
            .transition(enter_snap())
            .enter_in_instant()
            .enter_delay(idx as f32 * 0.03)
            .child(head);

        if idx < m.block_drafts.len() {
            let field = text_input(&m.block_drafts[idx], body(13.0, 400.0))
                .key(format!("block-input/{}", block.name))
                .label(format!("Core note {}", block.name))
                .placeholder("Core note…", c(TEXT3))
                .color(c(TEXT))
                .w_full()
                .h(120.0)
                .px(12.0)
                .py(10.0)
                .radius(R_CONTROL)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .motion(motion::SNAP)
                .on_edit(move |st: &mut State| &mut st.library.memory.block_drafts[idx]);
            card = card.child(field);
        } else {
            card = card.child(
                text(block.text.clone())
                    .key(format!("block-text/{}", block.name))
                    .font(body(13.0, 400.0))
                    .color(c(TEXT2))
                    .w_full(),
            );
        }

        let name_save = block.name.clone();
        let file_save = file;
        card = card.child(
            row()
                .key(format!("block-actions/{}", block.name))
                .gap(8.0)
                .center_y()
                .child(pill_button(
                    format!("block-save/{}", block.name),
                    "Save".into(),
                    false,
                    move |st: &mut State| {
                        let b = st.library.memory.loaded_bot.clone();
                        if b.is_empty() {
                            return;
                        }
                        let draft = st
                            .library
                            .memory
                            .block_drafts
                            .get(idx)
                            .map(|d| d.text.clone())
                            .unwrap_or_default();
                        if st.connected {
                            let _ = send_op(
                                st,
                                serde_json::json!({
                                    "type": "set_memory_block",
                                    "bot": b,
                                    "block": name_save.clone(),
                                    "text": draft,
                                }),
                            );
                        } else if let Some(bl) = st
                            .library
                            .memory
                            .blocks
                            .iter_mut()
                            .find(|x| x.name == name_save)
                        {
                            bl.text = draft;
                        }
                        st.library.memory.status =
                            format!("{file_save} saved. New sessions will use it.");
                        refresh_memory(st);
                    },
                )),
        );
        page = page.child(card);
    }

    // ---- history hits (only returned by the daemon for a query)
    if !m.history.is_empty() {
        page = page.child(mem_section_label("memory-past-head", "From past chats"));
        for (idx, h) in m.history.iter().enumerate() {
            page = page.child(
                col()
                    .key(format!("history/{}/{idx}", h.session))
                    .w_full()
                    .radius(R_CARD)
                    .fill(c(SURFACE))
                    .border(1.0, c(BORDER2))
                    .px(12.0)
                    .py(8.0)
                    .gap(6.0)
                    .motion(motion::SNAP)
                    .transition(enter_snap())
                    .enter_in_instant()
                    .enter_delay(idx as f32 * 0.03)
                    .child(
                        row()
                            .key(format!("history-head/{}/{idx}", h.session))
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(
                                // Role as a word at the 13px floor (B-B4),
                                // not the shared sub-13 tag helper.
                                text(h.role.clone())
                                    .key(format!("history-role/{idx}"))
                                    .font(body(13.0, 600.0))
                                    .color(c(TEXT2))
                                    .shrink(),
                            )
                            .child(
                                text(h.session.clone())
                                    .key(format!("history-session/{idx}"))
                                    .font(body(13.0, 400.0))
                                    .color(c(MUTED))
                                    .grow(1.0)
                                    .shrink()
                                    .min_w(0.0)
                                    .truncate(),
                            ),
                    )
                    .child(
                        text(h.text.clone())
                            .key(format!("history-text/{idx}"))
                            .font(body(13.0, 400.0))
                            .color(c(TEXT2))
                            .w_full()
                            .truncate(),
                    ),
            );
        }
    }

    page
}

// ----------------------------------------------------------------- skills view

/// Visible skill indices for the search pill: name-prefix hits first
/// (the `@`-popup ranking), then the rest in list order — name
/// substrings plus description substrings, all case-insensitive.
/// An empty query shows all.
fn skill_visible_indices(skills: &[SkillInfo], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..skills.len()).collect();
    }
    let qk = mention_key(query);
    let mut prefix: Vec<usize> = Vec::new();
    let mut rest: Vec<usize> = Vec::new();
    for (i, sk) in skills.iter().enumerate() {
        let name_key = mention_key(&sk.name);
        let pretty_key = mention_key(&prettify(&sk.name));
        if name_key.starts_with(&qk) || pretty_key.starts_with(&qk) {
            prefix.push(i);
            continue;
        }
        if name_key.contains(&qk)
            || pretty_key.contains(&qk)
            || sk.description.to_lowercase().contains(&q)
        {
            rest.push(i);
        }
    }
    prefix.extend(rest);
    prefix
}

/// Apply search query plus optional scope, pinned, and stale filters.
fn skill_filtered_indices(
    skills: &[SkillInfo],
    query: &str,
    scope: Option<&str>,
    pinned_only: bool,
    stale_only: bool,
) -> Vec<usize> {
    skill_visible_indices(skills, query)
        .into_iter()
        .filter(|&i| {
            let sk = &skills[i];
            let scope_ok = scope.is_none_or(|s| {
                if s == "shared" {
                    sk.scope == "shared"
                } else {
                    sk.scope != "shared"
                }
            });
            let pinned_ok = !pinned_only || sk.pinned;
            let stale_ok = !stale_only || sk.stale;
            scope_ok && pinned_ok && stale_ok
        })
        .collect()
}

// Fixed column bases are sized so the four-column row fits inside the
// 1280px Settings-modal pane (~722 px table width) with a real Name
// column; narrower tables switch to the stacked compact row below.
const SKILL_COL_SCOPE_W: f32 = 84.0;
const SKILL_COL_STATS_W: f32 = 152.0;
const SKILL_COL_ACTIONS_W: f32 = 300.0;
/// Table width at/above which the four-column row layout is used.
/// Below this (e.g. 342 px at a 900x600 window) rows stack.
const SKILLS_WIDE_MIN_W: f32 = 700.0;

fn skills_table_wide(s: &State) -> bool {
    s.library.skills.table_w >= SKILLS_WIDE_MIN_W
}

fn skill_th_label(key: &str, label: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .font(body(12.5, 500.0))
        .color(c(TEXT3))
        .shrink()
}

fn skills_table_header(narrow: bool) -> El {
    let mut head = row()
        .key("skills-table-head")
        .w_full()
        .h(38.0)
        .px(14.0)
        .gap(10.0)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .center_y()
                .child(skill_th_label("skills-th-name", "Name").truncate()),
        );
    if narrow {
        return head;
    }
    head = head
        .child(
            row()
                .w(SKILL_COL_SCOPE_W)
                .shrink()
                .center_y()
                .child(skill_th_label("skills-th-scope", "Scope")),
        )
        .child(
            row()
                .w(SKILL_COL_STATS_W)
                .shrink()
                .center_y()
                .child(skill_th_label("skills-th-stats", "Stats")),
        )
        .child(
            row()
                .w(SKILL_COL_ACTIONS_W)
                .shrink()
                .justify_end()
                .center_y()
                .child(skill_th_label("skills-th-actions", "Actions")),
        );
    head
}

fn skill_row(s: &State, sk: &SkillInfo, idx: usize) -> El {
    let wide = skills_table_wide(s);
    let is_shared = sk.scope == "shared";
    let expanded = s.expanded.contains(&format!("skill/{}", sk.name));
    let armed = s.expanded.contains(&format!("delskill/{}", sk.name));
    let name = sk.name.clone();

    let mut scope_cell = row().flex_wrap().gap(6.0).center_y();
    if wide {
        scope_cell = scope_cell.w(SKILL_COL_SCOPE_W).shrink();
    } else {
        scope_cell = scope_cell.w_full();
    }
    if is_shared {
        // Design lock: "Shared" is a neutral state word/chip, never green.
        scope_cell = scope_cell.child(static_tag(
            &format!("skill-shared/{}", sk.name),
            "Shared",
            TEXT2,
            SURFACE2,
        ));
    } else {
        scope_cell = scope_cell.child(static_tag(
            &format!("skill-scope/{}", sk.name),
            "Private",
            TEXT2,
            SURFACE2,
        ));
    }
    if sk.pinned {
        scope_cell = scope_cell.child(static_tag(
            &format!("skill-pinned/{}", sk.name),
            "Pinned",
            AMBER,
            "#2a1f08",
        ));
    }
    if sk.stale {
        scope_cell = scope_cell.child(static_tag(
            &format!("skill-stale/{}", sk.name),
            "Stale",
            TEXT3,
            SURFACE2,
        ));
    }
    let stats_text = text(format!(
        "loads {} \u{b7} wins {} \u{b7} fails {}",
        sk.loads, sk.wins, sk.fails
    ))
    .key(format!("skill-stats/{}", sk.name))
    .font(body(13.0, 400.0))
    .color(c(TEXT3))
    .grow(1.0)
    .shrink()
    .min_w(0.0)
    .truncate();
    let stats_cell = if wide {
        row()
            .w(SKILL_COL_STATS_W)
            .shrink()
            .center_y()
            .child(stats_text)
    } else {
        row().w_full().center_y().child(stats_text)
    };

    let mut head = if wide {
        row()
            .key(format!("skill-head/{}", sk.name))
            .w_full()
            .min_h(48.0)
            .px(14.0)
            .py(6.0)
            .gap(10.0)
            .center_y()
            .child(
                row().grow(1.0).shrink().min_w(0.0).center_y().child(
                    text(sk.name.clone())
                        .key(format!("skill-name/{}", sk.name))
                        .font(body(14.0, 600.0))
                        .color(c(TEXT))
                        .min_w(0.0)
                        .truncate(),
                ),
            )
            .child(scope_cell)
            .child(stats_cell)
    } else {
        col()
            .key(format!("skill-head/{}", sk.name))
            .w_full()
            .min_h(48.0)
            .px(14.0)
            .py(10.0)
            .gap(8.0)
            .child(
                row().w_full().gap(8.0).center_y().child(
                    text(sk.name.clone())
                        .key(format!("skill-name/{}", sk.name))
                        .font(body(14.0, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
            )
            .child(scope_cell)
            .child(stats_cell)
    };

    // actions
    let pinned = sk.pinned;
    let nm_pin = name.clone();
    let nm_share = name.clone();
    let nm_del = name.clone();
    let mut actions = row()
        .key(format!("skill-actions/{}", sk.name))
        .flex_wrap()
        .gap(6.0)
        .center_y()
        .justify_end();
    if wide {
        actions = actions.w(SKILL_COL_ACTIONS_W).shrink();
    } else {
        actions = actions.w_full();
    }
    {
        let view_key = format!("skill/{name}");
        let chevron_key = format!("skill-chevron/{}", sk.name);
        actions = actions.child(
            row()
                .key(format!("skill-view/{}", sk.name))
                .role("button")
                .label(if expanded { "Hide skill" } else { "View skill" })
                .h(30.0)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .radius(R_CONTROL)
                .fill(c("#1a1a1a"))
                .border(1.0, c(BORDER3))
                .hover_fill(c("#2a2a2a"))
                .press_scale(0.96)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    toggle_key(st, &view_key);
                })
                .child(
                    text(if expanded { "Hide" } else { "View" }.to_string())
                        .font(body(13.0, 600.0))
                        .color(c(TEXT)),
                )
                .child(centre_chevron(&chevron_key, expanded)),
        );
    }
    actions = actions
        .child(mini_pill(
            &format!("skill-pin/{}", sk.name),
            if pinned { "Unpin" } else { "Pin" },
            false,
            move |st: &mut State| {
                let bot = st.library.skills.loaded_bot.clone();
                if bot.is_empty() {
                    return;
                }
                if st.connected {
                    let _ = send_op(
                        st,
                        serde_json::json!({
                            "type": "pin_skill",
                            "bot": bot,
                            "name": nm_pin.clone(),
                            "pinned": !pinned,
                        }),
                    );
                } else {
                    let flipped = st
                        .library
                        .skills
                        .skills
                        .iter_mut()
                        .find(|x| x.name == nm_pin)
                        .map(|x| {
                            x.pinned = !pinned;
                            true
                        })
                        .unwrap_or(false);
                    if flipped {
                        st.library.skills.skills_gen = st.library.skills.skills_gen.wrapping_add(1);
                    }
                }
                st.library.skills.status = if pinned {
                    format!("{} is unpinned.", nm_pin)
                } else {
                    format!("{} is pinned.", nm_pin)
                };
                refresh_skills(st);
            },
        ))
        .child(mini_pill(
            &format!("skill-share/{}", sk.name),
            if is_shared { "Make private" } else { "Share" },
            false,
            move |st: &mut State| {
                let bot = st.library.skills.loaded_bot.clone();
                if bot.is_empty() {
                    return;
                }
                if st.connected {
                    let _ = send_op(
                        st,
                        serde_json::json!({
                            "type": "move_skill",
                            "bot": bot,
                            "name": nm_share.clone(),
                            "shared": !is_shared,
                        }),
                    );
                } else {
                    let flipped = st
                        .library
                        .skills
                        .skills
                        .iter_mut()
                        .find(|x| x.name == nm_share)
                        .map(|x| {
                            x.scope = if is_shared { "wot" } else { "shared" }.into();
                            true
                        })
                        .unwrap_or(false);
                    if flipped {
                        st.library.skills.skills_gen = st.library.skills.skills_gen.wrapping_add(1);
                    }
                }
                st.library.skills.status = if is_shared {
                    format!("{nm_share} is now private.")
                } else {
                    format!("{nm_share} is now shared with every wot.")
                };
                refresh_skills(st);
            },
        ));

    let del_row_name = nm_del.clone();
    if armed {
        let del_key = format!("delskill/{nm_del}");
        let del_key2 = del_key.clone();
        let del_name_key = format!("skill-del-cancel/{nm_del}");
        // The arm explanation sits on its own under-row (below),
        // not squeezed into the actions cell.
        actions = actions
            .child(mini_pill(
                &format!("skill-del-confirm/{nm_del}"),
                "Confirm delete",
                false,
                move |st: &mut State| {
                    st.expanded.remove(&del_key);
                    let bot = st.library.skills.loaded_bot.clone();
                    if bot.is_empty() {
                        return;
                    }
                    if st.connected {
                        let _ = send_op(
                            st,
                            serde_json::json!({
                                "type": "delete_skill",
                                "bot": bot,
                                "name": nm_del.clone(),
                            }),
                        );
                    } else {
                        st.library
                            .skills
                            .skills
                            .retain(|x| x.name != nm_del.as_str());
                        st.library.skills.skills_gen = st.library.skills.skills_gen.wrapping_add(1);
                    }
                    st.library.skills.status = format!("Deleted {nm_del}.");
                    refresh_skills(st);
                },
            ))
            .child(mini_pill(
                &del_name_key,
                "Cancel",
                false,
                move |st: &mut State| {
                    st.expanded.remove(&del_key2);
                },
            ));
    } else {
        let arm_key = format!("delskill/{nm_del}");
        actions = actions.child(mini_pill(
            &format!("skill-delete/{nm_del}"),
            "Delete",
            false,
            move |st: &mut State| {
                toggle_key(st, &arm_key);
            },
        ));
    }
    head = head.child(actions);

    let mut row_col = col()
        .key(format!("skill/{}", sk.name))
        .w_full()
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(idx.min(12) as f32 * 0.03)
        // Separator hairline rides inside the row so the virtual table
        // (which mounts rows alone) keeps the same ruled look.
        .child(hairline_el(&format!("skills-table-div-{idx}"), BORDER))
        .child(head);

    if armed {
        row_col = row_col.child(
            row()
                .key(format!("skill-del-row/{del_row_name}"))
                .w_full()
                .px(12.0)
                .pb(10.0)
                .child(
                    text(format!(
                        "Delete {del_row_name}? Kept under skills/.removed/."
                    ))
                    .key(format!("skill-del-text/{del_row_name}"))
                    .font(body(12.0, 400.0))
                    .color(c(RED))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
                ),
        );
    }

    // Expanded detail: description, last note, then body — each only
    // when present, all through `wrap_text` so long text wraps inside
    // the table instead of crossing its right edge.
    let has_detail = !sk.description.is_empty() || sk.last_note.is_some() || !sk.body.is_empty();
    if expanded && has_detail {
        let mut detail = col()
            .key(format!("skill-detail/{}", sk.name))
            .w_full()
            .px(12.0)
            .pb(12.0)
            .gap(8.0)
            .transition(enter_snap())
            .enter_in_instant()
            .child(hairline_el(
                &format!("skill-detail-hairline/{}", sk.name),
                BORDER,
            ));
        if !sk.description.is_empty() {
            detail = detail.child(wrap_text(
                &format!("skill-desc/{}", sk.name),
                &sk.description,
                c(TEXT2),
                body(13.0, 400.0),
                None,
            ));
        }
        if let Some(note) = &sk.last_note {
            detail = detail.child(wrap_text(
                &format!("skill-note/{}", sk.name),
                &format!("Last note: {note}"),
                c(MUTED),
                body(12.0, 400.0),
                None,
            ));
        }
        if !sk.body.is_empty() {
            detail = detail.child(
                wrap_text(
                    &format!("skill-body/{}", sk.name),
                    &sk.body,
                    c(TEXT2),
                    body(12.5, 400.0),
                    None,
                )
                .transition(enter_snap())
                .enter_in_instant(),
            );
        }
        row_col = row_col.child(detail);
    }

    row_col
}

fn change_card(s: &State, ch: &SkillChange, idx: usize) -> El {
    let expanded = s.expanded.contains(&format!("change/{}", ch.id));
    let fg = if ch.reverted { MUTED } else { TEXT };
    let sub_fg = if ch.reverted { MUTED } else { TEXT3 };

    let wide = skills_table_wide(s);
    let kind_tag = static_tag(&format!("change-kind/{}", ch.id), &ch.kind, TEXT2, SURFACE2);
    let name_text = || {
        text(ch.name.clone())
            .key(format!("change-name/{}", ch.id))
            .font(body(13.5, 600.0))
            .color(c(fg))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate()
    };
    let reverted_tag = if ch.reverted {
        Some(static_tag(
            &format!("change-reverted/{}", ch.id),
            "Reverted",
            MUTED,
            SURFACE2,
        ))
    } else {
        None
    };
    let shared_tag = if ch.scope == "shared" {
        // Neutral state chip (design lock: "Shared" is never green).
        Some(static_tag(
            &format!("change-shared/{}", ch.id),
            "Shared",
            TEXT2,
            SURFACE2,
        ))
    } else {
        None
    };
    let source_text = || {
        text(change_source_label(s, ch))
            .key(format!("change-source/{}", ch.id))
            .font(body(11.5, 400.0))
            .color(c(sub_fg))
            .shrink()
    };
    let revert_pill = if !ch.reverted {
        let cid = ch.id;
        let cname = ch.name.clone();
        Some(mini_pill(
            &format!("change-revert/{cid}"),
            "Revert",
            false,
            move |st: &mut State| {
                let bot = st.library.skills.loaded_bot.clone();
                if bot.is_empty() {
                    return;
                }
                if st.connected {
                    let _ = send_op(
                        st,
                        serde_json::json!({
                            "type": "revert_skill_change",
                            "bot": bot,
                            "id": cid,
                        }),
                    );
                } else if let Some(x) = st.library.skills.changes.iter_mut().find(|x| x.id == cid) {
                    x.reverted = true;
                }
                if !st.connected {
                    st.library.skills.changes_gen = st.library.skills.changes_gen.wrapping_add(1);
                }
                st.library.skills.status = format!("Reverted #{cid} ({cname}).");
                refresh_skills(st);
            },
        ))
    } else {
        None
    };
    let head = if wide {
        let mut h = row()
            .key(format!("change-head/{}", ch.id))
            .w_full()
            .gap(8.0)
            .center_y()
            .child(kind_tag)
            .child(name_text());
        if let Some(t) = reverted_tag {
            h = h.child(t);
        }
        if let Some(t) = shared_tag {
            h = h.child(t);
        }
        h = h.child(source_text());
        if let Some(p) = revert_pill {
            h = h.child(p);
        }
        h
    } else {
        let mut meta = row().w_full().flex_wrap().gap(6.0).center_y();
        if let Some(t) = reverted_tag {
            meta = meta.child(t);
        }
        if let Some(t) = shared_tag {
            meta = meta.child(t);
        }
        meta = meta.child(source_text());
        if let Some(p) = revert_pill {
            meta = meta.child(p);
        }
        col()
            .key(format!("change-head/{}", ch.id))
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(kind_tag)
                    .child(name_text()),
            )
            .child(meta)
    };

    let mut card = col()
        .key(format!("change/{}", ch.id))
        .w_full()
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        // Stagger only the first screenful (skill_row pattern): deep
        // virtual rows mount on scroll, when a long delay would land
        // long after the row is already on screen.
        .enter_delay(idx.min(12) as f32 * 0.03)
        .child(head);

    if !ch.reason.is_empty() {
        card = card.child(
            text(ch.reason.clone())
                .key(format!("change-reason/{}", ch.id))
                .font(body(12.5, 400.0))
                .color(c(sub_fg))
                .w_full()
                .truncate(),
        );
    }

    if expanded {
        if !ch.description.is_empty() {
            card = card.child(
                text(ch.description.clone())
                    .key(format!("change-desc/{}", ch.id))
                    .font(body(12.5, 400.0))
                    .color(c(TEXT2))
                    .w_full()
                    .transition(enter_snap())
                    .enter_in_instant(),
            );
        }
        let body_txt = if !ch.diff.is_empty() {
            ch.diff.clone()
        } else {
            ch.body.clone()
        };
        if !body_txt.is_empty() {
            card = card.child(
                text(body_txt)
                    .key(format!("change-body/{}", ch.id))
                    .font(body(11.5, 400.0).mono())
                    .color(c(TEXT3))
                    .w_full()
                    .transition(enter_snap())
                    .enter_in_instant(),
            );
        }
    }

    let toggle = format!("change/{}", ch.id);
    card.on_press(move |st: &mut State| {
        toggle_key(st, &toggle);
    })
}

pub fn skills_view(s: &State) -> El {
    let k = &s.library.skills;
    let bot = effective_bot(&k.loaded_bot, s);

    let mut page = col()
        .key("skills-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(14.0);

    page = page.child(bot_chips(s, "skills", &bot, false));

    if !k.status.is_empty() {
        page = page.child(
            text(k.status.clone())
                .key("skills-status")
                .font(body(12.5, 400.0))
                .color(c(TEXT2))
                .w_full(),
        );
    }

    // Search pill + Tidy button on top right of the table.
    let (search_bw, search_bc) = if k.query.focused {
        (1.5, TEXT)
    } else {
        (1.0, BORDER2)
    };
    let search_field = text_input(&k.query, body(13.0, 400.0))
        .key("skills-search")
        .label("Search skills")
        .placeholder("Search skills\u{2026}", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(36.0)
        .px(14.0)
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(search_bw, c(search_bc))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.library.skills.query);
    page = page.child(
        row()
            .key("skills-toolbar")
            .w_full()
            .gap(8.0)
            .center_y()
            .child(search_field)
            .child(pill_button(
                "skills-tidy".into(),
                "Tidy now".into(),
                false,
                move |st: &mut State| {
                    let b = st.library.skills.loaded_bot.clone();
                    if b.is_empty() {
                        return;
                    }
                    if st.connected {
                        let _ = send_op(st, serde_json::json!({ "type": "tidy_skills", "bot": b }));
                        st.library.skills.status = "Tidying skills…".into();
                    } else {
                        st.library.skills.status = "Demo — connect wotd to tidy.".into();
                    }
                },
            )),
    );

    // Filter chips above the table.
    page = page.child(
        row()
            .key("skills-filters")
            .w_full()
            .flex_wrap()
            .gap(6.0)
            .center_y()
            .child(mini_pill(
                "skills-filter-all",
                "All",
                k.filter_scope.is_none() && !k.filter_pinned && !k.filter_stale,
                |st: &mut State| {
                    st.library.skills.filter_scope = None;
                    st.library.skills.filter_pinned = false;
                    st.library.skills.filter_stale = false;
                },
            ))
            .child(mini_pill(
                "skills-filter-private",
                "Private",
                k.filter_scope.as_deref() == Some("private"),
                |st: &mut State| {
                    st.library.skills.filter_scope =
                        if st.library.skills.filter_scope.as_deref() == Some("private") {
                            None
                        } else {
                            Some("private".to_string())
                        };
                },
            ))
            .child(mini_pill(
                "skills-filter-shared",
                "Shared",
                k.filter_scope.as_deref() == Some("shared"),
                |st: &mut State| {
                    st.library.skills.filter_scope =
                        if st.library.skills.filter_scope.as_deref() == Some("shared") {
                            None
                        } else {
                            Some("shared".to_string())
                        };
                },
            ))
            .child(
                el().key("skills-filter-sep")
                    .w(1.0)
                    .h(16.0)
                    .mx(4.0)
                    .fill(c(BORDER2)),
            )
            .child(mini_pill(
                "skills-filter-pinned",
                "Pinned",
                k.filter_pinned,
                |st: &mut State| {
                    st.library.skills.filter_pinned = !st.library.skills.filter_pinned;
                },
            ))
            .child(mini_pill(
                "skills-filter-stale",
                "Stale",
                k.filter_stale,
                |st: &mut State| {
                    st.library.skills.filter_stale = !st.library.skills.filter_stale;
                },
            )),
    );

    // One grouped table: header, hairline-separated rows, and the
    // empty / no-match states as rows inside the same card. The cached
    // filter (poll-maintained, F2) drives virtual rows when fresh —
    // `visible_fresh` is trusted, never a per-view re-hash — and a
    // view without a preceding poll falls back to materialized rows.
    let skills_fresh = k.visible_fresh;
    let visible_fallback: Vec<usize> = if skills_fresh {
        Vec::new()
    } else {
        skill_filtered_indices(
            &k.skills,
            &k.query.text,
            k.filter_scope.as_deref(),
            k.filter_pinned,
            k.filter_stale,
        )
    };
    let visible_len = if skills_fresh {
        k.visible_idx.len()
    } else {
        visible_fallback.len()
    };
    let narrow_table = !skills_table_wide(s);
    let mut table = col()
        .key("skills-table")
        .w_full()
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .enter_in_instant()
        .on_layout_tx(|st: &mut State, rect: [f32; 4], tx: &mut Tx| {
            let w = rect[2];
            let old = st.library.skills.table_w;
            if old > 0.0 && (old - w).abs() <= 0.5 {
                tx.live_only();
            } else {
                st.library.skills.table_w = w;
            }
        })
        .child(skills_table_header(narrow_table));
    if k.skills.is_empty() {
        table = table
            .child(hairline_el("skills-table-div-empty", BORDER))
            .child(
                text("No skills yet. A wot writes one after working out a reusable procedure.")
                    .key("skills-empty")
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3))
                    .w_full()
                    .px(14.0)
                    .py(14.0),
            );
    } else if visible_len == 0 {
        let msg = if k.query.text.trim().is_empty() {
            "No skills match the active filters.".to_string()
        } else {
            format!("No skills match \"{}\".", k.query.text)
        };
        table = table
            .child(hairline_el("skills-table-div-nomatch", BORDER))
            .child(
                row()
                    .key("skills-no-match-row")
                    .w_full()
                    .px(14.0)
                    .py(12.0)
                    .gap(10.0)
                    .center_y()
                    .child(
                        text(msg)
                            .key("skills-no-match")
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(mini_pill(
                        "skills-clear-filters",
                        "Clear filters",
                        false,
                        |st: &mut State| {
                            st.library.skills.query.clear();
                            st.library.skills.filter_scope = None;
                            st.library.skills.filter_pinned = false;
                            st.library.skills.filter_stale = false;
                        },
                    )),
            );
    } else if skills_fresh {
        // Virtualized skills rows (MED 9): mounted window only, keyed
        // by skill name, built from the cached visible indices. The
        // header stays a sibling above the virtual list; expanded
        // detail height is measured per key by Rune.
        let version = (k.visible_gen, k.expanded_fp, s.appearance_gen);
        let row_h = 53.0 * theme::text_scale();
        let rows = col()
            .key("skills-table-rows")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                visible_len,
                row_h,
                |s: &State, i| {
                    s.library
                        .skills
                        .visible_idx
                        .get(i)
                        .and_then(|&si| s.library.skills.skills.get(si))
                        .map(|sk| std::borrow::Cow::Owned(format!("skill/{}", sk.name)))
                        .unwrap_or_else(|| std::borrow::Cow::Borrowed("skill-missing"))
                },
                move |s: &State, i| match s
                    .library
                    .skills
                    .visible_idx
                    .get(i)
                    .and_then(|&si| s.library.skills.skills.get(si))
                {
                    Some(sk) => skill_row(s, sk, i),
                    None => el().key(format!("skill-missing/{i}")).h(row_h),
                },
            )
            .virtual_rows_version(version);
        table = table.child(rows);
    } else {
        for (pos, &si) in visible_fallback.iter().enumerate() {
            table = table.child(skill_row(s, &k.skills[si], pos));
        }
    }
    page = page.child(table);

    page = page.child(section_label("skills-changes-head", "Background learning"));
    page = page.child(
        text(
            "Changes background passes made to skills. Revert one to restore the previous version.",
        )
        .key("skills-changes-explainer")
        .font(body(12.5, 400.0))
        .color(c(TEXT3))
        .w_full(),
    );
    if k.changes.is_empty() {
        page = page.child(
            text("No changes yet.")
                .key("skills-changes-empty")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    } else {
        // F8: virtualized change cards — only the mounted window is
        // built (a long-lived wot accumulates hundreds of changes;
        // the old all-materialized list built a card per change per
        // view). Revert actions stay per-row inside `change_card`;
        // expanded height is measured per key by Rune. The version
        // carries the fold generation, the expanded-keys sum, and
        // the length (direct assignments in tests/demo fixtures).
        let version = (
            k.changes_gen,
            k.changes_expanded_fp,
            k.changes.len() as u64,
            s.appearance_gen,
        );
        let row_h = 68.0 * theme::text_scale();
        let cards = col()
            .key("skills-changes")
            .w_full()
            .gap(8.0)
            .growth(GrowthSpec::default())
            .virtual_rows(
                k.changes.len(),
                row_h,
                |s: &State, i| {
                    s.library
                        .skills
                        .changes
                        .get(i)
                        .map(|ch| std::borrow::Cow::Owned(format!("change/{}", ch.id)))
                        .unwrap_or_else(|| std::borrow::Cow::Borrowed("change-missing"))
                },
                move |s: &State, i| match s.library.skills.changes.get(i) {
                    Some(ch) => change_card(s, ch, i),
                    None => el().key(format!("change-missing/{i}")).h(row_h),
                },
            )
            .virtual_rows_version(version);
        page = page.child(cards);
    }

    page
}

// ---------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Put the runtime in the Settings > Page destination fixture state
    /// without letting poll rerun the page's on_open over manual seeds.
    fn open_test_dest(s: &mut State, dest: crate::settings_page::RailDest) {
        s.settings_open = true;
        s.last_settings_open = true;
        crate::settings_page::open_at(s, dest);
        let bot = s.display_bot();
        s.last_display_bot = bot;
        s.last_settings_rail = Some(dest);
    }

    #[test]
    fn handle_memory_parses_reply() {
        let mut s = crate::demo_state();
        let msg = json!({
            "type": "memory",
            "req_id": "r1",
            "blocks": [
                { "name": "user", "text": "Armand, Europe/Paris.", "cap_bytes": 8192, "shared": true },
                { "name": "memory", "text": "Working on Pendel Arc.", "cap_bytes": 8192, "shared": false }
            ],
            "facts": [
                {
                    "id": 7, "kind": "preference", "text": "Prefers short updates.",
                    "tags": ["style"], "importance": 4, "updated_at_ms": 1,
                    "use_count": 3, "shared": false, "superseded_by": null,
                    "source": "dream", "score": null
                }
            ],
            "history": [],
            "stats": { "active": 12, "superseded": 3, "messages": 480, "undigested": 6 }
        });
        assert!(handle_memory(&mut s, &msg));
        let m = &s.library.memory;
        assert_eq!(m.blocks.len(), 2);
        assert_eq!(m.blocks[0].name, "user");
        assert!(m.blocks[0].shared);
        assert_eq!(m.block_drafts.len(), 2);
        assert_eq!(m.block_drafts[0].text, "Armand, Europe/Paris.");
        assert_eq!(m.facts.len(), 1);
        assert_eq!(m.facts[0].id, 7);
        assert_eq!(m.facts[0].kind, "preference");
        assert_eq!(m.stats_active, 12);
        assert_eq!(m.stats_undigested, 6);
    }

    #[test]
    fn handle_memory_dreamed_sets_status() {
        let mut s = crate::demo_state();
        let msg = json!({
            "type": "dreamed",
            "req_id": "r2",
            "report": {
                "added": 2, "superseded": 1, "forgotten": 0,
                "skills_changed": 1, "digested": 40, "rejected": 3
            }
        });
        assert!(handle_memory(&mut s, &msg));
        assert_eq!(
            s.library.memory.status,
            "Dreamed: +2 added, 1 superseded, 0 forgotten, 1 skills changed, 40 digested, 3 rejected"
        );
    }

    #[test]
    fn handle_skills_parses_reply() {
        let mut s = crate::demo_state();
        let msg = json!({
            "type": "skills",
            "req_id": "r3",
            "skills": [
                {
                    "name": "launch-email", "description": "Schedule launch emails.",
                    "body": "Pick the best hour.", "scope": "shared",
                    "updated_at_ms": 1, "loads": 14, "wins": 9, "fails": 1,
                    "last_note": null, "pinned": true, "stale": false
                }
            ],
            "changes": [
                {
                    "id": 41, "bot": "launch-bot", "name": "launch-email",
                    "scope": "shared", "kind": "create", "reverted": false,
                    "description": "New skill.", "body": "Pick the best hour.",
                    "reason": "Reusable procedure.", "diff": "",
                    "created_at_ms": 1, "source": "review"
                }
            ]
        });
        assert!(handle_skills(&mut s, &msg));
        let k = &s.library.skills;
        assert_eq!(k.skills.len(), 1);
        assert_eq!(k.skills[0].name, "launch-email");
        assert!(k.skills[0].pinned);
        assert_eq!(k.changes.len(), 1);
        assert_eq!(k.changes[0].id, 41);
        assert!(!k.changes[0].reverted);
    }

    #[test]
    fn handle_skills_tidied_sets_status() {
        let mut s = crate::demo_state();
        let msg = json!({
            "type": "tidied",
            "req_id": "r4",
            "stale": 2,
            "archived": ["old-skill"],
            "reverted": []
        });
        assert!(handle_skills(&mut s, &msg));
        assert_eq!(s.library.skills.status, "Tidied: archived 1, stale 2.");
    }

    #[test]
    fn memory_segment_predicate() {
        assert!(memory_fact_matches("all", "fact", false));
        assert!(memory_fact_matches("facts", "fact", false));
        // Facts = every non-preference kind (episode included).
        assert!(memory_fact_matches("facts", "episode", false));
        assert!(!memory_fact_matches("facts", "preference", true));
        assert!(memory_fact_matches("preferences", "preference", false));
        assert!(!memory_fact_matches("preferences", "fact", false));
        assert!(memory_fact_matches("shared", "fact", true));
        assert!(!memory_fact_matches("shared", "preference", false));
    }

    #[test]
    fn memory_clamp_budget() {
        // Tier width (800 - 48) / (0.55 * 14) = 97 chars/line, x 3 lines.
        assert_eq!(memory_clamp_budget_chars(752.0, 14.0), 291);
        // A narrower measured row budgets fewer chars per line (B-D2):
        // 400 / 7.7 = 51 chars/line, x 3 lines.
        assert_eq!(memory_clamp_budget_chars(400.0, 14.0), 153);
        assert!(memory_clamp_budget_chars(400.0, 14.0) < 291);
    }

    #[test]
    fn mem_head_tail_preview_keeps_distinguishing_tail() {
        // Short text fits head+ellipsis+tail: unchanged.
        assert_eq!(mem_head_tail_preview("short fact", 90, 40), "short fact");
        // Exact fit boundary: total == head+1+tail fits unchanged.
        let exact = "x".repeat(131);
        assert_eq!(mem_head_tail_preview(&exact, 90, 40), exact);
        // Hard cut with no spaces: head 90 + … + last 40.
        let token = "x".repeat(400);
        let cut = mem_head_tail_preview(&token, 90, 40);
        assert_eq!(cut.chars().count(), 131);
        assert!(cut.starts_with(&"x".repeat(90)));
        assert!(cut.ends_with(&"x".repeat(40)));
        assert!(cut.contains('\u{2026}'));
        // Word boundaries: the head backs off to its last space and
        // the tail still ends with the source's distinguishing ending.
        let long = format!(
            "{} opens at 9 AM in Europe/Paris",
            "word ".repeat(40).trim()
        );
        let cut = mem_head_tail_preview(&long, 90, 40);
        assert!(cut.contains('\u{2026}'));
        assert!(cut.ends_with("9 AM in Europe/Paris"), "tail kept: {cut}");
        assert!(cut.chars().count() <= 131, "budget kept: {cut}");
        assert!(cut.starts_with("word word"), "head kept: {cut}");
        // Small explicit budgets (related-row previews).
        assert_eq!(
            mem_head_tail_preview("0123456789ABCDEFGHIJ", 5, 4),
            "01234\u{2026}GHIJ"
        );
    }

    #[test]
    fn memory_clamp_width_prefers_measured_then_tier() {
        // B-D2: before any layout report the tier formula applies
        // (min(980, 800) - 48 = 752); a reported measured width wins.
        let mut s = crate::demo_state();
        assert_eq!(memory_clamp_width(&s, 42), 752.0);
        s.library.memory.row_widths.insert(42, 400.0);
        assert_eq!(memory_clamp_width(&s, 42), 400.0);
        // A zero report is no report: fall back to the tier.
        s.library.memory.row_widths.insert(42, 0.0);
        assert_eq!(memory_clamp_width(&s, 42), 752.0);
    }

    #[test]
    fn mem_resolved_selection_falls_back_to_first_filtered() {
        // Entries are (id, superseded, forgotten).
        let active = [(12, false, false), (11, false, false), (9, true, false)];
        // No explicit click: first filtered fact.
        assert_eq!(mem_resolved_selection(None, &active), Some(12));
        // Explicit selection still filtered in: it wins.
        assert_eq!(mem_resolved_selection(Some(11), &active), Some(11));
        // Explicit click on a superseded fact still wins (user asked).
        assert_eq!(mem_resolved_selection(Some(9), &active), Some(9));
        // Selection filtered out by segment/search: fall back.
        assert_eq!(
            mem_resolved_selection(Some(11), &[(12, false, false), (9, true, false)]),
            Some(12)
        );
        assert_eq!(
            mem_resolved_selection(Some(99), &[(12, false, false)]),
            Some(12)
        );
        // Empty list: no selection.
        assert_eq!(mem_resolved_selection(Some(11), &[]), None);
        assert_eq!(mem_resolved_selection(None, &[]), None);
    }

    #[test]
    fn mem_resolved_selection_default_prefers_first_active() {
        // First fact superseded, second forgotten: default lands on the
        // first ACTIVE fact, never a dead one.
        let mixed = [
            (9, true, false),
            (14, false, true),
            (11, false, false),
            (12, false, false),
        ];
        assert_eq!(mem_resolved_selection(None, &mixed), Some(11));
        // Selection filtered out also falls back to first active.
        assert_eq!(mem_resolved_selection(Some(99), &mixed), Some(11));
        // All dead: fall back to the first filtered fact anyway.
        let dead = [(9, true, false), (14, false, true)];
        assert_eq!(mem_resolved_selection(None, &dead), Some(9));
    }

    #[test]
    fn mem_selection_cleared_on_bot_change() {
        assert_eq!(
            mem_selection_for_bot_change(Some(11), "launch-bot", "launch-bot"),
            Some(11)
        );
        assert_eq!(
            mem_selection_for_bot_change(Some(11), "launch-bot", "data-bot"),
            None
        );
        assert_eq!(mem_selection_for_bot_change(None, "a", "b"), None);
        // Integration: memory_on_open onto a different display bot
        // clears the previous wot's selection + armed share confirms.
        let mut s = crate::demo_state();
        s.library.memory.loaded_bot = "data-bot".to_string();
        s.library.memory.selected_fact = Some(11);
        s.expanded.insert("memsharearm:11".to_string());
        s.expanded.insert("memseg:all".to_string());
        memory_on_open(&mut s);
        assert_eq!(s.library.memory.loaded_bot, s.display_bot());
        assert_eq!(s.library.memory.selected_fact, None);
        assert!(!s.expanded.contains("memsharearm:11"));
    }

    #[test]
    fn mem_segment_counts_ignore_search() {
        // Unfiltered reply snapshots the counts; a later search reply
        // (daemon-filtered facts) must not shrink them.
        let mut s = crate::demo_state();
        s.library.memory.loaded_bot = "launch-bot".to_string();
        let fact = |id: i64, kind: &str, shared: bool| {
            json!({
                "id": id, "kind": kind, "text": "A fact.", "tags": [],
                "importance": 1, "updated_at_ms": 1, "use_count": 0,
                "shared": shared, "superseded_by": null, "source": null, "score": null
            })
        };
        let all = json!({
            "type": "memory", "blocks": [],
            "facts": [fact(12, "fact", true), fact(11, "preference", false), fact(9, "episode", false)],
            "history": [], "stats": { "active": 3, "superseded": 0, "messages": 0, "undigested": 0 }
        });
        assert!(handle_memory(&mut s, &all));
        assert_eq!(s.library.memory.counts_all, [3, 2, 1, 1]);
        s.library.memory.query = TextEdit::new("launch");
        let filtered_reply = json!({
            "type": "memory", "blocks": [],
            "facts": [fact(12, "fact", true)],
            "history": [], "stats": { "active": 3, "superseded": 0, "messages": 0, "undigested": 0 }
        });
        assert!(handle_memory(&mut s, &filtered_reply));
        assert_eq!(s.library.memory.facts.len(), 1);
        assert_eq!(
            s.library.memory.counts_all,
            [3, 2, 1, 1],
            "counts stay unfiltered under search"
        );
    }

    #[test]
    fn mem_countdown_and_soonest_pending() {
        let now = Instant::now();
        assert_eq!(mem_countdown_secs(now + Duration::from_secs(5), now), 5);
        assert_eq!(
            mem_countdown_secs(now + Duration::from_millis(1500), now),
            2
        );
        assert_eq!(mem_countdown_secs(now, now), 0);
        assert_eq!(mem_countdown_label(5), "5s");
        assert_eq!(mem_countdown_label(125), "2m");
        assert_eq!(mem_countdown_label(3600), "1h");
        let mut pending = Vec::new();
        let mk = |id: i64, bot: &str, secs: u64| PendingForget {
            fact: MemoryFact {
                id,
                ..Default::default()
            },
            bot: bot.to_string(),
            deadline: now + Duration::from_secs(secs),
        };
        pending.push(mk(12, "launch-bot", 30));
        pending.push(mk(11, "launch-bot", 5));
        pending.push(mk(9, "other-bot", 1));
        assert_eq!(
            mem_soonest_pending(&pending, "launch-bot").map(|p| p.fact.id),
            Some(11)
        );
        assert!(mem_soonest_pending(&pending, "nobody").is_none());
    }

    #[test]
    fn memory_segment_counts_by_kind_and_shared() {
        let facts = vec![
            MemoryFact {
                kind: "fact".into(),
                shared: true,
                ..Default::default()
            },
            MemoryFact {
                kind: "preference".into(),
                shared: true,
                ..Default::default()
            },
            MemoryFact {
                kind: "episode".into(),
                shared: false,
                ..Default::default()
            },
            MemoryFact {
                kind: "preference".into(),
                shared: false,
                ..Default::default()
            },
        ];
        assert_eq!(memory_segment_counts(&facts), [4, 2, 2, 2]);
        assert_eq!(memory_segment_counts(&[]), [0, 0, 0, 0]);
    }

    /// Render only the Memory page at the full 900px width for the
    /// page-internal narrow-layout test (the Settings modal shell has its
    /// own 200px rail plus the sidebar, so page chrome geometry is tested
    /// directly here while the shell has runtime tests in main.rs).
    fn memory_page_view(s: &crate::State, _cx: &mut rune::Cx<crate::State>) -> El {
        memory_view(s)
    }

    #[test]
    fn memory_meta_and_long_tokens_stay_inside_cells_at_900() {
        // UI-wave-B items 3/4/10/11: at 900 the detail meta cells, the
        // list-row micro line and long detail tokens ellipsise/wrap
        // inside their cells instead of overprinting neighbours.
        let mut s = crate::demo_state();
        open_test_dest(&mut s, crate::settings_page::RailDest::Memory);
        let bot = s.display_bot();
        s.library.memory.loaded_bot = bot;
        seed_memory_demo(&mut s);
        s.library.memory.facts.push(MemoryFact {
            id: 99,
            kind: "fact".into(),
            text: format!("word {} tail", "m".repeat(300)),
            tags: vec![format!("launch-{}", "t".repeat(90))],
            importance: 5,
            updated_at_ms: now_ms() - 86_400_000,
            use_count: 7,
            shared: false,
            superseded_by: Some(12),
            source: Some("learned in a chat".into()),
            score: None,
        });
        s.library.memory.selected_fact = Some(99);
        let mut r = rune::Runtime::new(
            s,
            memory_page_view,
            (900.0, 600.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        let find = |r: &rune::Runtime<crate::State>, key: &str| {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .unwrap_or_else(|| panic!("element {key} present"))
        };
        let inside = |inner: [f32; 4], outer: [f32; 4], what: &str| {
            assert!(
                inner[0] >= outer[0] - 1.0 && inner[0] + inner[2] <= outer[0] + outer[2] + 1.0,
                "{what} {inner:?} escapes {outer:?} horizontally"
            );
        };
        // Item 10: header sub is a single line.
        let sub = find(&r, "memory-head-sub");
        assert!(sub.rect[3] < 24.0, "header sub one line: {:?}", sub.rect);
        // Item 4: list-row micro line ellipsises inside the row.
        let row = find(&r, "memrow/99");
        for key in ["memrow-meta/99", "memrow-superseded/99", "memrow-tags/99"] {
            let e = find(&r, key);
            assert!(e.truncate, "{key} truncates");
            inside(e.rect, row.rect, key);
        }
        // Item 3: detail meta values truncate inside their cells (no
        // overprint into the Importance cell).
        let vis_cell = find(&r, "memdetail-meta-visibility/99");
        let vis = find(&r, "memdetail-meta-visibility-v/99");
        assert!(vis.truncate, "visibility value truncates");
        inside(vis.rect, vis_cell.rect, "visibility value");
        let imp_cell = find(&r, "memdetail-meta-importance/99");
        let imp_n = find(&r, "memdetail-importance-n/99");
        inside(imp_n.rect, imp_cell.rect, "importance value");
        let tags_cell = find(&r, "memdetail-meta-tags/99");
        let tags_v = find(&r, "memdetail-meta-tags-v/99");
        assert!(tags_v.truncate, "tags value truncates");
        inside(tags_v.rect, tags_cell.rect, "tags value");
        // Item 11: long-token detail spans wrap inside the detail pane.
        let pane = find(&r, "memory-detail-pane");
        let wide: Vec<_> = r
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("memdetail-text/99"))
                    && e.rect[0] + e.rect[2] > pane.rect[0] + pane.rect[2] + 1.0
            })
            .collect();
        assert!(
            wide.is_empty(),
            "detail token spans escape pane: {:?}",
            wide.iter()
                .map(|e| (e.key.clone(), e.rect))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn memory_m3_row_click_selects_fact_in_detail_pane() {
        // Runtime proof: clicking the second master row selects it and
        // the detail pane (large kind chip + full content + actions)
        // switches to that fact.
        let mut s = crate::demo_state();
        open_test_dest(&mut s, crate::settings_page::RailDest::Memory);
        let bot = s.display_bot();
        s.library.memory.loaded_bot = bot;
        seed_memory_demo(&mut s);
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        // Default selection: first filtered fact (#12).
        assert_eq!(r.state.library.memory.selected_fact, None);
        assert!(r.find("memory-panes").is_some(), "panes row");
        assert!(r.find("memory-list-pane").is_some(), "list pane");
        assert!(r.find("memory-detail-pane").is_some(), "detail pane");
        assert!(r.find("memrow/12").is_some(), "first row");
        assert!(r.find("memdetail-text/12").is_some(), "first fact detail");
        assert!(r.find("memdetail-share/12").is_some(), "share action");
        // List glance: explicit visibility on every row + ★ micro-meta.
        assert!(r.find("memory-notes-anchor").is_some(), "core notes anchor");
        assert!(r.find("memrow-vis/12").is_some(), "shared word on #12");
        assert!(r.find("memrow-vis/11").is_some(), "private word on #11");
        assert!(r.find("memrow-meta/12").is_some(), "star micro-meta #12");
        assert!(r.find("memrow-meta/11").is_some(), "star micro-meta #11");
        // Detail de-dupe: no Kind meta cell (chip says it), visibility
        // stated once in the grid, Related section for tag-sharers.
        assert!(r.find("memdetail-meta-kind/12").is_none(), "no Kind meta");
        assert!(
            r.find("memdetail-meta-visibility-v/12").is_some(),
            "visibility meta"
        );
        assert!(r.find("memdetail-related/9").is_some(), "related #9 row");
        // Large kind chip in the detail pane is 32px tall (the 28px
        // standard chip's detail variant — the crowding fix).
        let chip_h = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("memdetail-kind/12") && !e.exiting)
            .map(|e| e.rect[3])
            .unwrap_or(0.0);
        assert!(chip_h >= 31.0, "detail chip height {chip_h}");

        // Click the second row (#11, the Preference fact).
        let (x, y) = r.find("memrow/11").expect("second row");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.library.memory.selected_fact, Some(11));
        assert!(r.find("memdetail-text/11").is_some(), "detail switched");
        assert!(r.find("memdetail-text/12").is_none(), "old detail gone");
        assert!(r.find("memdetail-kind/11").is_some(), "preference chip");
        assert!(
            r.find("memdetail-share/11").is_some(),
            "actions for selected fact"
        );
        assert!(r.find("memdetail-forget/11").is_some(), "forget action");

        // Superseded fact: selecting #9 shows its note and no actions.
        let (x, y) = r.find("memrow/9").expect("superseded row");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.library.memory.selected_fact, Some(9));
        assert!(r.find("memdetail-superseded-note/9").is_some(), "note");
        assert!(r.find("memdetail-share/9").is_none(), "no share");
        assert!(r.find("memdetail-forget/9").is_none(), "no forget");

        // Superseded-by jump: clicking it selects the replacement fact.
        assert!(r.find("memdetail-superseded-jump/9").is_some(), "jump row");
        skills_press_key(&mut r, "memdetail-superseded-jump/9");
        assert_eq!(r.state.library.memory.selected_fact, Some(12));
        assert!(r.find("memdetail-text/12").is_some(), "jumped to #12");
    }

    fn mem_runtime() -> rune::Runtime<State> {
        let mut s = crate::demo_state();
        open_test_dest(&mut s, crate::settings_page::RailDest::Memory);
        let bot = s.display_bot();
        s.library.memory.loaded_bot = bot;
        seed_memory_demo(&mut s);
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        r
    }

    #[test]
    fn memory_m3_share_requires_inline_confirm() {
        let mut r = mem_runtime();
        // Select private Preference #11 and press Share: first click
        // only arms the confirm, nothing is shared yet.
        skills_press_key(&mut r, "memrow/11");
        assert_eq!(r.state.library.memory.selected_fact, Some(11));
        skills_press_key(&mut r, "memdetail-share/11");
        assert!(
            r.find("memdetail-share-confirm-text/11").is_some(),
            "confirm text armed"
        );
        assert!(
            r.find("memdetail-share-confirm/11").is_some(),
            "confirm btn"
        );
        assert!(r.find("memdetail-share-cancel/11").is_some(), "cancel btn");
        let shared = r
            .state
            .library
            .memory
            .facts
            .iter()
            .find(|f| f.id == 11)
            .map(|f| f.shared);
        assert_eq!(shared, Some(false), "not shared on first click");
        // Cancel disarms without sharing.
        skills_press_key(&mut r, "memdetail-share-cancel/11");
        assert!(r.find("memdetail-share-confirm/11").is_none(), "disarmed");
        // Arm again, then Confirm executes the existing handler.
        skills_press_key(&mut r, "memdetail-share/11");
        skills_press_key(&mut r, "memdetail-share-confirm/11");
        let shared = r
            .state
            .library
            .memory
            .facts
            .iter()
            .find(|f| f.id == 11)
            .map(|f| f.shared);
        assert_eq!(shared, Some(true), "shared on confirm (offline demo)");
        assert_eq!(
            r.state.library.memory.status,
            "#11 is now shared with every wot."
        );
    }

    #[test]
    fn memory_m3_forget_pinned_undo_bar_and_row_undo() {
        let mut r = mem_runtime();
        // Forget the selected fact (#12 by default): the pinned undo
        // bar appears at the detail pane bottom, and its row gains an
        // always-visible Forgotten + Undo affordance.
        skills_press_key(&mut r, "memdetail-forget/12");
        assert!(
            r.state
                .library
                .memory
                .pending_forget
                .iter()
                .any(|p| p.fact.id == 12),
            "pending forget armed"
        );
        assert!(r.find("memdetail-undobar/12").is_some(), "pinned undo bar");
        assert!(r.find("memdetail-undobar-undo/12").is_some(), "bar undo");
        assert!(r.find("memrow-undo/12").is_some(), "row undo visible");
        assert!(r.find("memrow-forgotten/12").is_some(), "forgotten tag");
        // The bar survives a selection change while pending.
        skills_press_key(&mut r, "memrow/11");
        assert_eq!(r.state.library.memory.selected_fact, Some(11));
        assert!(r.find("memdetail-undobar/12").is_some(), "bar survives");
        // Row Undo cancels the pending entry (no op ever sent).
        skills_press_key(&mut r, "memrow-undo/12");
        assert!(
            r.state.library.memory.pending_forget.is_empty(),
            "undo cancelled pending forget"
        );
        assert_eq!(r.state.library.memory.status, "Kept #12.");
        assert!(r.find("memdetail-undobar/12").is_none(), "bar gone");
    }

    #[test]
    fn memory_virtual_rows_mount_bounded_window_at_2000_facts() {
        // MED 9: with 2000 facts the mounted row count must stay a
        // small window (not 2000), while selection, related jumps and
        // the pinned undo bar (outside the virtual list) still work.
        let mut s = crate::demo_state();
        open_test_dest(&mut s, crate::settings_page::RailDest::Memory);
        let bot = s.display_bot();
        s.library.memory.loaded_bot = bot;
        seed_memory_demo(&mut s);
        s.library.memory.facts = (1..=2000)
            .map(|id| MemoryFact {
                id,
                kind: "fact".into(),
                text: format!("Fact number {id} with enough words to wrap a line or two."),
                tags: if id <= 2 {
                    vec!["shared-tag".into()]
                } else {
                    vec![format!("tag-{id}")]
                },
                importance: 3,
                updated_at_ms: 1_700_000_000_000,
                shared: false,
                ..Default::default()
            })
            .collect();
        s.library.memory.selected_fact = None;
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(
            r.state.library.memory.filtered_idx.len(),
            2000,
            "filter cache built for all facts"
        );
        let mounted = r
            .elements()
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("memrow/")))
            .count();
        assert!(
            (1..100).contains(&mounted),
            "virtual window mounts a bounded slice, got {mounted} of 2000"
        );
        assert!(r.find("memrow/1").is_some(), "first row mounted");
        // Selection still works on a mounted row.
        skills_press_key(&mut r, "memrow/2");
        assert_eq!(r.state.library.memory.selected_fact, Some(2));
        // Related jump: fact 2 shares its tag with fact 1.
        assert!(
            r.find("memdetail-related/1").is_some(),
            "related fact offered in detail pane"
        );
        skills_press_key(&mut r, "memdetail-related/1");
        assert_eq!(r.state.library.memory.selected_fact, Some(1));
        // Pinned undo bar lives outside the virtual list and survives.
        skills_press_key(&mut r, "memdetail-forget/1");
        assert!(
            r.find("memdetail-undobar/1").is_some(),
            "pinned undo bar mounted beside (not inside) the list"
        );
        skills_press_key(&mut r, "memdetail-undobar-undo/1");
        assert!(
            r.state.library.memory.pending_forget.is_empty(),
            "undo via pinned bar cancels the pending forget"
        );
    }

    #[test]
    fn skills_virtual_rows_mount_bounded_window() {
        let mut s = skills_fixture_state();
        s.library.skills.skills = (0..500)
            .map(|i| SkillInfo {
                name: format!("skill-{i}"),
                description: format!("Description for skill {i}."),
                body: format!("Body of skill {i}."),
                scope: "wot".into(),
                loads: i as u32,
                ..Default::default()
            })
            .collect();
        s.library.skills.changes.clear();
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.library.skills.visible_idx.len(), 500);
        let mounted = r
            .elements()
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("skill/")))
            .count();
        assert!(
            (1..100).contains(&mounted),
            "skills virtual window is bounded, got {mounted} of 500"
        );
        // Expanding a mounted row still reveals its detail.
        skills_press_key(&mut r, "skill-view/skill-0");
        assert!(
            r.find("skill-desc/skill-0").is_some(),
            "expanded detail mounted"
        );
    }

    #[test]
    fn skills_changes_virtual_rows_mount_bounded_window_at_500() {
        // F8: the Background-learning list is virtualized — 500
        // changes mount a bounded window of cards, not 500 cards.
        let mut s = skills_fixture_state();
        let bot = s.library.skills.loaded_bot.clone();
        s.library.skills.changes = (1..=500)
            .map(|id| SkillChange {
                id,
                bot: bot.clone(),
                name: format!("skill-{id}"),
                scope: "wot".into(),
                kind: "update".into(),
                reverted: false,
                description: format!("Change {id} description."),
                body: format!("Change {id} body."),
                reason: format!("Reason {id}."),
                diff: String::new(),
                created_at_ms: 1,
                source: Some("review".into()),
            })
            .collect();
        s.library.skills.changes_gen = s.library.skills.changes_gen.wrapping_add(1);
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.library.skills.changes.len(), 500);
        let mounted = r
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("change/")))
            .count();
        assert!(
            (1..100).contains(&mounted),
            "changes window is bounded, got {mounted} of 500"
        );
        assert!(r.find("change/1").is_some(), "first change card mounted");
    }

    #[test]
    fn handle_memory_clears_loading_and_keeps_pending_forgets() {
        let mut s = crate::demo_state();
        s.library.memory.loading = true;
        s.library.memory.loaded_bot = "launch-bot".to_string();
        let now = Instant::now();
        // #99 pending (daemon still holds it; this reply omits it, e.g.
        // a filtered list) and #7 pending and still listed.
        mark_forget(
            &mut s.library.memory.pending_forget,
            MemoryFact {
                id: 99,
                ..Default::default()
            },
            "launch-bot".to_string(),
            now,
        );
        mark_forget(
            &mut s.library.memory.pending_forget,
            MemoryFact {
                id: 7,
                ..Default::default()
            },
            "launch-bot".to_string(),
            now,
        );
        let msg = json!({
            "type": "memory",
            "blocks": [],
            "facts": [{
                "id": 7, "kind": "fact", "text": "A fact.", "tags": [],
                "importance": 1, "updated_at_ms": 1, "use_count": 0,
                "shared": false, "superseded_by": null, "source": null, "score": null
            }],
            "history": [],
            "stats": { "active": 1, "superseded": 0, "messages": 0, "undigested": 0 }
        });
        assert!(handle_memory(&mut s, &msg));
        assert!(!s.library.memory.loading);
        assert!(!s.library.memory.load_failed);
        // B-B1: a list reply never prunes pending forgets — entries clear
        // only at the flush (op sent) or on Undo (op never sent), so #99
        // stays pending (and #7 still renders forgotten, not resurrected
        // as normal) until expiry.
        let pending_ids: Vec<i64> = s
            .library
            .memory
            .pending_forget
            .iter()
            .map(|p| p.fact.id)
            .collect();
        assert_eq!(pending_ids, vec![99, 7]);
        assert!(is_pending_forget(&s, 7));
        assert!(!s.expanded.contains("memforgotten:7"));
    }

    #[test]
    fn pending_forget_defers_until_window_expires() {
        // Pure helpers, explicit `now`: no daemon, no sleeping. Inside
        // the window nothing is flushable (no op would be sent yet);
        // at/after the deadline the pending forget flushes exactly once.
        let mut pending: Vec<PendingForget> = Vec::new();
        let now = Instant::now();
        mark_forget(
            &mut pending,
            MemoryFact {
                id: 7,
                ..Default::default()
            },
            "launch-bot".to_string(),
            now,
        );
        // Re-marking the same (bot, id) keeps a single entry.
        mark_forget(
            &mut pending,
            MemoryFact {
                id: 7,
                ..Default::default()
            },
            "launch-bot".to_string(),
            now,
        );
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].deadline, now + FORGET_UNDO_WINDOW);
        assert!(expired_flush_ids(&pending, now + Duration::from_secs(1)).is_empty());
        assert_eq!(
            expired_flush_ids(&pending, now + FORGET_UNDO_WINDOW),
            vec![7]
        );
        // The peek above did not drain anything.
        assert_eq!(pending.len(), 1);
        let taken = take_expired_forgets(
            &mut pending,
            now + FORGET_UNDO_WINDOW + Duration::from_secs(1),
        );
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].fact.id, 7);
        assert_eq!(taken[0].bot, "launch-bot");
        assert!(pending.is_empty());
    }

    #[test]
    fn pending_forget_undo_cancels_before_any_op() {
        // Undo removes the pending entry, so no op is ever sent for it —
        // even after the deadline passes it must not become flushable.
        let mut pending: Vec<PendingForget> = Vec::new();
        let now = Instant::now();
        mark_forget(
            &mut pending,
            MemoryFact {
                id: 7,
                ..Default::default()
            },
            "launch-bot".to_string(),
            now,
        );
        mark_forget(
            &mut pending,
            MemoryFact {
                id: 8,
                ..Default::default()
            },
            "launch-bot".to_string(),
            now,
        );
        assert!(cancel_undo(&mut pending, "launch-bot", 7));
        assert!(!cancel_undo(&mut pending, "launch-bot", 7));
        // Same numeric id on another wot is a different entry.
        assert!(!cancel_undo(&mut pending, "other-bot", 8));
        assert_eq!(pending.len(), 1);
        let after = now + Duration::from_secs(60);
        assert_eq!(expired_flush_ids(&pending, after), vec![8]);
        let taken = take_expired_forgets(&mut pending, after);
        assert_eq!(taken.iter().map(|p| p.fact.id).collect::<Vec<_>>(), vec![8]);
    }

    #[test]
    fn flush_expired_pending_forgets_offline_removes_row_once_expired() {
        // Demo/offline State (no socket): before the deadline the row
        // stays (pending, undoable); at/after it the flush removes the
        // row locally and only then may the status claim "Forgot".
        let mut s = crate::demo_state();
        s.library.memory.loaded_bot = "launch-bot".to_string();
        s.library.memory.facts = vec![MemoryFact {
            id: 7,
            text: "A fact.".to_string(),
            ..Default::default()
        }];
        let now = Instant::now();
        mark_forget(
            &mut s.library.memory.pending_forget,
            s.library.memory.facts[0].clone(),
            "launch-bot".to_string(),
            now,
        );
        assert!(!flush_expired_pending_forgets(&mut s, now));
        assert_eq!(s.library.memory.facts.len(), 1);
        assert!(is_pending_forget(&s, 7));
        let later = now + FORGET_UNDO_WINDOW;
        assert!(flush_expired_pending_forgets(&mut s, later));
        assert!(s.library.memory.facts.is_empty());
        assert!(s.library.memory.pending_forget.is_empty());
        assert_eq!(s.library.memory.status, "Forgot #7.");
        // Second flush is a no-op (op already sent exactly once offline).
        assert!(!flush_expired_pending_forgets(&mut s, later));
    }

    #[test]
    fn tick_memory_flushes_expired_pending_forget_without_interaction() {
        // B-C1: the poll-time tick is the idle-page expiry path. Empty
        // pending is a cheap no-op; unexpired stays undoable; expired
        // flushes (row removed, cleared, status claims "Forgot") exactly
        // like the interaction entry points.
        let mut s = crate::demo_state();
        tick_memory(&mut s);
        assert!(s.library.memory.pending_forget.is_empty());
        assert!(s.library.memory.status.is_empty());

        s.library.memory.loaded_bot = "launch-bot".to_string();
        s.library.memory.facts = vec![MemoryFact {
            id: 7,
            text: "A fact.".to_string(),
            ..Default::default()
        }];
        mark_forget(
            &mut s.library.memory.pending_forget,
            s.library.memory.facts[0].clone(),
            "launch-bot".to_string(),
            Instant::now(),
        );
        // Inside the 5s window the tick leaves the entry pending.
        tick_memory(&mut s);
        assert_eq!(s.library.memory.facts.len(), 1);
        assert!(is_pending_forget(&s, 7));

        // Deadline at/before the tick's instant counts as expired
        // (monotonic trend; set without subtracting from a boot-relative
        // clock). No interaction, no reply: the tick alone flushes.
        s.library.memory.pending_forget[0].deadline = Instant::now();
        tick_memory(&mut s);
        assert!(s.library.memory.pending_forget.is_empty());
        assert!(s.library.memory.facts.is_empty());
        assert_eq!(s.library.memory.status, "Forgot #7.");

        // Idle again: a second tick changes nothing.
        tick_memory(&mut s);
        assert_eq!(s.library.memory.status, "Forgot #7.");
    }

    #[test]
    fn fact_age_label_thresholds() {
        let now: i64 = 1_700_000_000_000;
        let label = |updated_at_ms: i64| fact_age_label(updated_at_ms, now);
        // Missing/zero (and negative) never fakes an age.
        assert_eq!(label(0), None);
        assert_eq!(label(-1), None);
        // Future/clock-skew and under a minute read as just now.
        assert_eq!(label(now).as_deref(), Some("just now"));
        assert_eq!(label(now - 30_000).as_deref(), Some("just now"));
        assert_eq!(label(now + 60_000).as_deref(), Some("just now"));
        // Minutes, floored, up to 59 m.
        assert_eq!(label(now - 60_000).as_deref(), Some("1 m ago"));
        assert_eq!(label(now - 5 * 60_000).as_deref(), Some("5 m ago"));
        assert_eq!(
            label(now - (59 * 60_000 + 59_000)).as_deref(),
            Some("59 m ago")
        );
        // Hours, floored, up to 23 h.
        assert_eq!(label(now - 3_600_000).as_deref(), Some("1 h ago"));
        assert_eq!(label(now - 23 * 3_600_000).as_deref(), Some("23 h ago"));
        // Days in the design's "2 d ago" style, up to 6 d.
        assert_eq!(label(now - 86_400_000).as_deref(), Some("1 d ago"));
        assert_eq!(label(now - 2 * 86_400_000).as_deref(), Some("2 d ago"));
        assert_eq!(label(now - 6 * 86_400_000).as_deref(), Some("6 d ago"));
        // Weeks from 7 d on, floored.
        assert_eq!(label(now - 7 * 86_400_000).as_deref(), Some("1 w ago"));
        assert_eq!(label(now - 13 * 86_400_000).as_deref(), Some("1 w ago"));
        assert_eq!(label(now - 14 * 86_400_000).as_deref(), Some("2 w ago"));
        assert_eq!(label(now - 30 * 86_400_000).as_deref(), Some("4 w ago"));
    }

    #[test]
    fn memory_search_border_follows_textedit_focused() {
        // B-C4 proof readiness: the shipped pill's ring is driven by the
        // real `TextEdit.focused` state — focused is the 1.5px brightest
        // outline, unfocused the 1px hairline-strong border.
        assert_eq!(memory_search_border(true), (1.5, TEXT));
        assert_eq!(memory_search_border(false), (1.0, BORDER2));
    }

    #[test]
    fn skill_card_long_text_wraps_inside_card() {
        fn rect_of(r: &rune::Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        let name = "python-package-scaffold";
        let mut s = crate::demo_state();
        // Keep poll from treating this as a page transition, which would
        // re-seed the demo skills over the fixture below.
        open_test_dest(&mut s, crate::settings_page::RailDest::Skills);
        let bot = s.display_bot();
        s.library.skills.loaded_bot = bot;
        s.library.skills.changes.clear();
        s.library.skills.skills = vec![SkillInfo {
            name: name.to_string(),
            description: "Scaffold a new Python package whenever asked to start one: \
                create the src layout, pyproject metadata, tests skeleton and CI \
                workflow, then verify the package imports cleanly before handing \
                back the summary of what was generated for review."
                .to_string(),
            body: "First create the directory tree and write the packaging \
                metadata, then run the verification command and keep the full \
                report at \
                /private/var/folders/ty/zbd319w909zcscmsq7ghjm3r0000gn/T/opencode/very-long-output.json \
                for the record.\nSecond paragraph: only hand back once the \
                generated package imports cleanly and its test skeleton passes \
                in a fresh interpreter with no user site packages enabled."
                .to_string(),
            scope: "wot".to_string(),
            loads: 12,
            wins: 9,
            fails: 1,
            last_note: Some(
                "The scaffold missed the CI workflow on the last two runs \
                 because the template path changed; re-check where the \
                 workflow template lives before generating anything new."
                    .to_string(),
            ),
            ..Default::default()
        }];
        s.expanded.insert(format!("skill/{name}"));

        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }

        let card_key = format!("skill/{name}");
        assert!(r.find(&card_key).is_some(), "skill card");
        let desc = rect_of(&r, &format!("skill-desc/{name}"));
        assert!(
            r.find(&format!("skill-desc/{name}")).is_some(),
            "description goes through wrap_text"
        );
        assert!(
            desc[3] > 2.0 * 13.0,
            "long description wraps to multiple lines, height {}",
            desc[3]
        );
        let note = rect_of(&r, &format!("skill-note/{name}"));
        assert!(
            r.find(&format!("skill-note/{name}")).is_some(),
            "last note goes through wrap_text"
        );
        assert!(
            note[3] > 2.0 * 12.0,
            "long last note wraps to multiple lines, height {}",
            note[3]
        );
        let body = rect_of(&r, &format!("skill-body/{name}"));
        assert!(
            r.find(&format!("skill-body/{name}")).is_some(),
            "expanded body goes through wrap_text"
        );
        assert!(
            body[3] > 2.0 * 12.5,
            "long body wraps to multiple lines, height {}",
            body[3]
        );

        // Nothing in the card subtree crosses the card's right edge
        // (mirrors `approval_long_command_wraps_inside_card` in main.rs).
        let card = rect_of(&r, &card_key);
        let card_right = card[0] + card[2];
        let els = r.elements();
        let subtree = els
            .iter()
            .filter(|e| !e.exiting && e.path.replace("%2F", "/").contains(&card_key))
            .count();
        assert!(
            subtree > 10,
            "skill card subtree measured: {subtree} elements"
        );
        let offenders: Vec<String> = els
            .into_iter()
            .filter(|e| !e.exiting)
            .filter(|e| e.path.replace("%2F", "/").contains(&card_key))
            .filter(|e| e.rect[0] + e.rect[2] > card_right + 1.0)
            .map(|e| {
                format!(
                    "{} {:?} right {} > card right {card_right}",
                    e.path,
                    e.key,
                    e.rect[0] + e.rect[2]
                )
            })
            .collect();
        assert!(
            offenders.is_empty(),
            "skill card subtree overflows card right edge {card_right}: {offenders:?}"
        );
    }

    fn skills_press_key(r: &mut rune::Runtime<State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("press {key} present"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..3 {
            r.frame(1.0 / 60.0);
        }
    }

    fn skills_type_text(r: &mut rune::Runtime<State>, text: &str) {
        for ch in text.chars() {
            r.key(rune::KeyEvent {
                key: rune::Key::Text(ch.to_string()),
                mods: rune::Mods::default(),
            });
            r.frame(1.0 / 60.0);
        }
    }

    fn skills_fixture_state() -> State {
        let mut s = crate::demo_state();
        open_test_dest(&mut s, crate::settings_page::RailDest::Skills);
        let bot = s.display_bot();
        s.library.skills.loaded_bot = bot;
        s.library.skills.changes.clear();
        s.library.skills.skills = vec![
            SkillInfo {
                name: "launch-email".into(),
                description: "Schedule launch emails at the best hour.".into(),
                body: "Pick the best hour, then schedule and confirm.".into(),
                scope: "shared".into(),
                loads: 14,
                wins: 9,
                fails: 1,
                last_note: Some("Subject line was too long.".into()),
                pinned: true,
                stale: false,
                ..Default::default()
            },
            SkillInfo {
                name: "weekly-digest".into(),
                description: "Summarize the week into a short digest.".into(),
                body: "Pull the numbers and write three bullets.".into(),
                scope: "wot".into(),
                loads: 3,
                wins: 0,
                fails: 0,
                last_note: None,
                pinned: false,
                stale: true,
                ..Default::default()
            },
        ];
        s
    }

    #[test]
    fn skills_filter_ranks_name_prefix_then_substrings() {
        let s = skills_fixture_state();
        let sk = &s.library.skills.skills;
        assert_eq!(skill_visible_indices(sk, ""), vec![0, 1]);
        assert_eq!(skill_visible_indices(sk, "week"), vec![1]);
        assert_eq!(skill_visible_indices(sk, "LAUNCH"), vec![0]);
        // Description substring.
        assert_eq!(skill_visible_indices(sk, "summarize"), vec![1]);
        assert_eq!(skill_visible_indices(sk, "zzz"), Vec::<usize>::new());
        // Prefix hits rank ahead of substring hits.
        let custom = vec![
            SkillInfo {
                name: "xdigest".into(),
                description: "plain".into(),
                ..Default::default()
            },
            SkillInfo {
                name: "digest-x".into(),
                description: "plain".into(),
                ..Default::default()
            },
        ];
        assert_eq!(skill_visible_indices(&custom, "digest"), vec![1, 0]);
    }

    #[test]
    fn skills_table_search_expand_pin_and_delete_arm() {
        let s = skills_fixture_state();
        let other_bot = s
            .bots
            .iter()
            .find(|b| b.id != s.library.skills.loaded_bot)
            .map(|b| b.id.clone())
            .expect("a second demo bot");
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }

        for key in [
            "skills-table",
            "skills-th-name",
            "skills-th-scope",
            "skills-th-stats",
            "skills-th-actions",
            "skills-search",
            "skill-name/launch-email",
            "skill-name/weekly-digest",
            "skill-shared/launch-email",
            "skill-scope/weekly-digest",
            "skill-pinned/launch-email",
            "skill-stale/weekly-digest",
            "skill-stats/launch-email",
            "skill-view/launch-email",
            "skill-pin/weekly-digest",
            "skill-share/launch-email",
            "skill-share/weekly-digest",
            "skill-delete/weekly-digest",
        ] {
            assert!(r.find(key).is_some(), "present: {key}");
        }
        // No Edit button: there is no skills edit op to wire one to.
        assert!(
            r.find("skill-edit/launch-email").is_none(),
            "no edit action"
        );
        // Collapsed by default: detail texts are not mounted.
        assert!(
            r.find("skill-desc/launch-email").is_none(),
            "collapsed desc"
        );
        assert!(
            r.find("skill-body/launch-email").is_none(),
            "collapsed body"
        );

        // View expands desc + last note + body under the row.
        skills_press_key(&mut r, "skill-view/launch-email");
        assert!(r.state.expanded.contains("skill/launch-email"));
        assert!(r.find("skill-desc/launch-email").is_some(), "expanded desc");
        assert!(r.find("skill-note/launch-email").is_some(), "expanded note");
        assert!(r.find("skill-body/launch-email").is_some(), "expanded body");
        skills_press_key(&mut r, "skill-view/launch-email");
        assert!(
            r.find("skill-desc/launch-email").is_none(),
            "collapsed again"
        );

        // Pin toggles the demo skill's pinned flag.
        skills_press_key(&mut r, "skill-pin/weekly-digest");
        let weekly = r
            .state
            .library
            .skills
            .skills
            .iter()
            .find(|x| x.name == "weekly-digest")
            .expect("weekly-digest still listed");
        assert!(weekly.pinned, "pin toggled demo state");
        assert_eq!(r.state.library.skills.status, "weekly-digest is pinned.");

        // Live search filters by name/description.
        skills_press_key(&mut r, "skills-search");
        skills_type_text(&mut r, "digest");
        assert_eq!(r.state.library.skills.query.text, "digest");
        assert!(r.find("skill-name/weekly-digest").is_some(), "match stays");
        assert!(r.find("skill-name/launch-email").is_none(), "filtered out");
        r.update(|s, _tx| {
            s.library.skills.query.replace_text("zzz");
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("skills-no-match").is_some(), "no-match row shown");
        r.update(|s, _tx| {
            s.library.skills.query.replace_text("");
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }

        // Delete stays an armed two-step flow.
        skills_press_key(&mut r, "skill-delete/weekly-digest");
        assert!(r.state.expanded.contains("delskill/weekly-digest"));
        assert!(r.find("skill-del-text/weekly-digest").is_some(), "arm text");
        assert!(
            r.find("skill-del-confirm/weekly-digest").is_some(),
            "confirm shown"
        );
        skills_press_key(&mut r, "skill-del-cancel/weekly-digest");
        assert!(!r.state.expanded.contains("delskill/weekly-digest"));
        assert!(r.find("skill-del-confirm/weekly-digest").is_none());
        skills_press_key(&mut r, "skill-delete/weekly-digest");
        skills_press_key(&mut r, "skill-del-confirm/weekly-digest");
        assert!(
            r.state
                .library
                .skills
                .skills
                .iter()
                .all(|x| x.name != "weekly-digest"),
            "confirmed delete removes the demo skill"
        );

        // Switching bot chips clears the skills search query.
        r.update(|s, _tx| {
            s.library.skills.query.replace_text("digest");
        });
        r.frame(1.0 / 60.0);
        skills_press_key(&mut r, &format!("skills-bot/{other_bot}"));
        assert_eq!(r.state.library.skills.loaded_bot, other_bot);
        assert!(
            r.state.library.skills.query.text.is_empty(),
            "query cleared on bot switch"
        );
    }

    fn test_rect_of(r: &rune::Runtime<State>, key: &str) -> [f32; 4] {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("element {key} present"))
            .rect
    }

    fn test_text_of(r: &rune::Runtime<State>, key: &str) -> Option<String> {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .and_then(|e| e.text)
    }

    fn test_horizontal_overflow(
        r: &rune::Runtime<State>,
        subtree_key: &str,
        bounds: [f32; 4],
    ) -> Vec<String> {
        let left = bounds[0] - 1.0;
        let right = bounds[0] + bounds[2] + 1.0;
        r.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.path.replace("%2F", "/").contains(subtree_key))
            .filter(|e| e.rect[2] > 0.0 && (e.rect[0] < left || e.rect[0] + e.rect[2] > right))
            .map(|e| {
                format!(
                    "{} {:?} rect {:?}",
                    e.key.unwrap_or_default(),
                    e.path,
                    e.rect
                )
            })
            .collect()
    }

    fn test_inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
        inner[0] >= outer[0] - 1.0
            && inner[0] + inner[2] <= outer[0] + outer[2] + 1.0
            && inner[1] >= outer[1] - 1.0
            && inner[1] + inner[3] <= outer[1] + outer[3] + 1.0
    }

    fn test_inside_h(inner: [f32; 4], outer: [f32; 4]) -> bool {
        inner[0] >= outer[0] - 1.0 && inner[0] + inner[2] <= outer[0] + outer[2] + 1.0
    }

    fn test_overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
        a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
    }

    fn test_check_memory_head(r: &rune::Runtime<State>, outer: [f32; 4], what: &str) {
        let page = test_rect_of(r, "memory-page");
        let pill = test_rect_of(r, "memory-search-pill");
        let field = test_rect_of(r, "memory-search");
        let dream = test_rect_of(r, "memory-dream");
        let stats = test_rect_of(r, "memory-stats");
        assert!(
            pill[2] >= 140.0,
            "{what}: search pill has usable width: {pill:?}"
        );
        assert!(
            field[2] >= 85.0,
            "{what}: search field keeps placeholder room: {field:?}"
        );
        assert!(
            pill[3] <= 35.0,
            "{what}: search pill stays one line: {pill:?}"
        );
        let field_el = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("memory-search") && !e.exiting)
            .expect("memory-search field");
        assert!(
            !field_el.wrap,
            "{what}: search placeholder stays on one line (single_line field)"
        );
        assert!(
            !field_el.text_cut,
            "{what}: search placeholder is not clipped"
        );
        assert!(
            !test_overlaps(field, dream) && !test_overlaps(pill, dream),
            "{what}: search does not overlap Dream now: pill {pill:?} field {field:?} dream {dream:?}"
        );
        assert!(
            test_inside_h(stats, page),
            "{what}: stats inside page bounds: stats {stats:?} page {page:?}"
        );
        assert!(
            test_inside_h(stats, outer),
            "{what}: stats inside outer bounds: stats {stats:?} outer {outer:?}"
        );
        let stats_el = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("memory-stats") && !e.exiting)
            .expect("memory-stats element");
        assert!(!stats_el.text_cut, "{what}: stats text not clipped");
    }

    #[test]
    fn memory_bot_chips_switch_wot_inside_settings_modal() {
        let mut s = crate::demo_state();
        crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Memory);
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.state.settings_open, "Settings modal open");
        assert_eq!(r.state.library.memory.loaded_bot, r.state.display_bot());
        let bot = r.state.library.memory.loaded_bot.clone();
        assert!(r.find("memory-bots").is_some(), "memory bot chips row");
        // Fixture: a launch-bot-only fact selected in the detail pane.
        r.update(|st, _| {
            st.library.memory.facts = vec![MemoryFact {
                id: 77,
                kind: "fact".into(),
                text: "Launch-only fixture fact.".into(),
                importance: 3,
                updated_at_ms: now_ms(),
                ..Default::default()
            }];
            st.library.memory.selected_fact = Some(77);
            st.library.memory.facts_gen = st.library.memory.facts_gen.wrapping_add(1);
            st.library.memory.filtered_fresh = false;
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("memrow/77").is_some(), "fixture row mounted");
        assert!(
            r.find("memdetail-text/77").is_some(),
            "fixture detail mounted"
        );
        let other = r
            .state
            .bots
            .iter()
            .find(|b| b.id != bot)
            .map(|b| b.id.clone())
            .expect("a second demo bot");
        assert!(
            r.find(&format!("memory-bot/{other}")).is_some(),
            "memory bot chip for {other}"
        );
        skills_press_key(&mut r, &format!("memory-bot/{other}"));
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(
            r.state.library.memory.loaded_bot, other,
            "tap switches loaded_bot"
        );
        assert_eq!(
            r.state.library.memory.selected_fact, None,
            "selection cleared for new wot"
        );
        assert_eq!(
            r.state.library.memory.drafts_for_bot, other,
            "core-note drafts rebuilt for new wot"
        );
        assert!(!r.state.library.memory.block_drafts.is_empty());
        assert!(
            r.find("memrow/77").is_none(),
            "old wot's fixture fact is gone"
        );
        assert!(r.find("memrow/12").is_some(), "new wot's facts loaded");
        assert!(
            r.find("memdetail-text/12").is_some(),
            "detail follows the new wot's facts"
        );
        let expected_name = prettify(&other);
        assert_eq!(
            test_text_of(&r, "memory-head-name").as_deref(),
            Some(expected_name.as_str()),
            "head names the picked wot"
        );
        // Staying on Settings > Memory must not let poll/memory_on_open
        // snap loaded_bot back to the display wot.
        for _ in 0..60 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.state.settings_open, "modal stays open");
        assert!(crate::settings_page::on_page(
            &r.state,
            crate::settings_page::RailDest::Memory
        ));
        assert_eq!(
            r.state.library.memory.loaded_bot, other,
            "poll keeps the picked wot"
        );
        assert!(
            r.find("memrow/12").is_some(),
            "picked wot's facts still shown"
        );
    }

    #[test]
    fn memory_panes_stack_inside_settings_modal_at_900() {
        // In the Settings modal, and as a page inside the shell surface.
        for (modal, container) in [(true, "settings-modal-card"), (false, "surface")] {
            let mut s = crate::demo_state();
            s.settings_open = modal;
            crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Memory);
            let mut r = rune::Runtime::new(
                s,
                crate::view,
                (900.0, 600.0),
                rune::Env {
                    system_dark: true,
                    scale: 2.0,
                },
            );
            r.poll = Some(crate::poll);
            r.frame(0.0);
            for _ in 0..40 {
                r.frame(1.0 / 60.0);
            }
            assert!(r.state.settings_open);
            assert!(r.find("memory-page").is_some(), "Memory pane mounted");
            let card = test_rect_of(&r, container);
            let list = test_rect_of(&r, "memory-list-pane");
            let detail = test_rect_of(&r, "memory-detail-pane");
            assert!(list[2] >= 240.0, "list meaningful width: {:?}", list);
            assert!(detail[2] >= 240.0, "detail meaningful width: {:?}", detail);
            assert!(
                test_inside_h(list, card),
                "list horizontally inside modal: {list:?} {card:?}"
            );
            assert!(
                test_inside_h(detail, card),
                "detail horizontally inside modal: {detail:?} {card:?}"
            );
            assert!(
                list[1] >= card[1] && detail[1] >= card[1],
                "panes begin inside the modal scroll: list {list:?} detail {detail:?} card {card:?}"
            );
            // The page is wider than the modal's pane: both fit side by side.
            let stacked = detail[1] >= list[1] + list[3] - 1.0;
            assert_eq!(
                stacked, modal,
                "only the modal stacks the panes: list {list:?} detail {detail:?}"
            );
            assert!(r.find("memrow/12").is_some(), "fact rows visible");
            assert!(
                r.find("memdetail-text/12").is_some(),
                "detail content visible"
            );
            assert!(
                r.find("memory-bots").is_some(),
                "memory wot chips visible in modal"
            );
            test_check_memory_head(&r, card, "900x600 modal");
            let overflow = test_horizontal_overflow(&r, "memory-page", card);
            assert!(
                overflow.is_empty(),
                "memory page overflows modal horizontally: {overflow:?}"
            );

            // Wide modal (1280x800): master-detail stays side-by-side with a
            // usable detail pane and no horizontal overflow.
            let mut s = crate::demo_state();
            s.settings_open = modal;
            crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Memory);
            let mut wide = rune::Runtime::new(
                s,
                crate::view,
                (1280.0, 800.0),
                rune::Env {
                    system_dark: true,
                    scale: 2.0,
                },
            );
            wide.poll = Some(crate::poll);
            wide.frame(0.0);
            for _ in 0..40 {
                wide.frame(1.0 / 60.0);
            }
            let wide_card = test_rect_of(&wide, container);
            let wide_list = test_rect_of(&wide, "memory-list-pane");
            let wide_detail = test_rect_of(&wide, "memory-detail-pane");
            assert!(
                wide_list[2] >= 300.0 && wide_detail[2] >= 300.0,
                "wide panes both usable: list {wide_list:?} detail {wide_detail:?}"
            );
            assert!(
                (wide_detail[1] - wide_list[1]).abs() <= 1.0,
                "wide panes sit side-by-side: list {wide_list:?} detail {wide_detail:?}"
            );
            assert!(
                test_inside_h(wide_list, wide_card) && test_inside_h(wide_detail, wide_card),
                "wide panes horizontally inside modal"
            );
            test_check_memory_head(&wide, wide_card, "1280x800 modal");
            let overflow = test_horizontal_overflow(&wide, "memory-page", wide_card);
            assert!(
                overflow.is_empty(),
                "wide memory page overflows modal horizontally: {overflow:?}"
            );
        }
    }

    #[test]
    fn memory_head_fits_direct_view_at_450() {
        // ~450 px pane/direct view (~402 px content after the 24 px
        // gutters): search + Dream wrap onto their own line with a usable
        // pill and the stats line wraps inside the page.
        let mut s = crate::demo_state();
        open_test_dest(&mut s, crate::settings_page::RailDest::Memory);
        let bot = s.display_bot();
        s.library.memory.loaded_bot = bot;
        seed_memory_demo(&mut s);
        let mut r = rune::Runtime::new(
            s,
            memory_page_view,
            (450.0, 600.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..40 {
            r.frame(1.0 / 60.0);
        }
        let page = test_rect_of(&r, "memory-page");
        assert!(page[2] >= 440.0, "direct view page width: {page:?}");
        test_check_memory_head(&r, page, "450 direct view");
        let overflow = test_horizontal_overflow(&r, "memory-page", page);
        assert!(
            overflow.is_empty(),
            "direct 450 memory page overflows horizontally: {overflow:?}"
        );
    }

    #[test]
    fn skills_table_compact_rows_fit_inside_settings_modal_at_900() {
        // In the Settings modal, and as a page inside the shell surface.
        for (modal, container) in [(true, "settings-modal-card"), (false, "surface")] {
            let mut s = crate::demo_state();
            s.settings_open = modal;
            crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Skills);
            let mut r = rune::Runtime::new(
                s,
                crate::view,
                (900.0, 600.0),
                rune::Env {
                    system_dark: true,
                    scale: 2.0,
                },
            );
            r.poll = Some(crate::poll);
            r.frame(0.0);
            for _ in 0..40 {
                r.frame(1.0 / 60.0);
            }
            assert!(r.state.settings_open);
            assert!(r.find("skills-page").is_some(), "Skills pane mounted");
            let card = test_rect_of(&r, container);
            let table = test_rect_of(&r, "skills-table");
            assert!(
                test_inside_h(table, card),
                "table horizontally inside modal: {table:?} {card:?}"
            );
            for name in ["launch-email", "weekly-digest"] {
                let name_rect = test_rect_of(&r, &format!("skill-name/{name}"));
                // Stacked rows in the modal; the wider page fits the columns.
                let cut = r.elements().into_iter().any(|e| {
                    !e.exiting
                        && e.text_cut
                        && e.key.as_deref() == Some(format!("skill-name/{name}").as_str())
                });
                assert!(
                    name_rect[2] >= if modal { 180.0 } else { 80.0 } && !cut,
                    "{name} Name cell has meaningful width: {name_rect:?} cut {cut}"
                );
                assert!(
                    test_inside(name_rect, table),
                    "{name} Name inside table: {name_rect:?}"
                );
                for action in [
                    format!("skill-view/{name}"),
                    format!("skill-pin/{name}"),
                    format!("skill-share/{name}"),
                    format!("skill-delete/{name}"),
                ] {
                    let rct = test_rect_of(&r, &action);
                    assert!(rct[2] >= 24.0, "{action} not collapsed: {rct:?}");
                    assert!(
                        test_inside(rct, table),
                        "{action} stays inside the table: {rct:?} {table:?}"
                    );
                    assert!(
                        test_inside_h(rct, card),
                        "{action} stays horizontally inside the modal: {rct:?} {card:?}"
                    );
                }
            }
            assert!(
                r.find("skills-th-name").is_some(),
                "Name header stays visible"
            );
            let head_a = test_rect_of(&r, "skill-head/launch-email");
            let head_b = test_rect_of(&r, "skill-head/weekly-digest");
            assert!(
                !modal || (head_a[3] >= 70.0 && head_b[3] >= 70.0),
                "compact rows keep their stacked height: {head_a:?} {head_b:?}"
            );
            assert!(
                head_b[1] >= head_a[1] + head_a[3] - 1.0,
                "compact rows do not overlap: {head_a:?} {head_b:?}"
            );
            let overflow = test_horizontal_overflow(&r, "skills-page", card);
            assert!(
                overflow.is_empty(),
                "skills page overflows modal horizontally: {overflow:?}"
            );

            // Wide modal (1280x800) keeps the four-column row layout with a
            // usable Name column and actions inside the table card.
            let mut s = crate::demo_state();
            s.settings_open = modal;
            crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Skills);
            let mut wide = rune::Runtime::new(
                s,
                crate::view,
                (1280.0, 800.0),
                rune::Env {
                    system_dark: true,
                    scale: 2.0,
                },
            );
            wide.poll = Some(crate::poll);
            wide.frame(0.0);
            for _ in 0..40 {
                wide.frame(1.0 / 60.0);
            }
            let wide_card = test_rect_of(&wide, container);
            let wide_table = test_rect_of(&wide, "skills-table");
            let wide_name = test_rect_of(&wide, "skill-name/launch-email");
            assert!(
                wide_name[2] >= 80.0,
                "wide Name column shows the full skill name: {wide_name:?}"
            );
            let wide_name_el = wide
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("skill-name/launch-email") && !e.exiting)
                .expect("wide name element");
            assert!(!wide_name_el.text_cut, "wide Name not truncated");
            assert!(test_inside(wide_name, wide_table));
            assert!(test_inside_h(wide_table, wide_card));
            for action in [
                "skill-view/launch-email",
                "skill-pin/launch-email",
                "skill-share/launch-email",
                "skill-delete/launch-email",
            ] {
                let rct = test_rect_of(&wide, action);
                assert!(
                    test_inside(rct, wide_table),
                    "{action} inside wide table: {rct:?} {wide_table:?}"
                );
                assert!(test_inside_h(rct, wide_card));
            }
            let overflow = test_horizontal_overflow(&wide, "skills-page", wide_card);
            assert!(
                overflow.is_empty(),
                "wide skills page overflows modal horizontally: {overflow:?}"
            );
        }
    }
}
