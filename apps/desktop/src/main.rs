//! wot desktop — a Grok-bot-inspired multi-wot chat app in Anomaly Rune.
//!
//! Rune port of the web UI contract (`apps/web/index.html`, AGENTS.md "UI contract"):
//! the daemon is the truth; this app is a thin renderer folding
//! `hello -> snapshot -> deltas` over the wotd Unix socket (NDJSON, same wire as
//! `crates/client`). It opens in quick-chat draft mode (default wot preselected),
//! never parses `@bot` routing (the wot relays), and renders the durable events:
//! approvals ("Needs your OK"), secrets (password field, value never echoed),
//! queued messages, guardian reviews, compacted/shaken/skill-learned notices.
//!
//! Animation is Rune-native: keyed elements + analytic springs (`tok::motion` pairs),
//! presence transitions on every mount/removal, `matched` flights for selection,
//! renderer-owned loops for the thinking orbit / breathing avatars / blinking eyes.
//! Daemon-driven commits are unprompted, so `poll` calls `tx.animated()` whenever it
//! folds an event in — otherwise entrances would land instantly. Reduced Motion is
//! handled by Rune's property classes (spatial lanes snap to a short fade).

#![forbid(unsafe_code)]
// The event-fold code mirrors the web UI's if-chain fold step-for-step, and sessions
// are built default-then-filled from snapshot JSON — both read clearer un-collapsed.
#![allow(clippy::collapsible_if, clippy::field_reassign_with_default)]

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rune::tok::motion;
use rune::{
    Align, AppSpec, Beat, Color, Curve, Cx, Easing, El, GrowthSpec, Key, KeyEvent, LoopSpec, Mark,
    MarkRange, PillStyle, Pixels, PointerEvent, ScrollFade, ScrollSpec, Sequence, Span, TextEdit,
    TextStyle, Transition, Tx, Waker, auto_grow, col, color, el, memo, row, text, text_input,
};

mod jobs_page;
mod library;
mod markdown;
mod mcp_page;
mod secrets_page;
mod settings_page;
mod wot_admin;

// ---------------------------------------------------------------- tokens

fn c(hex: &str) -> Color {
    // Perf-UI1: `color::hex` re-parses (and sRGB-decodes) the same palette
    // strings for every element on every rebuild. Cache by hex string;
    // the parse happens once per distinct colour for the process life.
    static CACHE: OnceLock<Mutex<HashMap<String, Color>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(col) = guard.get(hex) {
            return *col;
        }
    }
    let col = color::hex(hex).unwrap_or(Color::WHITE);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(hex.to_string(), col);
    }
    col
}

const APP_BG: &str = "#0a0a0a";
const SIDEBAR_BG: &str = "#0d0d0d";
const SURFACE: &str = "#141414";
const SURFACE2: &str = "#1e1e1e";
const BUBBLE_BOT: &str = "#2a2a2a";
const BORDER: &str = "#1f1f1f";
const BORDER2: &str = "#2e2e2e";
const BORDER3: &str = "#3d3d3d";
const TEXT: &str = "#f7f7f7";
const TEXT2: &str = "#a3a3a3";
const TEXT3: &str = "#8e8e93";
const MUTED: &str = "#6f6f74";
/// Plain @mentions render in body colour (M-B2): this token aliases the
/// body text colour, so `markdown.rs` mention/link spans and the jobs
/// `@wot` tag inherit TEXT instead of the old blue accent. There is no
/// blue mention colour anywhere (design §1).
const MENTION: &str = TEXT;
const AMBER: &str = "#f5a623";
const RED: &str = "#ff5f57";
const GREEN_OK: &str = "#3ddc84";

/// Switch ON track (Settings A promoted token, S26b): named here so every
/// surface reads the same neutral step; hover partner below.
pub const SWITCH_ON_TRACK: &str = "#5a5a5a";
pub const SWITCH_ON_TRACK_HOVER: &str = "#616161";

/// Standard pill-button metrics (`pill_button`): the one height / padding /
/// corner radius every pill-shaped button reads, including full-width
/// variants (e.g. the routines rail's "+ New routine" footer).
const PILL_BUTTON_HEIGHT: f32 = 36.0;
const PILL_BUTTON_PADDING_X: f32 = 18.0;
const PILL_BUTTON_RADIUS: f32 = 18.0;

/// Relay body measure (Messages A token): the one width both the relay
/// body's `max_w` and the 3-line clamp budget read.
const RELAY_BODY_W: f32 = 600.0;

/// Composer growth cap: the field auto-grows line by line (`auto_grow`)
/// up to this many wrapped lines, then scrolls inside the bar with the
/// caret kept in view. Six lines at the composer's 15px/1.5 type
/// (22.5px line) is a 135px field / 147px bar — tall enough for a pasted
/// paragraph, short enough (~18% of an 800px viewport) that the
/// transcript stays readable; the kit's plain-composer example grows to
/// 8 lines and its trailing-button one only 4.
const COMPOSER_MAX_LINES: usize = 6;
const COMPOSER_LINE_H: f32 = 22.5;
/// Single-line bar height (unchanged rest size) and the grown cap:
/// max lines of field plus the bar's 6px top/bottom padding.
const COMPOSER_BAR_MIN_H: f32 = 56.0;
const COMPOSER_BAR_MAX_H: f32 = COMPOSER_MAX_LINES as f32 * COMPOSER_LINE_H + 12.0;

/// User bubble (Claude-style): radius and max width (~70% of the 720
/// column).
const USER_BUBBLE_RADIUS: f32 = 18.0;
const USER_BUBBLE_MAX_W: f32 = 504.0;

/// (light, base) per avatar accent.
const ACCENTS: [(&str, &str); 6] = [
    ("#3ee6d2", "#14b8a6"), // teal
    ("#b79cff", "#8b5cf6"), // purple
    ("#ff9ed2", "#ec4899"), // pink
    ("#8fc2ff", "#3b82f6"), // blue
    ("#86efac", "#22c55e"), // green
    ("#ffb067", "#f97316"), // orange
];

fn body(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).lh(size * 1.5)
}

/// Enter: rise 8pt + fade + slight scale, on SETTLE.
fn enter_rise() -> Transition {
    Transition::offset(0.0, 8.0)
        .combined(Transition::opacity())
        .combined(Transition::scale(0.98))
        .springs(motion::pair::SETTLE)
}

/// Enter: grow from the composer corner (approval / secret cards), on MORPH.
fn enter_card() -> Transition {
    Transition::scale(0.96)
        .combined(Transition::offset(0.0, 14.0))
        .combined(Transition::opacity())
        .springs(motion::pair::MORPH)
}

/// Enter: quick SNAP slide+fade (tool rows, queue pills, notices).
fn enter_snap() -> Transition {
    Transition::offset(0.0, 6.0)
        .combined(Transition::opacity())
        .springs(motion::pair::SNAP)
}

// ---------------------------------------------------------------- model

/// One model entry from the daemon's `models` reply: id plus the effort
/// ladder the provider advertises for it (wire strings), reasoning support
/// and context window when reported. Plain string ids fold to defaults
/// with `has_metadata` false (the effort control then uses its built-in
/// fallback ladder for the id instead of trusting the empty fields).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ModelEntry {
    id: String,
    efforts: Vec<String>,
    reasoning: bool,
    context: Option<u64>,
    has_metadata: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Bot {
    id: String,
    preview: String,
    status: String,
    is_default: bool,
    accent: usize,
    shape: u8,
    /// Persona text from BotInfo (`agents_md`); empty in the demo seed until
    /// filled by the wot-admin agent's defaults. Used by Persona edit.
    agents_md: String,
    /// Saved-default model from BotInfo (`model_role_default`): the
    /// daemon's `model_or_fallback()` (saved `default_model`, else the
    /// built-in fallback), broadcast on every `list_bots`. Empty in the
    /// demo seed / old daemons. First source for the picker's effective
    /// default model (see `effective_default_model`).
    model_role_default: String,
}

#[derive(Clone, Debug)]
enum Item {
    Date(String),
    User {
        key: String,
        turn: String,
        text: String,
        /// Emoji the wot reacted with, in arrival order (no duplicates).
        reactions: Vec<String>,
    },
    Assistant {
        key: String,
        turn: String,
        text: String,
        /// Finished-run meta ("Worked N s") stamped on the run's last
        /// assistant item: live, from the real `turn_completed` event
        /// (M-B1); from a snapshot, from the turn's message timestamps
        /// (M-D1). `None` while streaming / when no ts pair is known.
        worked_s: Option<u64>,
        /// Incremental `has_long_token`/`has_mention_token` scan state
        /// (Perf-UI1): fed per appended delta, so the view never
        /// rescans the whole message per streamed token. `len` is the
        /// byte length of `text` it covers; a mismatch (items built
        /// directly, e.g. tests/demo literals) falls back to the full
        /// scan in `assistant_flags`.
        scan: AssistantScan,
    },
    /// A message another wot sent this wot. The daemon delivers it as a
    /// plain user turn whose text starts `From @<sender>: ` (daemon.rs
    /// `deliver`); there is no sender field on the event, so the fold
    /// parses that anchored prefix (see `parse_relay`).
    Relay {
        key: String,
        sender: String,
        text: String,
        /// Stored event ts (snapshot `Message.ts_ms`); `0` when unknown
        /// (live deltas carry no ts), so the divider omits its time word.
        ts_ms: i64,
    },
    Tool {
        key: String,
        call: String,
        label: String,
        /// Step/intent phrases cached at fold time (F5): computed once
        /// from `label`'s args when the call starts, so the view never
        /// re-parses the args JSON per step per rebuild. Empty in
        /// directly-built fixtures — the view then falls back to the
        /// derivation (identical strings).
        phrase: String,
        intent: String,
        ok: Option<bool>,
        output: String,
        guardian: Option<String>,
    },
    Notice {
        key: String,
        kind: String,
        title: String,
        detail: String,
    },
}

impl Item {
    fn key(&self) -> &str {
        match self {
            Item::Date(s) => s.as_str(),
            Item::User { key, .. }
            | Item::Assistant { key, .. }
            | Item::Relay { key, .. }
            | Item::Tool { key, .. }
            | Item::Notice { key, .. } => key.as_str(),
        }
    }
}

/// Incremental scan state for an assistant item's text (Perf-UI1).
/// Both flags are monotonic under append-only growth (a token can only
/// grow or terminate — its char count and its `@name` core never
/// shrink), so feeding each appended delta char-by-char exactly
/// reproduces `has_long_token`/`has_mention_token` over the whole
/// text in O(delta) total, including tokens spanning a delta boundary
/// (the in-flight token state carries over). Equivalence notes:
/// a token is a mention iff it starts with `@` and the rest contains
/// a char outside `.,!?;:` (exactly when `split_mention_word`'s
/// trimmed name is non-empty); long iff its char count exceeds 28
/// (count capped at 29).
#[derive(Clone, Debug, Default)]
struct AssistantScan {
    /// Byte length of the text this state covers.
    len: usize,
    long: bool,
    mention: bool,
    /// In-flight token state (reset on whitespace).
    tok_chars: u8,
    tok_at: bool,
    tok_name: bool,
}

impl AssistantScan {
    fn feed(&mut self, delta: &str) {
        self.len += delta.len();
        for ch in delta.chars() {
            if ch.is_whitespace() {
                self.tok_chars = 0;
                self.tok_at = false;
                self.tok_name = false;
                continue;
            }
            if self.tok_chars == 0 {
                self.tok_at = ch == '@';
            } else if self.tok_at && !matches!(ch, '.' | ',' | '!' | '?' | ';' | ':') {
                self.tok_name = true;
            }
            if self.tok_chars < 29 {
                self.tok_chars += 1;
            }
            if self.tok_chars > 28 {
                self.long = true;
            }
            if self.tok_at && self.tok_name {
                self.mention = true;
            }
        }
    }

    // Retained for the scan-equivalence tests: finished-message
    // rendering no longer gates on these flags (markdown chunking +
    // chips handle long tokens/mentions at render time).
    #[allow(dead_code)]
    fn flags(&self) -> (bool, bool) {
        (self.long, self.mention)
    }
}

fn scan_of(text: &str) -> AssistantScan {
    let mut scan = AssistantScan::default();
    scan.feed(text);
    scan
}

/// `(has_long_token, has_mention_token)` for an assistant item: the
/// cached scan when it covers exactly this text, else the full scan
/// (directly-built items whose `scan` was never fed).
#[allow(dead_code)] // exercised by scan tests; see `flags` note above
fn assistant_flags(text: &str, scan: &AssistantScan) -> (bool, bool) {
    if scan.len == text.len() {
        scan.flags()
    } else {
        (has_long_token(text), has_mention_token(text))
    }
}

/// Feed every assistant item's scan over its full text (snapshot /
/// demo-seed builds, where the text arrives whole rather than by
/// delta). One O(n) pass at build time; streaming appends stay
/// incremental afterwards.
fn fill_assistant_scans(items: &mut [Item]) {
    for item in items.iter_mut() {
        if let Item::Assistant { text, scan, .. } = item {
            *scan = scan_of(text);
        }
    }
}

#[derive(Clone, Debug)]
struct Approval {
    id: String,
    /// Tool call this approval gates (`PendingApproval.call`); empty for
    /// seeded/demo cards with no tool item. A pending-approval tool stays
    /// out of tool-activity groups (its card renders below the stream).
    call: String,
    tool: String,
    summary: String,
    /// Whether the daemon honors "For session" for this call (MCP management
    /// and secret-carrying calls: never). Absent on the wire (older daemon)
    /// reads as false — don't offer session trust we cannot verify. The demo
    /// card sets it true; its secondary label hides the button anyway.
    session_approvable: bool,
    /// Display-only pattern the daemon derived for "For session" (e.g.
    /// `cargo test`, a write's directory, `POST host`). Absent on the wire
    /// (older daemon / no pattern) reads as `None` — plain "For session".
    session_pattern: Option<String>,
    /// Screenshot-style labels for the seeded demo card; real approvals use the
    /// protocol's approve_once / approve_for_session / deny.
    primary: Option<String>,
    secondary: Option<String>,
}

#[derive(Clone, Debug)]
struct SecretReq {
    id: String,
    name: String,
    description: String,
    hosts: Vec<String>,
}

#[derive(Clone, Debug)]
struct QueuedMsg {
    id: String,
    text: String,
}

#[derive(Clone, Debug, Default)]
struct Session {
    id: String,
    bot: String,
    kind: Option<String>,
    /// The wot that opened this session by @-mention (daemon `peer`): a
    /// legacy peer session. New bot-to-bot deliveries land in the target's
    /// main session (`peer: None`), but an awaiting-approval peer is still
    /// opened from the bot row so its card can be answered.
    peer: Option<String>,
    title: Option<String>,
    status: String,
    seq: u64,
    /// Last activity, epoch ms: the daemon's `SessionSummary.updated_at_ms`
    /// (stamped on every appended event), folded in `apply_sessions`.
    /// Local sends/deltas bump it on the same wall-ms base (`now_ms` /
    /// event `ts_ms`), and the next relist reconciles via max, so a local
    /// bump never moves a chat backwards. 0 = unknown (older daemon/demo).
    updated_at_ms: i64,
    items: Vec<Item>,
    /// Fold indexes (Perf-UI1): user turn → item index, tool call →
    /// item index, first occurrence wins. Maintained at fold time
    /// (push sites + `rebuild_item_index` after a snapshot) so
    /// reaction/tool-finished/guardian deltas don't scan every item.
    /// A stale/missing entry self-heals via a break-on-hit scan in
    /// `user_item_idx`/`tool_item_idx`, so behaviour is identical for
    /// directly-built items. Indices stay valid because items are
    /// append-only between wholesale rebuilds (snapshot/rewound,
    /// which rebuild/clear the maps).
    turn_index: HashMap<String, usize>,
    tool_index: HashMap<String, usize>,
    /// Per-item revision counters, parallel to `items` (F1): bumped at
    /// the fold sites that mutate an item in place (reaction, text
    /// delta, tool finish/guardian, worked stamp, local edit), so a
    /// transcript row's memo version moves exactly when its inputs do.
    /// Reads past its end are 0; wholesale rebuilds clear it and bump
    /// `items_gen` instead. Maintained at fold sites only — direct
    /// `items.push` sites need no entry.
    revs: Vec<u64>,
    /// Wholesale item-rebuild generation (snapshot replace, rewind,
    /// retained-cap eviction): mixed into every row memo version so a
    /// rebuilt item with the same key/rev can never reuse a stale
    /// memoized subtree.
    items_gen: u64,
    /// Poll-precomputed transcript tool derivations (F5): window tool
    /// ranges, executing index, latest-run start and face expr —
    /// rebuilt in `ensure_transcript_tool_cache` when its fingerprint
    /// over the window moves, read read-only by the view.
    tool_cache: Option<ToolCache>,
    /// Bumped on every tool-cache recompute (session-local; tests prove
    /// repeated views/polls without a fingerprint change are free).
    tool_cache_gen: u64,
    /// Client transcript window: index into `items` of the first row
    /// the view builds. `apply_snapshot` snaps it to the last user
    /// boundary at/before `len − TRANSCRIPT_WINDOW_ITEMS` (0 = full),
    /// so a long chat builds only the tail; `expand_earlier` walks it
    /// backwards in steps. Payload/parse are unchanged — the full
    /// `items` vec stays in memory, only rendering is windowed.
    visible_from: usize,
    approvals: Vec<Approval>,
    secrets: Vec<SecretReq>,
    queue: Vec<QueuedMsg>,
    paused_reason: Option<String>,
    streaming_turn: Option<String>,
    /// Poll-clock time the current run started (stamped on the running
    /// transition in `poll`); drives the thinking-row elapsed (M-B3)
    /// and the finished "Worked N s" meta (M-B1). Cleared when the run
    /// ends (completed / failed / stopped).
    run_started_t: Option<f64>,
    /// Bumped on every live run → idle transition (turn completed /
    /// failed, demo reply). Keys the face's one-shot settle burst, so
    /// each finished run replays it once; 0 = never settled live
    /// (snapshots land at rest with no burst).
    settle_gen: u32,
    /// Assistant item key → message ts (ms since epoch): from the
    /// snapshot's `Message.ts_ms`, or stamped at the real live
    /// `turn_completed` arrival. Drives the action-row relative time;
    /// absent keys omit the time word.
    msg_ts: HashMap<String, i64>,
    /// Cumulative provider spend: snapshot `spend` at subscribe, then
    /// every live `usage` delta added on.
    spend_in: u64,
    spend_out: u64,
    spend_cached: u64,
    /// A snapshot spend or live `usage` delta has reported numbers
    /// (demo/never-reported sessions render `— not reported`).
    spend_seen: bool,
    /// The daemon/core usage record (snapshot `usage`), kept live by
    /// deltas: run tokens reset per run, counters per tool start,
    /// compaction savings per `compacted`, context = last prompt size.
    usage: Option<SessionUsageData>,
    /// Item history was dropped locally by `enforce_retained_item_caps`
    /// (non-current idle sessions only). Approvals/secrets/queue/status
    /// are untouched, so sidebar badges keep working; reopening the
    /// session re-subscribes (`since_seq: null`) to refetch the full
    /// snapshot. Cleared when a snapshot rebuilds the items.
    items_evicted: bool,
}

impl Session {
    /// Rebuild both fold indexes from `items` (first occurrence wins,
    /// matching a break-on-hit forward scan).
    fn rebuild_item_index(&mut self) {
        self.turn_index.clear();
        self.tool_index.clear();
        for (i, item) in self.items.iter().enumerate() {
            match item {
                Item::User { turn, .. } => {
                    self.turn_index.entry(turn.clone()).or_insert(i);
                }
                Item::Tool { call, .. } => {
                    self.tool_index.entry(call.clone()).or_insert(i);
                }
                _ => {}
            }
        }
    }

    /// Index of the user item for `turn`: the fold index when it still
    /// points at a matching item, else a break-on-hit scan that
    /// self-heals the index.
    fn user_item_idx(&mut self, turn: &str) -> Option<usize> {
        if let Some(&i) = self.turn_index.get(turn) {
            if matches!(&self.items.get(i), Some(Item::User { turn: t, .. }) if t == turn) {
                return Some(i);
            }
        }
        let found = self
            .items
            .iter()
            .position(|it| matches!(it, Item::User { turn: t, .. } if t == turn));
        if let Some(i) = found {
            self.turn_index.insert(turn.to_string(), i);
        }
        found
    }

    /// Index of the tool item for `call`: same index-then-scan rule
    /// as `user_item_idx`.
    fn tool_item_idx(&mut self, call: &str) -> Option<usize> {
        if let Some(&i) = self.tool_index.get(call) {
            if matches!(&self.items.get(i), Some(Item::Tool { call: c, .. }) if c == call) {
                return Some(i);
            }
        }
        let found = self
            .items
            .iter()
            .position(|it| matches!(it, Item::Tool { call: c, .. } if c == call));
        if let Some(i) = found {
            self.tool_index.insert(call.to_string(), i);
        }
        found
    }

    /// Memo revision of item `idx` (0 when never bumped / out of range).
    fn rev_at(&self, idx: usize) -> u64 {
        self.revs.get(idx).copied().unwrap_or(0)
    }

    /// Bump item `idx`'s revision, extending the parallel vec with
    /// zeros when a fold site first touches a directly-built item.
    fn bump_rev(&mut self, idx: usize) {
        if idx >= self.revs.len() {
            self.revs.resize(idx + 1, 0);
        }
        self.revs[idx] = self.revs[idx].wrapping_add(1);
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Sel {
    Draft,
    Session(String),
}

/// Full-product pages (web-UI parity): the chat column is swapped for a dedicated
/// page; navigation lives in the sidebar. `Chat` is the conversation view.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Chat,
    Memory,
    Skills,
    Mcp,
    Jobs,
    Secrets,
    Settings,
}

/// `/models` picker step: pick a model first, then its thinking
/// effort; picking an effort closes the picker (see
/// `select_draft_model` / `select_draft_effort`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum ModelPickerStep {
    #[default]
    Models,
    Thinking,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Chat => "Chat",
            Page::Memory => "Memory",
            Page::Skills => "Skills",
            Page::Mcp => "MCP Servers",
            Page::Jobs => "Jobs & Runs",
            Page::Secrets => "Secrets",
            Page::Settings => "Settings",
        }
    }
}

/// Precomputed sidebar activity for one wot (MED 5): computed in
/// `ensure_bot_activity` (poll time) from that wot's sessions, so
/// `bot_row` never re-scans every session/item per bot per view.
#[derive(Clone)]
struct BotPrecomp {
    activity: Option<(BotActivity, Option<String>)>,
    expr: Expr,
    settle_gen: u32,
}

/// Precomputed transcript tool derivations for one session (F5):
/// built in `ensure_transcript_tool_cache` (poll time) from the
/// rendered window, so the view's tool rows are read-only lookups
/// instead of per-group/per-step rescans and range rebuilds.
/// Absolute indices (window-relative where the name says so).
#[derive(Clone, Debug)]
struct ToolCache {
    /// Fingerprint of everything the derivations read (window items'
    /// kind/rev/ok/call, approvals, status, paused, streaming).
    fp: u64,
    /// Call ids with a pending approval card (excluded from groups).
    approval_calls: HashSet<String>,
    /// Absolute range start → `(start, end)` for each tool group.
    ranges_by_start: HashMap<usize, (usize, usize)>,
    /// Oldest unfinished tool of the latest run while running.
    executing: Option<usize>,
    /// First assistant/tool item of the latest run.
    latest_run_abs: Option<usize>,
    /// `session_expr` for the session (face expression).
    expr: Expr,
}

struct State {
    bots: Vec<Bot>,
    /// Roster index by bot id (rebuilt in `apply_bots`): replaces the
    /// per-chat `bots.iter().position(...)` scan in the sidebar.
    bot_index: HashMap<String, usize>,
    /// Bumped in `apply_bots` whenever the roster actually changes
    /// (F1): mixed into transcript-row memo versions, since mention
    /// chips / relay faces read bot identity, accent and shape.
    roster_gen: u64,
    /// Per-wot sidebar activity, precomputed in poll (see `BotPrecomp`).
    bot_activity_map: HashMap<String, BotPrecomp>,
    /// Bumped on every `ensure_bot_activity` recompute (fingerprint change
    /// only — folds/lists/local status mutations, never per view).
    bot_activity_gen: u64,
    bot_activity_fp: u64,
    /// Composer popup model cache (LOW 10/11), computed once per poll in
    /// `ensure_popup_cache` and read by `popup_open` (which otherwise
    /// recomputed bot forms/prettify + slash skills on every call).
    popup_cache_key: u64,
    popup_cache: Option<PopupOpen>,
    /// Models the daemon has told us about (folded from a `models` reply;
    /// see `apply_message`), with each model's advertised effort ladder.
    /// Empty until a `list_models` reply lands; the Settings model pill and
    /// effort control fall back to built-in knowledge while it is empty.
    pub models: Vec<ModelEntry>,
    /// A `list_models` request is in flight (or already answered with a
    /// non-empty list): don't re-ask. An empty/error reply (or a failed
    /// send) clears it so the next panel/Basics open retries.
    pub models_requested: bool,
    /// OpenCode Go usage (`Op::GetGoUsage` reply, folded in the
    /// `go_usage` arm): last successful windows + fetch stamp, the
    /// last error kind/message (windows stay as the stale value), and
    /// the in-flight/ever-fetched flags for the panel's
    /// `Checking…` → stale → fresh states.
    go_windows: Vec<GoWindowData>,
    go_fetched_at_ms: i64,
    go_error: Option<String>,
    go_error_message: Option<String>,
    go_loading: bool,
    go_fetched_once: bool,
    sessions: Vec<Session>,
    /// Sidebar Chats order (session ids): `kind = chat` sessions filtered
    /// by the sidebar search text, most-recently-active first. Recomputed
    /// by `refresh_chat_order` in poll (the build closures of the virtual
    /// row list receive `&State` and cannot capture view locals, so the
    /// order lives here); `chat_order_gen` bumps only when the recomputed
    /// order differs, as the list's `virtual_rows_version`.
    chat_order: Vec<String>,
    chat_order_gen: u64,
    /// Chat-order cache key (F6): a fingerprint over the chat-relevant
    /// session fields (id/kind/title/updated_at_ms) plus the lowered
    /// sidebar query. `refresh_chat_order` skips the collect+sort when
    /// the key is unchanged; the fingerprint (not a hand-bumped counter)
    /// keeps direct field writes (tests, local recency bumps) correct.
    chat_order_fp: u64,
    chat_order_seen: bool,
    chat_order_query: String,
    /// Lowered sidebar-search text, recomputed only when the raw text
    /// changes (F11); read by `refresh_chat_order` and the sidebar view.
    search_lowered: String,
    search_lowered_for: String,
    /// Raw-reply fingerprints for `apply_bots`/`apply_sessions` (F6):
    /// an identical 3s relist hashes equal and skips the rebuild work.
    /// Reset on (re)connect and wipe so resubscription always re-runs.
    bots_reply_fp: u64,
    bots_reply_seen: bool,
    sessions_reply_fp: u64,
    sessions_reply_seen: bool,
    /// Bumped on every folded `models` reply (F10): keys the Settings
    /// model-options cache.
    models_gen: u64,
    selected_bot: String,
    draft_bot: String,
    /// This draft was opened by clicking a wot row that has no
    /// persistent (kind-less) session yet: its first send creates
    /// that main session via `CreateSession` + `SendMessage` instead
    /// of a quick chat, so clicking the wot again later reopens the
    /// same persistent chat. Set only by `open_bot`'s draft fallback;
    /// `new_chat`/session opens clear it.
    draft_persistent: bool,
    sel: Sel,
    draft: TextEdit,
    /// Composer popup (@mention / slash): arrow-chosen flat row index;
    /// `None` until arrows move, so plain Enter still sends.
    popup_sel: Option<usize>,
    /// Dismiss key (`"m:<query>"` / `"c:<query>"`) for the Esc-closed
    /// composer popup; a changed query reopens it.
    popup_dismissed: Option<String>,
    /// Centre-bot menu search: the query edit (focused while the menu
    /// is open so typing searches at once) and the keyboard selection
    /// (index into the filtered bot list; `None` until arrows move).
    /// Both reset on every menu close (`close_centre_menu`).
    centre_query: TextEdit,
    centre_sel: Option<usize>,
    /// One-shot model chosen in the `/models` picker; attached as
    /// `TurnOptions.models` to the next send only, then cleared.
    draft_model: Option<String>,
    /// `/models` panel search: the query edit (focused while the panel
    /// is open so typing filters at once) and the keyboard highlight
    /// (index into the filtered rows; `None` until arrows move, then
    /// wrapping). Both reset on every panel close (`close_panels`).
    model_query: TextEdit,
    model_sel: Option<usize>,
    /// Current `/models` picker step (Models list, then Thinking for
    /// the picked model). Reused `model_sel` indexes the filtered
    /// model rows in step 1 and the thinking options in step 2.
    /// Reset to `Models` on every panel open/close
    /// (`reset_model_search`).
    model_step: ModelPickerStep,
    /// One-shot thinking effort (wire string) chosen in the `/models`
    /// panel; attached as `TurnOptions.effort` to the next send only,
    /// then cleared. `None` = Auto, represented by absence on the wire
    /// (the daemon maps Auto to the saved default effort).
    draft_effort: Option<String>,
    /// `/undo` / Up-arrow recall walk: `Some(back)` = how many user
    /// messages back from the most recent (0 = last). Reset on send,
    /// session switch, and any typed text.
    recall_back: Option<usize>,
    edit_draft: TextEdit,
    editing: Option<String>, // item key being edited (current session)
    conn_label: String,
    /// Server version from the daemon `Hello` (empty while offline);
    /// shown in the profile-row daemon status sublabel.
    daemon_version: String,
    /// Manual-reconnect signal for the io thread (SB-B1): the profile
    /// row's tiny Retry press sets it and `io_loop`'s backoff sleeps wake early.
    reconnect: Arc<AtomicBool>,
    /// Chat-row delete confirm arm (SB-B2): the session id whose delete
    /// slot is armed to "Sure?" after a first press; `None` = no arm.
    confirm_delete: Option<String>,
    /// Deferred chat deletes (SB-C2): session id → poll-clock deadline.
    /// A confirmed delete hides the row locally at once and parks the id
    /// here; the real `delete_chat` op goes out only when `poll` flushes
    /// the entry at its deadline. Undo removes the entry and no op is
    /// ever sent. The session stays in `sessions` while pending so Undo
    /// restores the exact row.
    pending_delete_chats: HashMap<String, f64>,
    connected: bool,
    demo: bool,
    error_note: String,
    /// Poll-clock stamp of when `error_note` was set: the chat banner
    /// is transient (retired by `poll` after `ERROR_NOTE_TTL`, and
    /// cleared on send/session switch) instead of sticking forever.
    error_note_at: f64,
    inbox: Arc<Mutex<VecDeque<serde_json::Value>>>,
    writer: Arc<Mutex<Option<UnixStream>>>,
    req_seq: u64,
    pending: HashMap<String, (String, String)>, // req_id -> (kind, arg)
    /// First message stashed while a persistent-session create is in
    /// flight (`create_persistent` pending kind): sent via
    /// `SendMessage` when the `SessionCreated` reply lands.
    pending_persistent_send: Option<(String, serde_json::Value)>,
    subscribed: HashSet<String>,
    /// Secret input drafts, parallel to the current session's `secrets` order is NOT
    /// guaranteed—keyed by request id; the parallel-vec index is resolved in the view.
    secret_drafts: Vec<(String, TextEdit)>,
    /// Parsed-markdown cache (Perf-UI1): `(item key, text len, text
    /// hash)` → parsed blocks+spans, shared across rebuilds so the
    /// view doesn't re-parse every assistant message per token.
    /// Interior mutability because `view` takes `&State`. Bounded:
    /// cleared wholesale once it would exceed 512 entries.
    md_cache: Mutex<HashMap<markdown::MdKey, Arc<markdown::ParsedMd>>>,
    expanded: HashSet<String>,
    /// Send scroll anchor: `Some((prev_last_user_key, bound_session_id,
    /// armed_at_clock))` after a send, until the new user row exists and
    /// is scrolled to the top of the transcript (see
    /// `send_anchor_target`). Bound to the session the send happened in,
    /// captured from `cur()` at arm time (`None` for a live draft whose
    /// session does not exist yet), so a switch before the fold lands
    /// can never consume it against the wrong transcript.
    send_anchor: Option<(Option<String>, Option<String>, f64)>,
    /// Measured relay-body widths (relay item key → laid-out width in
    /// window points), fed by the relay body's `on_layout_tx` (M-D2).
    /// The 3-line clamp budgets against the measured width once
    /// reported; before the first report it falls back to
    /// `RELAY_BODY_W`.
    relay_widths: HashMap<String, f32>,
    /// Measured `messages` viewport height in window points, fed by the
    /// messages column's layout report (M-E1); `None` until its first
    /// layout. Sizes the trailing bottom spacer (see
    /// `bottom_spacer_height`) and arms its stick-bottom stop guard.
    messages_viewport_h: Option<f32>,
    /// Session whose transcript scroller was last laid out (`None` on the
    /// empty-draft column); a change means the scroller remounted for a
    /// new session, so its layout report re-lands at the latest message
    /// (see `messages_viewport_layout`).
    messages_scroller_session: Option<String>,
    /// Bottom-spacer deflation (M-E1 follow-up): the viewport-tall trailing
    /// spacer that lets a send anchor land the newest user row at the top
    /// also lets manual scrolling travel a full viewport into blank space
    /// below the last message. Once the reader crosses the real content
    /// bottom downward (see `on_messages_tail_gap`) the spacer collapses
    /// to height 0 (it stays mounted so its key/guard still resolve) until
    /// the next send arms its anchor or the session changes.
    spacer_deflated: bool,
    /// Last `far` report from the transcript scroller's tail-gap observer
    /// (`on_scroll_tail_gap_if`, margin = the full spacer height): the
    /// deflate trigger is its true→false crossing. `None` until the first
    /// report (and reset on session change, whose remount re-reports).
    tail_far_prev: Option<bool>,
    /// Jump-to-latest button press, set by its `on_press` and consumed
    /// by the next `poll` (which deflates the spacer and glides to the
    /// bottom; see the consume site there).
    jump_latest_pending: bool,
    /// Jump-to-latest button visibility, recomputed by `poll` from
    /// the scroll-pos cell + `tail_far_prev` (see the compute site
    /// there) and read by the view. Stored (rather than read from the
    /// cell in the view) so poll can flag `changed` on a flip — the
    /// cell mutates outside state tracking, so nothing else rebuilds
    /// the view when the reader scrolls up or lands at the bottom.
    jump_latest_visible: bool,
    /// Auto-expand latch for the transcript window: set when a
    /// manual scroll-to-top auto-expands (`maybe_auto_expand_earlier`),
    /// cleared once the reported offset leaves the near-top band (or
    /// the session changes). Stops successive polls expanding step
    /// after step before the anchor glide's programmatic reports land.
    earlier_auto_latched: bool,
    /// Last reported transcript scroll position (offset/max/source),
    /// fed by its `on_scroll_offset` observer (the only scroller
    /// observer that cannot touch state, hence the shared cell). The
    /// `source` lets the deflate triggers tell a programmatic anchor
    /// glide (whose own crossing must not deflate — it would collapse
    /// the spacer mid-landing) from manual wheel/touch scrolling
    /// (`Direct`/`Momentum`); the offset/max let the view tell "at the
    /// guard landing" from "scrolled above it" for the jump-to-latest
    /// button, which `tail_far_prev` alone cannot (it reports far at
    /// the pinned landing too: end−offset there is spacer + 16 > the
    /// margin).
    scroll_pos: Arc<Mutex<rune::ScrollPos>>,
    /// Tail-follow latch: the reader was at the bottom (guard landing or
    /// deflated max) and has not manually scrolled away since. The Rune
    /// stop guard is one-shot — it releases `stick_bottom` at the first
    /// landing — so while the spacer is inflated a follower's offset
    /// freezes at the old guard landing as streamed growth moves the
    /// real bottom away (`scroll_at_bottom` alone then reads false at
    /// turn end). This latch is the memory the guard lacks: set on a
    /// fresh pinned mount, on a manual landing at the bottom and on the
    /// deflate crossings; cleared by manual scroll away (see `poll`)
    /// and by a send-anchor landing (`try_send_anchor`). At turn end a
    /// set latch lands the view at the true bottom in that same frame
    /// (see the consume site in `poll`), instead of leaving the spacer
    /// inflated for the reader's next wheel notch to cross, deflate
    /// and clamp them to a stale bottom.
    follow_tail: bool,
    /// Session whose turn just finished (`assistant_message_done` /
    /// `turn_completed` / `turn_failed`, or the demo reply in `poll`),
    /// awaiting `poll`'s consume site: if that session is current and
    /// `follow_tail` holds, `poll` deflates the spacer and lands at
    /// the true bottom then, so the post-message state is already
    /// locked instead of snapping on the next manual scroll.
    turn_end_pending_for: Option<String>,
    search_open: bool,
    search: TextEdit,
    suppress_edit: Option<(String, String)>, // (turn, text) of a locally-applied edit
    last_list_t: f64,
    clock_t: f64,
    demo_reply: Option<(f64, String)>,
    demo_turn: u64,
    demo_reply_idx: usize,
    page: Page,
    last_page: Page,
    last_page_bot: String,
    settings: settings_page::SettingsState,
    library: library::LibraryState,
    mcp: mcp_page::McpState,
    jobs: jobs_page::JobsState,
    secrets_admin: secrets_page::SecretsState,
    wot_admin: wot_admin::WotAdminState,
}

impl State {
    fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }
    fn session_mut(&mut self, id: &str) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }
    fn cur(&self) -> Option<&Session> {
        match &self.sel {
            Sel::Session(id) => self.session(id),
            Sel::Draft => None,
        }
    }
    fn cur_mut(&mut self) -> Option<&mut Session> {
        match &self.sel {
            Sel::Session(id) => {
                let id = id.clone();
                self.session_mut(&id)
            }
            Sel::Draft => None,
        }
    }
    fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|b| b.id == id)
    }
    /// Roster index for `id` from the cached index (0 when unknown).
    fn bot_idx(&self, id: &str) -> usize {
        self.bot_index.get(id).copied().unwrap_or(0)
    }
    fn default_bot(&self) -> String {
        self.bots
            .iter()
            .find(|b| b.is_default)
            .map(|b| b.id.clone())
            .unwrap_or_else(|| {
                self.bots
                    .first()
                    .map(|b| b.id.clone())
                    .unwrap_or_else(|| "default".into())
            })
    }
    fn display_bot(&self) -> String {
        match &self.sel {
            Sel::Session(_) => self
                .cur()
                .map(|s| s.bot.clone())
                .unwrap_or_else(|| self.selected_bot.clone()),
            Sel::Draft => self.draft_bot.clone(),
        }
    }
    fn next_req(&mut self) -> String {
        self.req_seq += 1;
        format!("r{}-{}", self.req_seq, nanos())
    }
    /// Parsed markdown for `(item_key, text)`, reusing the `State`
    /// cache on a key+len+hash hit and parsing once on a miss
    /// (Perf-UI1). Eviction is wholesale at >512 entries.
    fn md_parsed(&self, item_key: &str, text: &str) -> Arc<markdown::ParsedMd> {
        let key = markdown::md_key(item_key, text);
        if let Ok(guard) = self.md_cache.lock() {
            if let Some(hit) = guard.get(&key) {
                return hit.clone();
            }
        }
        let parsed: Arc<markdown::ParsedMd> = Arc::new(markdown::ParsedMd::parse(text));
        if let Ok(mut guard) = self.md_cache.lock() {
            if guard.len() >= 512 {
                guard.clear();
            }
            guard.insert(key, parsed.clone());
        }
        parsed
    }
}

/// Stamp `at_ms` (epoch ms, the `SessionSummary.updated_at_ms` base) as
/// a session's last activity, never moving it backwards.
fn bump_session_activity(ses: &mut Session, at_ms: i64) {
    if at_ms > ses.updated_at_ms {
        ses.updated_at_ms = at_ms;
    }
}

/// Order sidebar chats most-recently-active first. Ties (including the
/// all-zero stamps of an older daemon/demo seed) fall back to id
/// descending, mirroring the daemon store's
/// `ORDER BY updated_ms DESC, id DESC` so local and relisted order agree.
fn sort_chats_by_recency(chats: &mut Vec<&Session>) {
    chats.sort_by(|a, b| {
        b.updated_at_ms
            .cmp(&a.updated_at_ms)
            .then_with(|| b.id.cmp(&a.id))
    });
}

/// Recompute the sidebar Chats order (`State::chat_order`): chats only,
/// filtered by the sidebar search text, most-recently-active first.
/// Runs in poll after the folds (and after the deferred-delete flush),
/// so session/search changes made by handlers or folds land here even
/// when nothing else flagged the frame changed. Bumps
/// `chat_order_gen` — the virtual list's `virtual_rows_version` — only
/// when the resulting order actually changed; a same-order refresh
/// (e.g. a title edit, or search text that narrows to the same set)
/// leaves the version alone so layout skips the key scan. Returns
/// whether the order changed.
/// Refresh the cached lowered sidebar-search text when the raw text
/// changed (F11); a steady query costs one string compare per poll.
fn ensure_search_lowered(s: &mut State) {
    if s.search_lowered_for != s.search.text {
        s.search_lowered_for = s.search.text.clone();
        s.search_lowered = s.search.text.trim().to_lowercase();
    }
}

/// The sidebar query, lowered: the poll-maintained cache when it is
/// current, else a local lowering (a view rendered before any poll).
fn sidebar_query(s: &State) -> String {
    if s.search_lowered_for == s.search.text {
        s.search_lowered.clone()
    } else {
        s.search.text.trim().to_lowercase()
    }
}

/// Fingerprint of everything the chat order can depend on (F6): per
/// session id/kind/title + recency stamp. Titles are short; hashing
/// them is far cheaper than the collect+sort this key gates.
fn chat_order_fingerprint(s: &State) -> u64 {
    let mut h: u64 = 0xa076_1d64_78bd_642f;
    h = fnv_mix(h, s.sessions.len() as u64);
    for ses in &s.sessions {
        h = fnv_str(h, &ses.id);
        h = fnv_mix(h, (ses.kind.as_deref() == Some("chat")) as u64);
        h = fnv_mix(h, ses.updated_at_ms as u64);
        match &ses.title {
            Some(t) => h = fnv_str(h, t),
            None => h = fnv_mix(h, 0),
        }
    }
    h
}

#[cfg(test)]
static CHAT_ORDER_RECOMPUTES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
static BOTS_APPLY_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
static SESSIONS_APPLY_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn refresh_chat_order(s: &mut State) -> bool {
    ensure_search_lowered(s);
    // Cache hit (F6): same sessions fingerprint + same lowered query
    // as last time — the collect+sort below would produce the same
    // order, so skip it (and keep `chat_order_gen` put).
    let fp = chat_order_fingerprint(s);
    if s.chat_order_seen && fp == s.chat_order_fp && s.chat_order_query == s.search_lowered {
        return false;
    }
    #[cfg(test)]
    CHAT_ORDER_RECOMPUTES.fetch_add(1, Ordering::Relaxed);
    let q = s.search_lowered.clone();
    let mut chats: Vec<&Session> = s
        .sessions
        .iter()
        .filter(|x| x.kind.as_deref() == Some("chat"))
        .filter(|x| q.is_empty() || x.title.as_deref().unwrap_or("").to_lowercase().contains(&q))
        .collect();
    sort_chats_by_recency(&mut chats);
    s.chat_order_fp = fp;
    s.chat_order_seen = true;
    s.chat_order_query = q;
    let unchanged = chats.len() == s.chat_order.len()
        && chats
            .iter()
            .zip(&s.chat_order)
            .all(|(chat, id)| chat.id == *id);
    if unchanged {
        return false;
    }
    let order: Vec<String> = chats.iter().map(|chat| chat.id.clone()).collect();
    s.chat_order = order;
    s.chat_order_gen = s.chat_order_gen.wrapping_add(1);
    true
}

fn now_ms() -> i64 {
    (nanos() / 1_000_000) as i64
}

fn nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn uid() -> String {
    format!("k{}", nanos())
}

// ---------------------------------------------------------------- appearance

fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn prettify(id: &str) -> String {
    id.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut ch = w.chars();
            match ch.next() {
                Some(f) => f.to_uppercase().collect::<String>() + ch.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `(user name, initials)` from `$USER`, computed once per process
/// (Perf-UI1): the sidebar footer previously re-read the env and
/// re-derived the initials on every rebuild.
fn cached_user_identity() -> (String, String) {
    static IDENTITY: OnceLock<(String, String)> = OnceLock::new();
    let (name, _) = IDENTITY.get_or_init(|| {
        let name = std::env::var("USER")
            .ok()
            .filter(|x| !x.is_empty())
            .unwrap_or_else(|| "wot user".into());
        let initials: String = name
            .split([' ', '_', '-'])
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase();
        (
            name,
            if initials.is_empty() {
                "W".into()
            } else {
                initials
            },
        )
    });
    (name.clone(), IDENTITY.get().expect("init above").1.clone())
}

/// Curated look for the screenshot bots; everything else is a deterministic hash
/// (accent + shape), so a new wot always gets a stable face.
fn appearance(id: &str) -> (usize, u8) {
    let curated: &[(&str, usize, u8)] = &[
        ("launch", 0, 0),  // circle / teal
        ("data", 1, 1),    // squircle / purple
        ("media", 2, 2),   // blob / pink
        ("design", 3, 3),  // sparkle / blue
        ("copy", 4, 2),    // blob / green
        ("expense", 5, 4), // capsule / orange
    ];
    for (needle, accent, shape) in curated {
        if id.contains(needle) {
            return (*accent, *shape);
        }
    }
    let h = hash_str(id);
    ((h % 6) as usize, ((h >> 3) % 6) as u8)
}

/// Per-bot blob corner radii (fractions of size), hashed from the bot id so every
/// new wot gets a stable, distinct blob.
fn blob_corners(seed: &str, size: f32) -> [f32; 4] {
    let h = hash_str(seed);
    let mut out = [0.0f32; 4];
    for (i, v) in out.iter_mut().enumerate() {
        let bits = ((h >> (i * 8)) & 0xff) as f32 / 255.0; // 0..1
        *v = size * (0.34 + bits * 0.30);
    }
    out
}

/// Transcript top fade width in points (scroll edge mask under the header).
const TRANSCRIPT_TOP_FADE: f32 = 72.0;

static BLINK_BEATS: [Beat; 5] = [
    Beat::new(0.0).scale(1.0),
    Beat::new(3.55).scale(1.0),
    Beat::new(3.68).scale(0.15).easing(Easing::EASE_OUT),
    Beat::new(3.82).scale(1.0).easing(Easing::EASE_OUT),
    Beat::new(3.9).scale(1.0),
];

/// Command focus blink: the squinted eyes blink on a quicker ~1.5 s beat.
static FOCUS_BLINK_BEATS: [Beat; 5] = [
    Beat::new(0.0).scale(1.0),
    Beat::new(1.2).scale(1.0),
    Beat::new(1.3).scale(0.2).easing(Easing::EASE_OUT),
    Beat::new(1.4).scale(1.0).easing(Easing::EASE_OUT),
    Beat::new(1.5).scale(1.0),
];

fn focus_blink_anim(delay: f64) -> Sequence {
    Sequence::new(&FOCUS_BLINK_BEATS)
        .delay(delay)
        .fps(10.0)
        .repeating()
}

fn blink_anim(delay: f64) -> Sequence {
    // Uniform-scale squint: 1 -> 0.15 -> 1, repeating every ~3.9s, staggered per bot.
    // Perf-UI1: paced at fps 10 (was 30) and only mounted on animated
    // faces (see `avatar_animated`) — at fps 30 every face in the
    // roster, chips included, kept the idle app waking every 33ms.
    Sequence::new(&BLINK_BEATS)
        .delay(delay)
        .fps(10.0)
        .repeating()
}

/// Whether a face carries the perpetual loops (breathe + blink).
/// Perf-UI1: only the large (28px) sidebar/chat faces, and only while
/// the wot is actually working (`running` or a non-idle expression).
/// Small/chip/mention/relay/header faces and idle roster rows are
/// plain static faces — identical shape/eyes, no loops — so an idle
/// app can sleep instead of waking at 30fps forever.
fn avatar_animated(size: f32, running: bool, expr: Expr) -> bool {
    size >= 28.0 && (running || expr != Expr::Idle)
}

/// A bot face: one filled shape + two pill eyes (the identity constant).
/// Breathing (`looping` scale) + blinking eyes make the roster feel alive
/// — on animated faces only (`avatar_animated`); this plain face is
/// static. Every chip, header and empty state uses this; only the
/// sidebar row and the chat's latest face act out an `Expr`.
fn avatar(bot: &Bot, size: f32, idx: usize, running: bool) -> El {
    avatar_with(bot, size, idx, running, Expr::Idle, 0)
}

/// `avatar` plus an expression: the eyes take the expression's pose
/// (riding `.motion(SNAP)`, so a change of activity morphs) and a small
/// drawn prop sits on the face's top-right corner (`avatar_prop`).
/// Memory work adds a pulsing halo ring behind the face (`avatar_halo`);
/// a focused command shortens the blink cadence. `settle` > 0 on an Idle
/// face mounts the one-shot settle burst for that finished run
/// (`avatar_settle`, keyed by the generation so each run replays once).
fn avatar_with(bot: &Bot, size: f32, idx: usize, running: bool, expr: Expr, settle: u32) -> El {
    let (light, base) = ACCENTS[bot.accent % ACCENTS.len()];
    let animate = avatar_animated(size, running, expr);
    let breathe =
        LoopSpec::scale(3.2 + (idx % 3) as f64 * 0.4, idx as f64 * 0.37, 0.99, 1.015).fps(30.0);
    let blink_delay = (idx as f64 * 0.53) % 2.4;
    let blink = if expr == Expr::Command {
        focus_blink_anim(blink_delay % 1.2)
    } else {
        blink_anim(blink_delay)
    };
    let grad = |e: El| e.gradient(c(light), c(base));
    let shape_el = match bot.shape {
        0 => grad(
            el().key("face")
                .absolute(0.0, 0.0)
                .size(size, size)
                .radius(size / 2.0),
        ),
        1 => grad(
            el().key("face")
                .absolute(0.0, 0.0)
                .size(size, size)
                .radius(size * 0.26)
                .rotate(-0.21),
        ),
        3 => {
            // Sparkle: a rotated square over an upright one (starburst blob).
            let big = size * 0.68;
            let small = size * 0.52;
            grad(
                el().key("face")
                    .absolute((size - big) / 2.0, (size - big) / 2.0)
                    .size(big, big)
                    .radius(size * 0.12)
                    .rotate(std::f32::consts::FRAC_PI_4),
            )
            .child(
                el().key("face-core")
                    .absolute(
                        (size - small) / 2.0 - (size - big) / 2.0,
                        (size - small) / 2.0 - (size - big) / 2.0,
                    )
                    .size(small, small)
                    .radius(size * 0.14)
                    .fill(c(base)),
            )
        }
        4 => {
            let w = size * 0.38;
            let h = size * 0.78;
            grad(
                el().key("face")
                    .absolute((size - w) / 2.0, (size - h) / 2.0)
                    .size(w, h)
                    .radius(w / 2.0)
                    .rotate(-0.10),
            )
        }
        5 => {
            let s = size * 0.62;
            grad(
                el().key("face")
                    .absolute((size - s) / 2.0, (size - s) / 2.0)
                    .size(s, s)
                    .radius(size * 0.08)
                    .rotate(std::f32::consts::FRAC_PI_4),
            )
        }
        _ => grad(
            el().key("face")
                .absolute(0.0, 0.0)
                .size(size, size)
                .corners(blob_corners(&bot.id, size))
                .rotate(0.05),
        ),
    };
    let narrow = matches!(bot.shape, 3 | 4);
    let eye_w = size * if narrow { 0.075 } else { 0.092 };
    let eye_h = size * if narrow { 0.20 } else { 0.23 };
    let cy = size * 0.49;
    let spread = size * if narrow { 0.075 } else { 0.10 };
    let cx = size * 0.5;
    let eye = |i: usize, ex: f32| {
        let (sx, sy, ox, oy) = eye_pose(expr, running, i, size / 28.0);
        let mut eye = el()
            .key(format!("eye/{}/{i}", bot.id))
            .absolute(ex - eye_w / 2.0, cy - eye_h / 2.0)
            .size(eye_w, eye_h)
            .radius(eye_w / 2.0)
            .fill(c(FACE_INK))
            .scale_xy(sx, sy)
            .offset(ox, oy)
            .motion(motion::SNAP);
        if animate {
            eye = eye.sequence(blink);
        }
        eye
    };
    // The eyes share one always-mounted group so a scanning glance
    // (reading / recalling) can move both without touching the blink.
    let mut eyes = el()
        .key(format!("eyes/{}", bot.id))
        .absolute(0.0, 0.0)
        .size(size, size);
    if animate && expr == Expr::Reading {
        eyes = eyes.sequence(Sequence::new(&EYE_SCAN_BEATS).fps(30.0).repeating());
    } else if expr == Expr::Search {
        eyes = eyes.sequence(prop_loop(&EYE_SEARCH_BEATS));
    }
    let eyes = eyes.child(eye(0, cx - spread)).child(eye(1, cx + spread));
    let mut face = el()
        .key(format!("avatar/{}/{}", bot.id, size as i32))
        .size(size, size);
    if animate {
        face = face.looping(breathe);
    }
    if let Some(halo) = avatar_halo(&bot.id, expr, size, light) {
        face = face.child(halo);
    }
    let mut face = face.child(shape_el).child(eyes);
    if expr == Expr::Idle && settle > 0 {
        face = face.child(avatar_settle(&bot.id, settle, size, light));
    }
    if let Some(prop) = avatar_prop(&bot.id, expr, size, light) {
        face = face.child(prop);
    }
    face
}

// --- Expressive blob: the face acts out what the wot is doing ----------

/// Eye ink (the same near-black the face has always used).
const FACE_INK: &str = "#101014";

/// What the face is acting out, derived ONLY from real state
/// (`activity_expr` for the sidebar, `session_expr` for the chat).
/// `Idle` is the plain face with no prop. Kinds differ by eye pose, prop
/// silhouette and motion pattern, never by colour (one wot accent).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Expr {
    Idle,
    /// Running, nothing streamed and no tool running yet.
    Thinking,
    /// Answering the user: assistant text is streaming (no tool running).
    /// Speech bubble with typing dots — distinct from file Editing.
    Replying,
    /// read / glob / grep / search-like tools.
    Reading,
    /// write / edit / patch.
    Editing,
    /// bash and unknown tools.
    Command,
    /// `http`, web fetch (one page off the open web): the globe.
    Web,
    /// `websearch` (querying the web for results): a magnifier sweeps
    /// over result lines that light up as it passes.
    Search,
    /// `mcp__*` tools (a connected MCP server): the Library's plug.
    Mcp,
    /// `delegate`, `job`, `task` (sub-agents and background work).
    Delegate,
    /// `secret` (vault requests).
    Secret,
    /// `memory` with action recall (or no readable action).
    MemoryRecall,
    /// `memory` with action remember / forget / share / block.
    MemorySave,
    Skill,
    NeedsApproval,
    /// Paused for any reason other than approval (stuck, spend cap…).
    Error,
}

impl Expr {
    fn slug(self) -> &'static str {
        match self {
            Expr::Idle => "idle",
            Expr::Thinking => "thinking",
            Expr::Replying => "replying",
            Expr::Reading => "reading",
            Expr::Editing => "editing",
            Expr::Command => "command",
            Expr::Web => "web",
            Expr::Search => "search",
            Expr::Mcp => "mcp",
            Expr::Delegate => "delegate",
            Expr::Secret => "secret",
            Expr::MemoryRecall => "memory-recall",
            Expr::MemorySave => "memory-save",
            Expr::Skill => "skill",
            Expr::NeedsApproval => "needs-approval",
            Expr::Error => "error",
        }
    }
}

/// Whether a `memory` tool label writes (remember/forget/share/block)
/// rather than recalls. Unknown or unreadable actions count as recall,
/// matching the sidebar's existing "Recalling memory…" wording.
fn memory_label_saves(label: &str) -> bool {
    matches!(
        arg_string_field(tool_args_of(label), &["action"]).as_deref(),
        Some("remember" | "forget" | "share" | "block")
    )
}

/// Face expression for a running tool label (`"{tool} {args}"`).
fn tool_expr(label: &str) -> Expr {
    let name = tool_name_of(label);
    match name {
        "read" | "glob" | "grep" | "search" | "find" | "search_files" | "find_files" | "list"
        | "ls" => Expr::Reading,
        "write" | "edit" | "patch" => Expr::Editing,
        "memory" if memory_label_saves(label) => Expr::MemorySave,
        "memory" => Expr::MemoryRecall,
        "skill" => Expr::Skill,
        "websearch" | "web_search" | "websearch_tool" => Expr::Search,
        "http" | "fetch" | "web_fetch" | "webfetch" => Expr::Web,
        _ if name.starts_with("mcp__") => Expr::Mcp,
        "delegate" | "job" | "task" | "subagent" | "agent" => Expr::Delegate,
        "secret" => Expr::Secret,
        _ => Expr::Command,
    }
}

/// The tool the session is executing right now: the OLDEST unfinished
/// tool row of the latest run. The daemon logs every call of a step as
/// `tool_call_started` before executing them in order, so the newest
/// pending row is usually still queued; and a row left unfinished by an
/// older stopped/failed run must never drive a later run's face or verb.
fn running_tool_label(ses: &Session) -> Option<&str> {
    // F5: the poll-precomputed latest-run start answers when the
    // cache is built; the window scan is the identical fallback.
    if let Some(c) = &ses.tool_cache {
        let start = c.latest_run_abs?;
        return ses.items[start..].iter().find_map(|it| match it {
            Item::Tool {
                ok: None, label, ..
            } => Some(label.as_str()),
            _ => None,
        });
    }
    let window = window_items(ses);
    let start = latest_run_start(window)?;
    window[start..].iter().find_map(|it| match it {
        Item::Tool {
            ok: None, label, ..
        } => Some(label.as_str()),
        _ => None,
    })
}

/// Index of the tool the session is executing right now: the oldest
/// unfinished tool of the latest run, and only while the session is
/// actually running. An idle/stopped session executes nothing, so its
/// leftover unfinished rows never animate.
fn executing_tool_index(ses: &Session) -> Option<usize> {
    if ses.status != "running" {
        return None;
    }
    // Absolute index (callers compare against absolute group ranges),
    // derived over the rendered window.
    let start = window_from(ses) + latest_run_start(window_items(ses))?;
    (start..ses.items.len()).find(|&i| matches!(ses.items[i], Item::Tool { ok: None, .. }))
}

/// Whether tool row `idx` is still pending in a live run (executing or
/// queued behind the executing call). Unfinished rows of an idle session
/// or an older run are not pending: they render completed-style.
fn tool_pending_live(ses: &Session, idx: usize) -> bool {
    if ses.status != "running" {
        return false;
    }
    if !matches!(ses.items.get(idx), Some(Item::Tool { ok: None, .. })) {
        return false;
    }
    // F5: precomputed latest-run start when present (identical scan
    // otherwise).
    match &ses.tool_cache {
        Some(c) => c.latest_run_abs.is_some_and(|r| idx >= r),
        None => latest_run_start(window_items(ses)).is_some_and(|r| idx >= window_from(ses) + r),
    }
}

/// What a running session is doing: its running tool, else streaming
/// text (Replying), else Thinking.
fn running_session_expr(ses: &Session) -> Expr {
    match running_tool_label(ses) {
        Some(label) => tool_expr(label),
        None if ses.streaming_turn.is_some() => Expr::Replying,
        None => Expr::Thinking,
    }
}

/// One session's face (the chat's latest face): approvals first, then
/// paused, then the running work; otherwise idle.
fn session_expr(ses: &Session) -> Expr {
    if !ses.approvals.is_empty() || ses.status == "awaiting_approval" {
        return Expr::NeedsApproval;
    }
    match ses.status.as_str() {
        "paused" => {
            if ses
                .paused_reason
                .as_deref()
                .is_some_and(|r| r.starts_with("needs_approval"))
            {
                Expr::NeedsApproval
            } else {
                Expr::Error
            }
        }
        "running" => running_session_expr(ses),
        _ => Expr::Idle,
    }
}

/// A wot's face in the sidebar: `bot_activity`'s class (same priority,
/// same status-only fallback) refined by the running session's work. A
/// wot whose sessions are not loaded but whose status says running
/// shows Thinking ("Working…"), the only honest guess.
fn activity_expr(bot_status: &str, sessions: &[&Session]) -> Expr {
    match bot_activity(bot_status, sessions) {
        None => Expr::Idle,
        Some((BotActivity::NeedsApproval, _)) => Expr::NeedsApproval,
        Some((BotActivity::Error, _)) => Expr::Error,
        Some(_) => sessions
            .iter()
            .find(|ses| ses.status == "running")
            .map(|ses| running_session_expr(ses))
            .unwrap_or(Expr::Thinking),
    }
}

/// Settle-burst generation for a wot's sidebar face: the newest live
/// run → idle transition across its loaded sessions (0 = none).
fn bot_settle_gen(sessions: &[&Session]) -> u32 {
    sessions.iter().map(|x| x.settle_gen).max().unwrap_or(0)
}

// --- Sidebar activity precompute + retained-item caps (MED 5/8) --------
//
// `bot_row` used to collect each bot's sessions and re-derive activity,
// expression and settle gen on every view (O(B×S) plus item scans for
// running-tool labels). `ensure_bot_activity` (called once per poll)
// recomputes the per-bot map only when a cheap O(B+S) fingerprint over
// bot/session status fields changes — folds, lists and local status
// mutations all move it; views never do. The generation counter bumps
// only on recompute, so tests can prove views are free.

fn fnv_mix(h: u64, v: u64) -> u64 {
    let mut h = h ^ v.wrapping_add(0x9e37_79b9_7f4a_7c15);
    h = h.wrapping_mul(0x0000_0100_0000_01b3);
    h ^ (h >> 29)
}

fn fnv_str(h: u64, s: &str) -> u64 {
    let mut h = fnv_mix(h, s.len() as u64);
    for b in s.bytes() {
        h = fnv_mix(h, b as u64);
    }
    h
}

/// Cheap structural fingerprint of a raw daemon reply value (F6):
/// hashes the JSON tree in place (no serialization, no clones), so an
/// identical 3s relist can skip the client rebuild entirely.
fn reply_fingerprint(items: &[serde_json::Value]) -> u64 {
    fn hash_value(mut h: u64, v: &serde_json::Value) -> u64 {
        match v {
            serde_json::Value::Null => fnv_mix(h, 0),
            serde_json::Value::Bool(b) => fnv_mix(h, *b as u64 + 1),
            serde_json::Value::Number(n) => {
                let bits = n
                    .as_u64()
                    .map(|x| x.wrapping_mul(0x9e37_79b9))
                    .or_else(|| n.as_i64().map(|x| x as u64))
                    .unwrap_or_else(|| n.as_f64().map(f64::to_bits).unwrap_or(0));
                fnv_mix(h, bits ^ 0x2f)
            }
            serde_json::Value::String(s) => fnv_str(h, s),
            serde_json::Value::Array(a) => {
                h = fnv_mix(h, a.len() as u64 ^ 0x51);
                for x in a {
                    h = hash_value(h, x);
                }
                h
            }
            serde_json::Value::Object(o) => {
                h = fnv_mix(h, o.len() as u64 ^ 0x9d);
                for (k, val) in o {
                    h = fnv_str(h, k);
                    h = hash_value(h, val);
                }
                h
            }
        }
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    h = fnv_mix(h, items.len() as u64);
    for item in items {
        h = hash_value(h, item);
    }
    h
}

/// Cheap fingerprint of everything `bot_activity`/`activity_expr`/
/// `bot_settle_gen` can read, without scanning item contents: per
/// session id/bot/status/seq/item-count/approvals/paused/streaming/
/// settle. Tool-labelled changes ride `seq` + item count + status, all
/// covered (a finished tool arrives as a new delta seq; a local send
/// pushes an item and sets status).
fn bot_activity_fingerprint(s: &State) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    h = fnv_mix(h, s.bots.len() as u64);
    for b in &s.bots {
        h = fnv_str(h, &b.id);
        h = fnv_str(h, &b.status);
    }
    h = fnv_mix(h, s.sessions.len() as u64);
    for ses in &s.sessions {
        h = fnv_str(h, &ses.id);
        h = fnv_str(h, &ses.bot);
        h = fnv_str(h, &ses.status);
        h = fnv_mix(h, ses.seq);
        h = fnv_mix(h, ses.items.len() as u64);
        h = fnv_mix(h, ses.approvals.len() as u64);
        h = fnv_mix(h, ses.settle_gen as u64);
        match &ses.paused_reason {
            Some(r) => h = fnv_str(h, r),
            None => h = fnv_mix(h, 0),
        }
        match &ses.streaming_turn {
            Some(t) => h = fnv_str(h, t),
            None => h = fnv_mix(h, 1),
        }
    }
    h
}

/// Recompute `bot_activity_map` iff the fingerprint changed since the
/// last build. Grouping is one O(S) pass; per-bot derivation then runs
/// exactly as the old per-view code did, but once per change, not per
/// view per bot.
fn ensure_bot_activity(s: &mut State) {
    let fp = bot_activity_fingerprint(s);
    if fp == s.bot_activity_fp && !s.bot_activity_map.is_empty() {
        return;
    }
    if fp == s.bot_activity_fp && s.bots.is_empty() {
        return;
    }
    let mut grouped: HashMap<String, Vec<&Session>> = HashMap::new();
    for ses in &s.sessions {
        grouped.entry(ses.bot.clone()).or_default().push(ses);
    }
    let mut map: HashMap<String, BotPrecomp> = HashMap::new();
    for b in &s.bots {
        let empty: Vec<&Session> = Vec::new();
        let sessions = grouped.get(&b.id).unwrap_or(&empty);
        map.insert(
            b.id.clone(),
            BotPrecomp {
                activity: bot_activity(&b.status, sessions),
                expr: activity_expr(&b.status, sessions),
                settle_gen: bot_settle_gen(sessions),
            },
        );
    }
    s.bot_activity_map = map;
    s.bot_activity_fp = fp;
    s.bot_activity_gen = s.bot_activity_gen.wrapping_add(1);
}

// --- Transcript tool derivations precompute (F5) -------------------------
//
// The view used to rebuild the approval-call set, tool ranges and the
// start map, rescan for the executing tool and the latest run, and
// re-derive the face expr on every rebuild. `ensure_transcript_tool_cache`
// (poll time, after the retained-cap eviction and before the bot
// activity ensure) recomputes those once per fingerprint change over
// the rendered window; the view then reads them read-only. Sessions
// whose cache was never built (direct builder calls in tests) fall
// back to the same derivations inline, so output is identical.

/// Cheap fingerprint of everything the transcript tool derivations
/// read for one session: window position, status/paused/streaming
/// (face expr), the approval set (group exclusion), and per window
/// item its kind, revision, call id and ok flag (ranges, executing,
/// latest run). Integer/string mixes only — no arg parses.
fn transcript_tool_fp(ses: &Session) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    h = fnv_mix(h, ses.visible_from as u64);
    h = fnv_mix(h, ses.items.len() as u64);
    h = fnv_str(h, &ses.status);
    match &ses.paused_reason {
        Some(r) => h = fnv_str(h, r),
        None => h = fnv_mix(h, 0),
    }
    match &ses.streaming_turn {
        Some(t) => h = fnv_str(h, t),
        None => h = fnv_mix(h, 1),
    }
    h = fnv_mix(h, ses.approvals.len() as u64);
    for a in &ses.approvals {
        h = fnv_str(h, &a.id);
        h = fnv_str(h, &a.call);
    }
    let vis = window_from(ses);
    for (i, it) in ses.items[vis..].iter().enumerate() {
        let disc = match it {
            Item::Date(_) => 0,
            Item::User { .. } => 1,
            Item::Assistant { .. } => 2,
            Item::Relay { .. } => 3,
            Item::Tool { .. } => 4,
            Item::Notice { .. } => 5,
        };
        h = fnv_mix(h, disc);
        h = fnv_mix(h, ses.rev_at(vis + i));
        if let Item::Tool { call, ok, .. } = it {
            h = fnv_str(h, call);
            h = fnv_mix(
                h,
                match ok {
                    None => 0,
                    Some(true) => 1,
                    Some(false) => 2,
                },
            );
        }
    }
    h
}

/// Rebuild each session's `ToolCache` iff its fingerprint moved since
/// the last pass (same generation-gated pattern as the bot activity
/// precompute). Runs before `ensure_bot_activity` in poll so the
/// activity derivation reads this pass's cache, never a stale one.
fn ensure_transcript_tool_cache(s: &mut State) {
    for ses in s.sessions.iter_mut() {
        let fp = transcript_tool_fp(ses);
        if ses.tool_cache.as_ref().is_some_and(|c| c.fp == fp) {
            continue;
        }
        let vis = window_from(ses);
        let approval_calls: HashSet<String> = ses
            .approvals
            .iter()
            .map(|a| a.call.clone())
            .filter(|c| !c.is_empty())
            .collect();
        let ranges_by_start: HashMap<usize, (usize, usize)> =
            tool_activity_ranges(&ses.items[vis..], &approval_calls)
                .into_iter()
                .map(|(a, b)| (vis + a, (vis + a, vis + b)))
                .collect();
        let latest_run_abs = latest_run_start(&ses.items[vis..]).map(|r| vis + r);
        let executing = executing_tool_index(ses);
        ses.tool_cache = Some(ToolCache {
            fp,
            approval_calls,
            ranges_by_start,
            executing,
            latest_run_abs,
            expr: Expr::Idle,
        });
        // Face expr last: `session_expr` reads the cache-aware
        // running-tool lookup, consistent with this pass now.
        let expr = session_expr(ses);
        if let Some(c) = ses.tool_cache.as_mut() {
            c.expr = expr;
        }
        ses.tool_cache_gen = ses.tool_cache_gen.wrapping_add(1);
    }
}

/// Executing-tool index: the poll-precomputed value when present,
/// else the derivation (identical result).
fn cached_executing_tool_index(ses: &Session) -> Option<usize> {
    match &ses.tool_cache {
        Some(c) => c.executing,
        None => executing_tool_index(ses),
    }
}

/// Cached step phrase for a tool item; empty cache fields (directly
/// built fixtures) fall back to the label derivation — same string.
fn tool_item_phrase<'a>(phrase: &'a str, label: &'a str) -> Cow<'a, str> {
    if phrase.is_empty() {
        Cow::Owned(tool_step_phrase(label))
    } else {
        Cow::Borrowed(phrase)
    }
}

/// Cached group intent phrase; same fallback rule as `tool_item_phrase`.
fn tool_item_intent<'a>(intent: &'a str, label: &'a str) -> Cow<'a, str> {
    if intent.is_empty() {
        Cow::Owned(tool_intent_phrase(label))
    } else {
        Cow::Borrowed(intent)
    }
}

/// Retained items per non-current idle session (MED 8): older history
/// is dropped locally; approvals/secrets/queue/status stay, so sidebar
/// badges (derived from pending fields + live deltas, and from the
/// precomputed activity map) keep working. Reopening refetches.
const MAX_ITEMS_PER_IDLE_SESSION: usize = 300;
/// Total retained items across all sessions before the largest idle
/// non-current sessions are cleared entirely (metadata kept).
const MAX_TOTAL_RETAINED_ITEMS: usize = 20_000;

/// Bound retained item history. The CURRENT session is exempt (its
/// transcript is on screen; virtualized rendering is the streaming
/// track's), and so are running / awaiting-approval / paused sessions
/// (their running-tool label is derived from items, and badges must
/// never degrade). Everything else keeps only its last
/// `MAX_ITEMS_PER_IDLE_SESSION` items and is flagged `items_evicted`
/// so reopening re-subscribes for a full snapshot. If the total still
/// exceeds `MAX_TOTAL_RETAINED_ITEMS`, the largest idle non-current
/// sessions are cleared item-by-item (largest first) until under it.
fn enforce_retained_item_caps(s: &mut State) {
    let current_id = match &s.sel {
        Sel::Session(id) => Some(id.clone()),
        Sel::Draft => None,
    };
    let evictable = |ses: &Session, current_id: &Option<String>| {
        current_id.as_deref() != Some(ses.id.as_str())
            && ses.status != "running"
            && ses.status != "awaiting_approval"
            && ses.status != "paused"
            && ses.approvals.is_empty()
    };
    for ses in s.sessions.iter_mut() {
        if evictable(ses, &current_id) && ses.items.len() > MAX_ITEMS_PER_IDLE_SESSION {
            let drop = ses.items.len() - MAX_ITEMS_PER_IDLE_SESSION;
            ses.items.drain(..drop);
            let rd = drop.min(ses.revs.len());
            ses.revs.drain(..rd);
            ses.items_gen = ses.items_gen.wrapping_add(1);
            ses.tool_cache = None;
            // F9: dropping head items shifts every kept index by
            // `drop`; rebase the transcript window and rebuild the
            // fold indexes so neither leaks stale entries/maps.
            ses.visible_from = ses.visible_from.saturating_sub(drop);
            ses.rebuild_item_index();
            if !ses.msg_ts.is_empty() {
                let kept: HashSet<&str> = ses
                    .items
                    .iter()
                    .map(|it| match it {
                        Item::User { key, .. } => key.as_str(),
                        Item::Assistant { key, .. } => key.as_str(),
                        _ => "",
                    })
                    .collect();
                ses.msg_ts.retain(|k, _| kept.contains(k.as_str()));
            }
            ses.items_evicted = true;
        }
    }
    loop {
        let total: usize = s.sessions.iter().map(|x| x.items.len()).sum();
        if total <= MAX_TOTAL_RETAINED_ITEMS {
            break;
        }
        let mut victim: Option<usize> = None;
        for (i, ses) in s.sessions.iter().enumerate() {
            if evictable(ses, &current_id) && !ses.items.is_empty() {
                if victim.is_none_or(|v| ses.items.len() > s.sessions[v].items.len()) {
                    victim = Some(i);
                }
            }
        }
        let Some(v) = victim else { break };
        let ses = &mut s.sessions[v];
        ses.items.clear();
        ses.revs.clear();
        ses.items_gen = ses.items_gen.wrapping_add(1);
        ses.tool_cache = None;
        ses.msg_ts.clear();
        // F9: no items remain — window at 0, fold indexes empty.
        ses.visible_from = 0;
        ses.rebuild_item_index();
        ses.items_evicted = true;
    }
}

/// Re-subscribe (full snapshot) when reopening a session whose item
/// history was evicted. No-op offline/demo or when nothing was
/// evicted; a no-op send failure leaves the flag set so the next open
/// retries.
fn refetch_evicted_session(s: &mut State, id: &str) {
    if !s.connected {
        return;
    }
    let evicted = s
        .session(id)
        .is_some_and(|x| x.items_evicted && !x.id.starts_with("demo-"));
    if evicted {
        s.subscribed.insert(id.to_string());
        let _ = send_op(
            s,
            serde_json::json!({ "type": "subscribe", "session": id, "since_seq": null }),
        );
    }
}

/// Eye pose `(scale_x, scale_y, offset_x, offset_y)` for eye `i` (0 =
/// left) at face scale `k` (size / 28). `Idle` keeps the legacy
/// running/idle pose so plain faces are unchanged.
fn eye_pose(expr: Expr, running: bool, i: usize, k: f32) -> (f32, f32, f32, f32) {
    match expr {
        Expr::Idle if running => (1.15, 1.15, 1.5 * k, 0.0),
        Expr::Idle => (1.0, 1.0, 0.0, 0.0),
        // Glance up-right, toward the thought cloud.
        Expr::Thinking => (1.0, 1.0, 1.6 * k, -2.2 * k),
        // Open and attentive, facing the person it answers.
        Expr::Replying => (1.12, 1.05, -0.6 * k, 0.4 * k),
        // Eyes down on the page.
        Expr::Editing => (1.05, 0.8, 1.0 * k, 2.0 * k),
        // Up-right at the book; the eye group scans side to side.
        Expr::Reading => (1.05, 1.05, 1.4 * k, -1.4 * k),
        // Focused squint (with a quicker blink, `focus_blink_anim`).
        Expr::Command => (1.15, 0.55, 0.8 * k, 0.0),
        // Wide, watching the globe.
        Expr::Web => (1.12, 1.12, 2.0 * k, -0.8 * k),
        // Peering up-right into the lens; the eye group follows its sweep.
        Expr::Search => (1.18, 1.0, 1.8 * k, -1.2 * k),
        // Down-right at the plug going in.
        Expr::Mcp => (1.05, 0.95, 1.8 * k, 1.0 * k),
        // A sideways look, handing work off.
        Expr::Delegate => (1.0, 0.9, 2.2 * k, 0.4 * k),
        // Guarded side glance.
        Expr::Secret => (1.1, 0.7, -1.4 * k, 0.0),
        // Looking up and inward, remembering.
        Expr::MemoryRecall => (1.0, 1.05, 0.0, -2.0 * k),
        // Watching the memory drop into the tray.
        Expr::MemorySave => (1.0, 1.0, 1.2 * k, -1.6 * k),
        // Wide, delighted.
        Expr::Skill => (1.25, 1.25, 0.0, 0.0),
        // Quizzical: looking up, one eye taller than the other.
        Expr::NeedsApproval if i == 0 => (1.0, 1.15, 0.0, -1.8 * k),
        Expr::NeedsApproval => (1.0, 0.85, 0.0, -1.4 * k),
        // Squeezed.
        Expr::Error => (0.6, 0.6, 0.0, 0.0),
    }
}

// Prop loops. Every repeating sequence's FIRST beat is the calm pose:
// Reduce Motion holds a repeating sequence at its first beat. Travel is
// 2–2.5 pt: smaller beats were below what reads on a 20–28 pt face.
static EYE_SCAN_BEATS: [Beat; 4] = [
    Beat::new(0.0),
    Beat::new(0.7).translate(-2.2, 0.0),
    Beat::new(1.4).translate(2.2, 0.0),
    Beat::new(2.1),
];
/// Web search: the magnifier sweeps left over the top result, dips to
/// the lower lines, and returns (one 1.6 s loop, rest pose first so
/// Reduce Motion holds the lens over the results).
static PROP_LENS_SWEEP_BEATS: [Beat; 5] = [
    Beat::new(0.0),
    Beat::new(0.45)
        .translate(-4.5, 1.0)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(0.9)
        .translate(-2.0, 4.2)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(1.35).easing(Easing::EASE_IN_OUT),
    Beat::new(1.6),
];
/// The eyes follow the lens (same 1.6 s period, a smaller echo).
static EYE_SEARCH_BEATS: [Beat; 5] = [
    Beat::new(0.0),
    Beat::new(0.45)
        .translate(-1.8, 0.4)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(0.9)
        .translate(-0.8, 1.6)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(1.35).easing(Easing::EASE_IN_OUT),
    Beat::new(1.6),
];
/// A result line lighting up as the lens passes it (staggered per line).
static PROP_HIT_BEATS: [Beat; 4] = [
    Beat::new(0.0).opacity(0.45),
    Beat::new(0.2).opacity(1.0).scale(1.06),
    Beat::new(0.6).opacity(0.45),
    Beat::new(1.6).opacity(0.45),
];
static PROP_BOB_BEATS: [Beat; 3] = [
    Beat::new(0.0),
    Beat::new(1.1).translate(0.0, -2.4).scale(1.08),
    Beat::new(2.2),
];
static PROP_TRAIL_BEATS: [Beat; 3] = [Beat::new(0.0), Beat::new(0.8).opacity(0.3), Beat::new(1.6)];
static PROP_SCRIBBLE_BEATS: [Beat; 5] = [
    Beat::new(0.0),
    Beat::new(0.2).translate(-2.0, 1.1),
    Beat::new(0.4).translate(0.6, 0.6),
    Beat::new(0.6).translate(-1.4, 1.7),
    Beat::new(0.8),
];
/// Page bounce for Editing: a quick hop, then a rest beat.
static PROP_HOP_BEATS: [Beat; 4] = [
    Beat::new(0.0),
    Beat::new(0.22)
        .translate(0.0, -2.2)
        .easing(Easing::EASE_OUT),
    Beat::new(0.5),
    Beat::new(1.3),
];
static PROP_CURSOR_BEATS: [Beat; 4] = [
    Beat::new(0.0),
    Beat::new(0.4),
    Beat::new(0.45).opacity(0.0),
    Beat::new(0.8).opacity(0.0),
];
/// Terminal output line scrolling up and fading, then re-entering.
static PROP_OUTPUT_BEATS: [Beat; 4] = [
    Beat::new(0.0),
    Beat::new(0.6).translate(0.0, -2.4).opacity(0.0),
    Beat::new(0.62).translate(0.0, 1.6).opacity(0.0),
    Beat::new(1.1),
];
static PROP_DROP_BEATS: [Beat; 4] = [
    Beat::new(0.0),
    Beat::new(0.9),
    Beat::new(1.05).translate(0.0, -6.0).opacity(0.0),
    Beat::new(1.6).easing(Easing::EASE_OUT),
];
static PROP_TWINKLE_BEATS: [Beat; 4] = [
    Beat::new(0.0),
    Beat::new(0.5).scale(0.7),
    Beat::new(0.9).scale(1.15),
    Beat::new(1.4),
];
static PROP_PULSE_BEATS: [Beat; 3] = [Beat::new(0.0), Beat::new(0.6).scale(1.15), Beat::new(1.2)];
/// Typing dots in the reply bubble (staggered per dot).
static PROP_TYPING_BEATS: [Beat; 4] = [
    Beat::new(0.0).opacity(0.55),
    Beat::new(0.25).translate(0.0, -1.6),
    Beat::new(0.5).opacity(0.55),
    Beat::new(1.1).opacity(0.55),
];
/// Outward ripple (memory halo, web signal): a faint ring at rest that
/// swells and fades, then fades back in at rest size.
static HALO_BEATS: [Beat; 4] = [
    Beat::new(0.0).opacity(0.45).scale(0.94),
    Beat::new(1.2)
        .opacity(0.0)
        .scale(1.22)
        .easing(Easing::EASE_OUT),
    Beat::new(1.22).opacity(0.0).scale(0.94),
    Beat::new(1.8).opacity(0.45).scale(0.94),
];
static PROP_RIPPLE_BEATS: [Beat; 4] = [
    Beat::new(0.0).opacity(0.6).scale(0.6),
    Beat::new(1.0)
        .opacity(0.0)
        .scale(1.15)
        .easing(Easing::EASE_OUT),
    Beat::new(1.02).opacity(0.0).scale(0.6),
    Beat::new(1.4).opacity(0.6).scale(0.6),
];
/// MCP plug pushing into its socket: a quick push up, a small settle,
/// then rest (the calm first beat is the resting plug).
static PROP_PLUG_BEATS: [Beat; 4] = [
    Beat::new(0.0),
    Beat::new(0.28)
        .translate(0.0, -2.2)
        .easing(Easing::EASE_OUT),
    Beat::new(0.5).translate(0.0, -1.4),
    Beat::new(1.4),
];
/// Contact flash at the prong tips while the plug is pushed in
/// (invisible at rest, so Reduce Motion shows the plain plug).
static PROP_SPARK_BEATS: [Beat; 4] = [
    Beat::new(0.0).opacity(0.0),
    Beat::new(0.3).opacity(0.9).scale(1.2),
    Beat::new(0.6).opacity(0.0),
    Beat::new(1.4).opacity(0.0),
];
/// Linked-node pulse for Delegate (staggered down the tree).
static PROP_NODE_BEATS: [Beat; 4] = [
    Beat::new(0.0),
    Beat::new(0.3).scale(1.35),
    Beat::new(0.6),
    Beat::new(1.5),
];
/// Lock shimmer: a highlight sweeps across the body (opacity only at
/// rest, so Reduce Motion shows the plain lock).
static PROP_SHIMMER_BEATS: [Beat; 4] = [
    Beat::new(0.0).opacity(0.0),
    Beat::new(0.5).translate(3.0, 0.0).opacity(0.7),
    Beat::new(1.0).translate(7.0, 0.0).opacity(0.0),
    Beat::new(2.0).opacity(0.0),
];
/// One-shot settle burst when a run finishes: invisible at both ends,
/// so neither a hold nor Reduce Motion ever leaves a ring behind.
static SETTLE_BURST_BEATS: [Beat; 3] = [
    Beat::new(0.0).opacity(0.0).scale(0.86),
    Beat::new(0.08).opacity(0.9).scale(0.9),
    Beat::new(0.55)
        .opacity(0.0)
        .scale(1.32)
        .easing(Easing::EASE_OUT),
];

/// Demo scene `expressions` (proof frames): every sidebar wot runs a
/// session doing one real kind of work, and the open Launch session
/// runs too: `chat` is its running tool label, or `None` = Thinking
/// (the `-writing` scene then sets a streaming turn). `set` 1 swaps the
/// sidebar to the second batch of kinds (web, delegate, secret…).
fn expressions_scene(s: &mut State, chat: Option<&str>) {
    expressions_scene_set(s, chat, 0)
}

fn expressions_scene_set(s: &mut State, chat: Option<&str>, set: usize) {
    let work: [(&str, &str); 5] = if set == 1 {
        [
            ("data-bot", "http {\"url\":\"https://api.example.dev\"}"),
            ("media-bot", "delegate {\"task\":\"cut clips\"}"),
            (
                "design-bot",
                "memory {\"action\":\"recall\",\"query\":\"hero\"}",
            ),
            (
                "copy-bot",
                "secret {\"action\":\"request\",\"name\":\"MAIL_KEY\"}",
            ),
            ("expense-bot", "write {\"path\":\"receipts.md\"}"),
        ]
    } else {
        [
            ("data-bot", "grep {\"pattern\":\"churn\"}"),
            ("media-bot", "edit {\"path\":\"clips.md\"}"),
            (
                "design-bot",
                "memory {\"action\":\"remember\",\"text\":\"hero\"}",
            ),
            ("copy-bot", "bash {\"command\":\"make emails\"}"),
            (
                "expense-bot",
                "skill {\"action\":\"load\",\"name\":\"receipts\"}",
            ),
        ]
    };
    for (i, (bot, label)) in work.iter().enumerate() {
        let mut ses = Session::default();
        ses.id = format!("demo-expr-{i}");
        ses.bot = (*bot).into();
        ses.status = "running".into();
        let (phrase, intent) = tool_phrases(label);
        ses.items.push(Item::Tool {
            key: format!("tool/expr-{i}"),
            call: format!("expr-{i}"),
            label: (*label).into(),
            ok: None,
            output: String::new(),
            phrase,
            intent,
            guardian: None,
        });
        s.sessions.push(ses);
        if let Some(b) = s.bots.iter_mut().find(|b| b.id == *bot) {
            b.status = "running".into();
        }
    }
    if let Some(x) = s.cur_mut() {
        x.approvals.clear();
        x.status = "running".into();
        match chat {
            Some(label) => {
                let (phrase, intent) = tool_phrases(label);
                x.items.push(Item::Tool {
                    key: "tool/expr-chat".into(),
                    call: "expr-chat".into(),
                    label: label.into(),
                    ok: None,
                    output: String::new(),
                    phrase,
                    intent,
                    guardian: None,
                })
            }
            None => x.streaming_turn = None,
        }
    }
}

/// Demo scene helper for the Memory M3 master-detail variant: open the
/// Memory page on the demo seed, mark demo fact #14 pending-forgotten
/// (demo-only), select `selected` (None = the first filtered fact), and
/// stamp the page-transition bookkeeping so `poll` does not re-seed.
fn memory_v3_scene(s: &mut State, selected: Option<i64>) {
    s.page = Page::Memory;
    library::memory_on_open(s);
    library::demo_mark_pending_forget(s, 14);
    s.library.memory.selected_fact = selected;
    s.last_page = Page::Memory;
    s.last_page_bot = s.display_bot();
}

fn prop_loop(beats: &'static [Beat]) -> Sequence {
    Sequence::new(beats).fps(30.0).repeating()
}

/// Ring just outside the face (`pad` = 12% of size), shared by the
/// memory halo and the settle burst.
fn face_ring(key: String, size: f32, light: &str) -> El {
    let pad = size * 0.12;
    let d = size + pad * 2.0;
    el().key(key)
        .absolute(-pad, -pad)
        .size(d, d)
        .radius(d / 2.0)
        .border(1.5, c(light))
}

/// Memory work: a halo ring pulses outward behind the face (paint-safe
/// scale + opacity, fps 30; Reduce Motion holds the faint rest ring).
fn avatar_halo(bot_id: &str, expr: Expr, size: f32, light: &str) -> Option<El> {
    if !matches!(expr, Expr::MemoryRecall | Expr::MemorySave) {
        return None;
    }
    Some(
        face_ring(format!("avatar-halo/{bot_id}"), size, light)
            .sequence(prop_loop(&HALO_BEATS))
            .transition(Transition::opacity().springs(motion::pair::POP)),
    )
}

/// Run finished: one ring burst out of the settling face. Keyed by the
/// settle generation (a new key replays a one-shot); invisible at both
/// ends, so it leaves nothing behind and shows nothing under Reduce
/// Motion.
fn avatar_settle(bot_id: &str, generation: u32, size: f32, light: &str) -> El {
    face_ring(format!("avatar-settle/{bot_id}/{generation}"), size, light)
        .sequence(Sequence::new(&SETTLE_BURST_BEATS).fps(30.0))
}

/// The acting prop on the face's top-right corner, drawn from plain
/// shapes in a 16-unit box (`p = 0.62 × size`, ~17 pt on a 28 pt face;
/// it overhangs the face a little by design). Keyed per kind, so a
/// change of activity pops the old prop out and the new one in. Loops
/// are paint-safe (scale / opacity / translate), fps 30. `None` for Idle.
fn avatar_prop(bot_id: &str, expr: Expr, size: f32, light: &str) -> Option<El> {
    if expr == Expr::Idle {
        return None;
    }
    let p = size * 0.62;
    let u = p / 16.0;
    let key = format!("avatar-prop/{bot_id}/{}", expr.slug());
    let part = |name: &str, x: f32, y: f32, w: f32, h: f32| {
        el().key(format!("{key}/{name}"))
            .absolute(x * u, y * u)
            .size(w * u, h * u)
    };
    let group = |name: &str| part(name, 0.0, 0.0, 16.0, 16.0);
    let accent = c(light);
    let paper = c(TEXT);
    let ink = c(FACE_INK);
    let pen = |g: El| {
        // Shaft slanted toward the face, nib at its lower-left end.
        g.child(
            part("pen-shaft", 6.0, 1.5, 4.0, 11.0)
                .radius(1.5 * u)
                .fill(accent)
                .rotate(0.75),
        )
        .child(
            part("pen-nib", 1.7, 11.1, 3.0, 3.0)
                .radius(0.6 * u)
                .fill(paper)
                .rotate(std::f32::consts::FRAC_PI_4),
        )
    };
    let body = match expr {
        Expr::Idle => return None,
        Expr::Thinking => group("cloud-wrap")
            .child(
                group("cloud")
                    .sequence(prop_loop(&PROP_BOB_BEATS))
                    .child(
                        part("puff-a", 3.0, 3.0, 6.0, 6.0)
                            .radius(3.0 * u)
                            .fill(paper),
                    )
                    .child(
                        part("puff-b", 6.0, 0.5, 7.0, 7.0)
                            .radius(3.5 * u)
                            .fill(paper),
                    )
                    .child(
                        part("puff-c", 9.5, 3.0, 6.0, 6.0)
                            .radius(3.0 * u)
                            .fill(paper),
                    )
                    .child(
                        part("puff-base", 3.5, 5.0, 11.5, 4.5)
                            .radius(2.25 * u)
                            .fill(paper),
                    ),
            )
            .child(
                part("trail-a", 2.0, 10.5, 3.0, 3.0)
                    .radius(1.5 * u)
                    .fill(paper)
                    .sequence(prop_loop(&PROP_TRAIL_BEATS)),
            )
            .child(
                part("trail-b", 0.0, 13.5, 2.0, 2.0)
                    .radius(1.0 * u)
                    .fill(paper)
                    .sequence(prop_loop(&PROP_TRAIL_BEATS).delay(0.4)),
            ),
        Expr::Replying => {
            // Speech bubble (tail toward the face) with three typing dots.
            let mut bubble = part("bubble", 0.0, 2.0, 16.0, 10.5)
                .radius(5.0 * u)
                .fill(paper);
            for (i, x) in [3.2f32, 6.9, 10.6].into_iter().enumerate() {
                bubble = bubble.child(
                    part(&format!("dot-{i}"), x, 4.1, 2.2, 2.2)
                        .radius(1.1 * u)
                        .fill(ink)
                        .sequence(prop_loop(&PROP_TYPING_BEATS).delay(i as f64 * 0.15)),
                );
            }
            group("reply-wrap")
                .child(
                    part("tail", 1.6, 10.2, 3.6, 3.6)
                        .radius(0.6 * u)
                        .fill(paper)
                        .rotate(std::f32::consts::FRAC_PI_4),
                )
                .child(bubble)
        }
        Expr::Editing => group("edit-wrap")
            .child(
                part("page", 1.0, 2.0, 9.0, 12.0)
                    .radius(1.5 * u)
                    .fill(paper)
                    .sequence(prop_loop(&PROP_HOP_BEATS))
                    .child(part("page-l1", 1.5, 3.0, 6.0, 1.0).fill(c(MUTED)))
                    .child(part("page-l2", 1.5, 5.5, 4.5, 1.0).fill(c(MUTED)))
                    .child(part("page-l3", 1.5, 8.0, 5.5, 1.0).fill(c(MUTED))),
            )
            .child(pen(group("pen").sequence(prop_loop(&PROP_SCRIBBLE_BEATS)))),
        Expr::Reading => group("book")
            .sequence(prop_loop(&PROP_BOB_BEATS))
            .child(
                part("page-l", 1.0, 4.5, 7.0, 9.0)
                    .radius(1.0 * u)
                    .fill(paper)
                    .rotate(0.12),
            )
            .child(
                part("page-r", 8.0, 4.5, 7.0, 9.0)
                    .radius(1.0 * u)
                    .fill(paper)
                    .rotate(-0.12),
            )
            .child(
                part("spine", 7.3, 4.5, 1.4, 10.0)
                    .radius(0.7 * u)
                    .fill(accent),
            ),
        Expr::Command => group("terminal")
            .child(
                part("screen", 0.0, 2.0, 16.0, 12.0)
                    .radius(3.0 * u)
                    .fill(ink)
                    .border(1.0, c(BORDER3)),
            )
            .child(
                part("chev-a", 2.6, 5.4, 4.6, 1.5)
                    .radius(0.75 * u)
                    .fill(accent)
                    .rotate(0.6),
            )
            .child(
                part("chev-b", 2.6, 8.0, 4.6, 1.5)
                    .radius(0.75 * u)
                    .fill(accent)
                    .rotate(-0.6),
            )
            .child(
                part("out", 8.5, 5.2, 5.0, 1.3)
                    .radius(0.65 * u)
                    .fill(paper)
                    .opacity(0.6)
                    .sequence(prop_loop(&PROP_OUTPUT_BEATS)),
            )
            .child(
                part("cursor", 8.5, 9.5, 4.0, 1.5)
                    .radius(0.75 * u)
                    .fill(paper)
                    .sequence(prop_loop(&PROP_CURSOR_BEATS)),
            ),
        Expr::Web => group("globe")
            .child(
                part("ripple", 0.0, 0.0, 16.0, 16.0)
                    .radius(8.0 * u)
                    .border(1.2 * u, accent)
                    .sequence(prop_loop(&PROP_RIPPLE_BEATS)),
            )
            .child(
                part("ring", 3.0, 3.0, 10.0, 10.0)
                    .radius(5.0 * u)
                    .border(1.6 * u, paper),
            )
            .child(
                part("meridian", 6.0, 3.0, 4.0, 10.0)
                    .radius(2.0 * u)
                    .border(1.2 * u, paper),
            )
            .child(
                part("equator", 3.5, 7.4, 9.0, 1.2)
                    .radius(0.6 * u)
                    .fill(paper),
            ),
        Expr::Search => {
            // Result lines under a sweeping magnifier: the lens (ring +
            // handle, static tilt) translates over the lines and each
            // line lights up as it passes. No ripple, no globe: http's
            // one-page fetch keeps those.
            let mut wrap = group("search-wrap");
            for (i, (y, w, delay)) in [(2.4f32, 9.0f32, 0.35f64), (6.0, 7.0, 0.7), (9.6, 8.0, 1.0)]
                .into_iter()
                .enumerate()
            {
                wrap = wrap.child(
                    part(&format!("hit-{i}"), 0.5, y, w, 1.8)
                        .radius(0.9 * u)
                        .fill(paper)
                        .sequence(prop_loop(&PROP_HIT_BEATS).delay(delay)),
                );
            }
            wrap.child(
                group("lens")
                    .sequence(prop_loop(&PROP_LENS_SWEEP_BEATS))
                    .child(
                        part("glass", 6.5, 1.0, 8.0, 8.0)
                            .radius(4.0 * u)
                            .fill(accent)
                            .opacity(0.35),
                    )
                    .child(
                        part("rim", 6.5, 1.0, 8.0, 8.0)
                            .radius(4.0 * u)
                            .border(1.7 * u, paper),
                    )
                    .child(
                        part("handle", 13.0, 7.0, 2.2, 6.0)
                            .radius(1.1 * u)
                            .fill(paper)
                            .rotate(-std::f32::consts::FRAC_PI_4),
                    ),
            )
        }
        Expr::Mcp => group("mcp-wrap")
            .child(
                part("spark", 5.6, 0.0, 4.8, 1.3)
                    .radius(0.65 * u)
                    .fill(paper)
                    .sequence(prop_loop(&PROP_SPARK_BEATS)),
            )
            // The Library MCP icon's plug: two prongs, body, centred cable.
            .child(
                group("plug")
                    .sequence(prop_loop(&PROP_PLUG_BEATS))
                    .child(
                        part("prong-a", 4.5, 2.0, 2.0, 4.0)
                            .radius(1.0 * u)
                            .fill(paper),
                    )
                    .child(
                        part("prong-b", 9.5, 2.0, 2.0, 4.0)
                            .radius(1.0 * u)
                            .fill(paper),
                    )
                    .child(
                        part("body", 2.5, 5.5, 11.0, 6.5)
                            .radius(2.0 * u)
                            .fill(accent),
                    )
                    .child(
                        part("cable", 7.0, 11.5, 2.0, 4.5)
                            .radius(1.0 * u)
                            .fill(paper),
                    ),
            ),
        Expr::Delegate => {
            // Parent node linked to two child nodes; the pulse travels
            // down the tree (staggered scale beats).
            let node = |name: &str, x: f32, y: f32, d: f32, delay: f64| {
                part(name, x, y, d, d)
                    .radius(d / 2.0 * u)
                    .fill(accent)
                    .sequence(prop_loop(&PROP_NODE_BEATS).delay(delay))
            };
            // A trunk off the parent with two branches, kept clear of
            // the face so accent nodes never sit on the accent blob.
            group("nodes")
                .child(
                    part("trunk", 7.3, 4.0, 1.4, 9.8)
                        .radius(0.7 * u)
                        .fill(paper),
                )
                .child(
                    part("branch-a", 7.3, 7.8, 5.0, 1.4)
                        .radius(0.7 * u)
                        .fill(paper),
                )
                .child(
                    part("branch-b", 7.3, 12.4, 5.0, 1.4)
                        .radius(0.7 * u)
                        .fill(paper),
                )
                .child(node("parent", 5.0, 0.0, 6.0, 0.0))
                .child(node("child-l", 11.0, 6.0, 5.0, 0.3))
                .child(node("child-r", 11.0, 10.6, 5.0, 0.45))
        }
        Expr::Secret => group("lock")
            .child(
                part("shackle", 4.0, 0.5, 8.0, 10.0)
                    .radius(4.0 * u)
                    .border(1.8 * u, paper),
            )
            .child(
                part("body", 1.5, 6.5, 13.0, 9.0)
                    .radius(2.0 * u)
                    .fill(accent)
                    .child(
                        part("shine", 1.0, 1.0, 2.0, 7.0)
                            .radius(1.0 * u)
                            .fill(paper)
                            .sequence(prop_loop(&PROP_SHIMMER_BEATS)),
                    )
                    .child(
                        part("keyhole", 5.4, 2.4, 2.2, 2.2)
                            .radius(1.1 * u)
                            .fill(ink),
                    )
                    .child(
                        part("key-slot", 6.0, 4.0, 1.0, 2.6)
                            .radius(0.5 * u)
                            .fill(ink),
                    ),
            ),
        Expr::MemoryRecall => group("sheets")
            // The Library Memory icon: a diamond over two wider V sheets;
            // the diamond pulses while the halo ripples around the face.
            .child(
                part("sheet-2a", 1.5, 11.5, 7.5, 1.6)
                    .radius(0.8 * u)
                    .fill(paper)
                    .opacity(0.7)
                    .rotate(0.5),
            )
            .child(
                part("sheet-2b", 7.0, 11.5, 7.5, 1.6)
                    .radius(0.8 * u)
                    .fill(paper)
                    .opacity(0.7)
                    .rotate(-0.5),
            )
            .child(
                part("sheet-1a", 1.5, 8.2, 7.5, 1.6)
                    .radius(0.8 * u)
                    .fill(paper)
                    .rotate(0.5),
            )
            .child(
                part("sheet-1b", 7.0, 8.2, 7.5, 1.6)
                    .radius(0.8 * u)
                    .fill(paper)
                    .rotate(-0.5),
            )
            .child(
                part("diamond", 4.75, 0.5, 6.5, 6.5)
                    .radius(1.0 * u)
                    .fill(accent)
                    .rotate(std::f32::consts::FRAC_PI_4)
                    .sequence(prop_loop(&PROP_PULSE_BEATS)),
            ),
        Expr::MemorySave => group("tray-wrap")
            .child(
                part("gem", 5.5, 4.5, 5.0, 5.0)
                    .radius(1.0 * u)
                    .fill(accent)
                    .rotate(std::f32::consts::FRAC_PI_4)
                    .sequence(prop_loop(&PROP_DROP_BEATS)),
            )
            .child(
                part("tray-b", 1.0, 13.0, 14.0, 2.0)
                    .radius(1.0 * u)
                    .fill(paper),
            )
            .child(
                part("tray-l", 1.0, 9.0, 2.0, 6.0)
                    .radius(1.0 * u)
                    .fill(paper),
            )
            .child(
                part("tray-r", 13.0, 9.0, 2.0, 6.0)
                    .radius(1.0 * u)
                    .fill(paper),
            ),
        Expr::Skill => group("sparkle-wrap")
            .child(
                group("sparkle")
                    .sequence(prop_loop(&PROP_TWINKLE_BEATS))
                    .child(
                        part("ray-v", 6.75, 0.0, 2.5, 16.0)
                            .radius(1.25 * u)
                            .fill(accent),
                    )
                    .child(
                        part("ray-h", 1.0, 6.75, 14.0, 2.5)
                            .radius(1.25 * u)
                            .fill(accent),
                    )
                    .child(
                        part("core", 5.0, 5.0, 6.0, 6.0)
                            .radius(1.0 * u)
                            .fill(accent)
                            .rotate(std::f32::consts::FRAC_PI_4),
                    ),
            )
            .child(
                part("spark", 12.0, 0.5, 3.5, 3.5)
                    .radius(0.6 * u)
                    .fill(paper)
                    .rotate(std::f32::consts::FRAC_PI_4)
                    .sequence(prop_loop(&PROP_TWINKLE_BEATS).delay(0.7)),
            ),
        Expr::NeedsApproval => group("ask").sequence(prop_loop(&PROP_PULSE_BEATS)).child(
            row()
                .key(format!("{key}/ask-badge"))
                .absolute(1.0 * u, 1.0 * u)
                .size(14.0 * u, 14.0 * u)
                .radius(7.0 * u)
                .fill(c(AMBER))
                .center_y()
                .justify_center()
                .child(
                    text("?")
                        .key(format!("{key}/ask-mark"))
                        .font(TextStyle::new(10.0 * u, 800.0).lh(10.0 * u))
                        .color(ink),
                ),
        ),
        Expr::Error => group("err")
            .child(
                part("badge", 2.0, 2.0, 12.0, 12.0)
                    .radius(6.0 * u)
                    .fill(c(RED)),
            )
            .child(
                part("x-a", 4.5, 7.1, 7.0, 1.8)
                    .radius(0.9 * u)
                    .fill(ink)
                    .rotate(std::f32::consts::FRAC_PI_4),
            )
            .child(
                part("x-b", 4.5, 7.1, 7.0, 1.8)
                    .radius(0.9 * u)
                    .fill(ink)
                    .rotate(-std::f32::consts::FRAC_PI_4),
            ),
    };
    Some(
        el().key(key)
            .absolute(size - p * 0.62, -p * 0.38)
            .size(p, p)
            .transition(
                Transition::scale(0.6)
                    .combined(Transition::opacity())
                    .springs(motion::pair::POP),
            )
            .child(body),
    )
}

/// Rounded-rect containment in unit space (centre 0.5,0.5), point at
/// `(u, v)` rotated by `-rot` so callers pass the shape's own rotation.
fn unit_rrect_contains(u: f32, v: f32, w: f32, h: f32, r: f32, rot: f32) -> bool {
    let (dx, dy) = (u - 0.5, v - 0.5);
    let (s, c) = rot.sin_cos();
    let x = dx * c + dy * s;
    let y = -dx * s + dy * c;
    let (hw, hh) = (w / 2.0, h / 2.0);
    let r = r.min(hw).min(hh);
    let (qx, qy) = (x.abs() - (hw - r), y.abs() - (hh - r));
    if qx > 0.0 && qy > 0.0 {
        qx * qx + qy * qy <= r * r
    } else {
        x.abs() <= hw && y.abs() <= hh
    }
}

/// Whether unit-space point `(u, v)` is inside this bot's blob shape —
/// the raster mirror of `avatar`'s shape match (blob corners averaged).
fn avatar_shape_contains(shape: u8, seed: &str, u: f32, v: f32) -> bool {
    match shape {
        0 => unit_rrect_contains(u, v, 1.0, 1.0, 0.5, 0.0),
        1 => unit_rrect_contains(u, v, 1.0, 1.0, 0.26, -0.21),
        3 => {
            unit_rrect_contains(u, v, 0.68, 0.68, 0.12, std::f32::consts::FRAC_PI_4)
                || unit_rrect_contains(u, v, 0.52, 0.52, 0.14, 0.0)
        }
        4 => unit_rrect_contains(u, v, 0.38, 0.78, 0.19, -0.10),
        5 => unit_rrect_contains(u, v, 0.62, 0.62, 0.08, std::f32::consts::FRAC_PI_4),
        _ => {
            let corners = blob_corners(seed, 1.0);
            let r = corners.iter().sum::<f32>() / 4.0;
            unit_rrect_contains(u, v, 1.0, 1.0, r, 0.05)
        }
    }
}

/// Rasterized bot face for a composer mention pill's leading image
/// (`pill_image`): the drawn `avatar` shape has no raster form, so the
/// same silhouette/gradient/eyes are painted into RGBA once per bot
/// and cached (the handle is an Arc, cloning it per frame is free).
type AvatarPixelCache = HashMap<(String, usize, u8), Pixels>;

fn bot_avatar_pixels(bot: &Bot) -> Pixels {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Mutex<AvatarPixelCache>> = OnceLock::new();
    let key = (bot.id.clone(), bot.accent, bot.shape);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = guard.get(&key) {
        return p.clone();
    }
    let p = raster_bot_avatar(bot);
    guard.insert(key, p.clone());
    p
}

fn raster_bot_avatar(bot: &Bot) -> Pixels {
    const N: u32 = 48;
    // `#rrggbb` → sRGB 0..1 fractions (`Pixels` bytes are sRGB; `c()`'s
    // `Color` would be linear and render dark).
    let rgb = |hex: &str| {
        let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
        (
            ((v >> 16) & 0xff) as f32 / 255.0,
            ((v >> 8) & 0xff) as f32 / 255.0,
            (v & 0xff) as f32 / 255.0,
        )
    };
    let (light, base) = ACCENTS[bot.accent % ACCENTS.len()];
    let (lr, lg, lb) = rgb(light);
    let (br, bgc, bb) = rgb(base);
    let (er, eg, eb) = rgb("#101014");
    let narrow = matches!(bot.shape, 3 | 4);
    let eye_w = if narrow { 0.075 } else { 0.092 };
    let eye_h = if narrow { 0.20 } else { 0.23 };
    let spread = if narrow { 0.075 } else { 0.10 };
    let in_eye = |u: f32, v: f32| {
        [0.5 - spread, 0.5 + spread]
            .iter()
            .any(|&ex| (u - ex).abs() <= eye_w / 2.0 && (v - 0.49).abs() <= eye_h / 2.0)
    };
    let mut rgba = vec![0u8; (N * N * 4) as usize];
    for y in 0..N {
        for x in 0..N {
            let (mut sr, mut sg, mut sb, mut sa) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..2 {
                for sx in 0..2 {
                    let u = (x as f32 + 0.25 + sx as f32 * 0.5) / N as f32;
                    let v = (y as f32 + 0.25 + sy as f32 * 0.5) / N as f32;
                    let (r, g, b, a) =
                        if in_eye(u, v) && avatar_shape_contains(bot.shape, &bot.id, u, v) {
                            (er, eg, eb, 1.0)
                        } else if avatar_shape_contains(bot.shape, &bot.id, u, v) {
                            (
                                lr + (br - lr) * v,
                                lg + (bgc - lg) * v,
                                lb + (bb - lb) * v,
                                1.0,
                            )
                        } else {
                            (0.0, 0.0, 0.0, 0.0)
                        };
                    sr += r * a;
                    sg += g * a;
                    sb += b * a;
                    sa += a;
                }
            }
            let i = ((y * N + x) * 4) as usize;
            if sa > 0.0 {
                rgba[i] = ((sr / sa) * 255.0).round() as u8;
                rgba[i + 1] = ((sg / sa) * 255.0).round() as u8;
                rgba[i + 2] = ((sb / sa) * 255.0).round() as u8;
                rgba[i + 3] = (sa / 4.0 * 255.0).round() as u8;
            }
        }
    }
    Pixels::from_rgba(N, N, rgba)
}

// ---------------------------------------------------------------- demo seed

fn demo_state() -> State {
    let mk_bot = |id: &str, preview: &str, is_default: bool| {
        let (accent, shape) = appearance(id);
        Bot {
            id: id.into(),
            preview: preview.into(),
            status: "idle".into(),
            is_default,
            accent,
            shape,
            agents_md: format!(
                "# {id}\n\nA dependable teammate. Keep replies clear, direct, and check your work before sharing it."
            ),
            model_role_default: String::new(),
        }
    };
    let bots = vec![
        mk_bot(
            "launch-bot",
            "Pendel Arc is live — launch email scheduled",
            true,
        ),
        mk_bot("data-bot", "Weekly numbers are in, churn is down", false),
        mk_bot("media-bot", "Cut three clips from the launch video", false),
        mk_bot(
            "design-bot",
            "I reviewed the PRD and left notes on the hero",
            false,
        ),
        mk_bot("copy-bot", "I updated all the launch emails", false),
        mk_bot("expense-bot", "I found 7 receipts missing from Q3", false),
    ];
    let mut launch = Session::default();
    launch.id = "demo-launch".into();
    launch.bot = "launch-bot".into();
    launch.status = "running".into();
    launch.items = vec![
        Item::Date("Monday 9:15 AM".into()),
        Item::Assistant {
            scan: AssistantScan::default(),
            key: "msg/t1".into(),
            turn: "t1".into(),
            text: "Proofs look right, so the cards ship tomorrow. Reviewers have their units, and social posts are queued. Last thing is the launch email. The copy is ready, and I set it for 9 AM since that's when your last launch email got the most opens.".into(),
            worked_s: Some(14),
        },
        Item::User { key: "msg/t2".into(), turn: "t2".into(), text: "love the subject line. schedule it".into(), reactions: vec!["❤️".to_string()] },
        Item::Date("Thursday 10:12 AM".into()),
        Item::Assistant {
            scan: AssistantScan::default(),
            key: "msg/t3".into(),
            turn: "t3".into(),
            text: "Pendel Arc is live! I pinged @Social Bot to keep an eye on the conversation on X.".into(),
            worked_s: Some(9),
        },
        Item::User { key: "msg/t4".into(), turn: "t4".into(), text: "amazing, what are people saying so far?".into(), reactions: Vec::new() },
    ];
    launch.approvals = vec![Approval {
        id: "demo-approval".into(),
        call: String::new(),
        tool: "Schedule launch email".into(),
        summary: "Launch email · \u{201c}Meet Pendel Arc\u{201d}\nWaitlist · Thursday 9:00 AM PT"
            .into(),
        session_approvable: true,
        session_pattern: None,
        primary: Some("Schedule it".into()),
        secondary: Some("Edit first".into()),
    }];
    // One real chat row (SB-C3): the shipped demo seed carries a chat so
    // the row anatomy, delete arm "Sure?" and the deferred-delete Undo
    // strip are reachable states in the binary, not specimen scaffolding.
    let mut demo_chat = Session::default();
    demo_chat.id = "demo-chat-1".into();
    demo_chat.bot = "launch-bot".into();
    demo_chat.kind = Some("chat".into());
    demo_chat.title = Some("Launch email threads".into());
    demo_chat.status = "idle".into();
    demo_chat.items = vec![
        Item::User {
            key: "msg/c1".into(),
            turn: "c1".into(),
            text: "draft the follow-up thread".into(),
            reactions: Vec::new(),
        },
        Item::Assistant {
            scan: AssistantScan::default(),
            key: "msg/c2".into(),
            turn: "c2".into(),
            text: "Two follow-ups drafted — a short bump and a longer value recap.".into(),
            worked_s: Some(6),
        },
    ];
    let bot_index: HashMap<String, usize> = bots
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id.clone(), i))
        .collect();
    let mut state = State {
        bots,
        bot_index,
        roster_gen: 0,
        bot_activity_map: HashMap::new(),
        bot_activity_gen: 0,
        bot_activity_fp: 0,
        popup_cache_key: 0,
        popup_cache: None,
        models: Vec::new(),
        models_requested: false,
        models_gen: 0,
        go_windows: Vec::new(),
        go_fetched_at_ms: 0,
        go_error: None,
        go_error_message: None,
        go_loading: false,
        go_fetched_once: false,
        sessions: vec![launch, demo_chat],
        chat_order: Vec::new(),
        chat_order_gen: 0,
        chat_order_fp: 0,
        chat_order_seen: false,
        chat_order_query: String::new(),
        search_lowered: String::new(),
        search_lowered_for: String::new(),
        bots_reply_fp: 0,
        bots_reply_seen: false,
        sessions_reply_fp: 0,
        sessions_reply_seen: false,
        selected_bot: "launch-bot".into(),
        draft_bot: "launch-bot".into(),
        draft_persistent: false,
        sel: Sel::Session("demo-launch".into()),
        draft: TextEdit::new(""),
        popup_sel: None,
        popup_dismissed: None,
        centre_query: TextEdit::new(""),
        centre_sel: None,
        draft_model: None,
        model_query: TextEdit::new(""),
        model_sel: None,
        model_step: ModelPickerStep::Models,
        draft_effort: None,
        recall_back: None,
        edit_draft: TextEdit::new(""),
        editing: None,
        conn_label: "Demo · wotd not reachable yet".into(),
        daemon_version: String::new(),
        reconnect: Arc::new(AtomicBool::new(false)),
        confirm_delete: None,
        pending_delete_chats: HashMap::new(),
        connected: false,
        demo: true,
        error_note: String::new(),
        error_note_at: 0.0,
        inbox: Arc::new(Mutex::new(VecDeque::new())),
        writer: Arc::new(Mutex::new(None)),
        req_seq: 0,
        pending: HashMap::new(),
        pending_persistent_send: None,
        subscribed: HashSet::new(),
        secret_drafts: Vec::new(),
        md_cache: Mutex::new(HashMap::new()),
        expanded: HashSet::new(),
        send_anchor: None,
        relay_widths: HashMap::new(),
        messages_viewport_h: None,
        messages_scroller_session: None,
        spacer_deflated: false,
        tail_far_prev: None,
        jump_latest_pending: false,
        jump_latest_visible: false,
        earlier_auto_latched: false,
        scroll_pos: Arc::new(Mutex::new(rune::ScrollPos::default())),
        follow_tail: false,
        turn_end_pending_for: None,
        search_open: false,
        search: TextEdit::new(""),
        suppress_edit: None,
        last_list_t: -10.0,
        clock_t: 0.0,
        demo_reply: None,
        demo_turn: 100,
        demo_reply_idx: 0,
        page: Page::Chat,
        last_page: Page::Chat,
        last_page_bot: String::new(),
        settings: settings_page::SettingsState::default(),
        library: library::LibraryState::default(),
        mcp: mcp_page::McpState::default(),
        jobs: jobs_page::JobsState::default(),
        secrets_admin: secrets_page::SecretsState::default(),
        wot_admin: wot_admin::WotAdminState::default(),
    };
    // Perf-UI1: seed the per-item scans + fold indexes for the demo
    // transcript so its first rebuild doesn't fall back to full scans.
    for ses in state.sessions.iter_mut() {
        fill_assistant_scans(&mut ses.items);
        ses.rebuild_item_index();
    }
    // Seed the sidebar Chats order so the very first frame (before poll)
    // already virtualizes over the demo chat.
    refresh_chat_order(&mut state);
    state
}

fn init() -> State {
    demo_state()
}

// ---------------------------------------------------------------- daemon bridge

fn socket_path() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("WOT_SOCKET") {
        if !p.is_empty() {
            return p.into();
        }
    }
    if let Ok(p) = std::env::var("XDG_RUNTIME_DIR") {
        if !p.is_empty() {
            return std::path::PathBuf::from(p)
                .join("sheys-wot")
                .join("wotd.sock");
        }
    }
    let data = std::env::var("WOT_DATA_DIR")
        .ok()
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
            let xdg = std::env::var("XDG_DATA_HOME")
                .ok()
                .filter(|v| !v.is_empty());
            match xdg {
                Some(x) => std::path::PathBuf::from(x).join("sheys-wot"),
                None => std::path::PathBuf::from(home).join(".local/share/sheys-wot"),
            }
        });
    data.join("wotd.sock")
}

fn send_op(s: &mut State, op: serde_json::Value) -> bool {
    let req = s.next_req();
    send_op_with_id(s, req, op)
}

fn send_op_with_id(s: &mut State, req_id: String, op: serde_json::Value) -> bool {
    let mut line = serde_json::json!({ "req_id": req_id, "op": op }).to_string();
    line.push('\n');
    if let Ok(mut w) = s.writer.lock() {
        if let Some(stream) = w.as_mut() {
            return stream.write_all(line.as_bytes()).is_ok();
        }
    }
    false
}

fn list_all(s: &mut State) {
    let _ = send_op(s, serde_json::json!({ "type": "list_bots" }));
    let _ = send_op(s, serde_json::json!({ "type": "list_sessions" }));
}

/// Ask the daemon for its model list (ids + per-model effort ladders),
/// lazily: once per run while the list is empty. A failed send clears the
/// flag so the next open/panel retries; an empty reply clears it in the
/// `models` fold arm. Never called per-frame.
fn request_models(s: &mut State) {
    if s.models_requested || !s.models.is_empty() {
        return;
    }
    s.models_requested = true;
    if !send_op(s, serde_json::json!({ "type": "list_models" })) {
        s.models_requested = false;
    }
}

/// Ask the daemon for the OpenCode Go windows when the usage panel
/// opens. Deduped while in flight; a failed send clears the flag so
/// the next open retries. The previous windows (if any) stay up as
/// the stale value while the refetch runs.
fn request_go_usage(s: &mut State) {
    if s.go_loading {
        return;
    }
    s.go_loading = true;
    if !send_op(s, serde_json::json!({ "type": "get_go_usage" })) {
        s.go_loading = false;
    }
}

fn dbg_on() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WOT_DESKTOP_DEBUG").is_some())
}

fn push_inbox(
    inbox: &Arc<Mutex<VecDeque<serde_json::Value>>>,
    waker: &Waker,
    v: serde_json::Value,
) {
    if let Ok(mut q) = inbox.lock() {
        q.push_back(v);
    }
    waker();
}

/// Backoff sleep that wakes early when the user presses Retry in the
/// profile row (SB-B1): polls the reconnect flag in 50ms slices and
/// consumes it on wake, so a press cuts the remaining backoff at once
/// instead of waiting out the retry interval.
fn sleep_or_reconnect(flag: &AtomicBool, dur: Duration) {
    let deadline = Instant::now() + dur;
    loop {
        if flag.swap(false, Ordering::SeqCst) {
            return;
        }
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        let slice = Duration::from_millis(50).min(deadline - now);
        std::thread::sleep(slice);
    }
}

fn io_loop(
    inbox: Arc<Mutex<VecDeque<serde_json::Value>>>,
    writer_slot: Arc<Mutex<Option<UnixStream>>>,
    waker: Waker,
    reconnect: Arc<AtomicBool>,
) {
    io_loop_at(socket_path(), inbox, writer_slot, waker, reconnect);
}

/// `io_loop` dialing `path` (split out so tests can point it at a
/// throwaway socket without mutating process env).
fn io_loop_at(
    path: std::path::PathBuf,
    inbox: Arc<Mutex<VecDeque<serde_json::Value>>>,
    writer_slot: Arc<Mutex<Option<UnixStream>>>,
    waker: Waker,
    reconnect: Arc<AtomicBool>,
) {
    loop {
        // A Retry press landed while connected (or just before this
        // attempt) is consumed here: the dial below already happens now.
        let _ = reconnect.swap(false, Ordering::SeqCst);
        push_inbox(
            &inbox,
            &waker,
            serde_json::json!({ "type": "_daemon", "state": "connecting" }),
        );
        let stream = match UnixStream::connect(&path) {
            Ok(s) => s,
            Err(_) => {
                push_inbox(
                    &inbox,
                    &waker,
                    serde_json::json!({ "type": "_daemon", "state": "unreachable" }),
                );
                sleep_or_reconnect(&reconnect, Duration::from_secs(2));
                continue;
            }
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let read_half = match stream.try_clone() {
            Ok(h) => h,
            Err(_) => {
                sleep_or_reconnect(&reconnect, Duration::from_secs(2));
                continue;
            }
        };
        if let Ok(mut w) = writer_slot.lock() {
            *w = Some(stream);
        }
        let mut reader = BufReader::new(read_half);
        // Server speaks first (Hello); answer with our Op::Hello.
        let mut first = String::new();
        match reader.read_line(&mut first) {
            Ok(0) | Err(_) => {
                if let Ok(mut w) = writer_slot.lock() {
                    *w = None;
                }
                // EOF/error before Hello: back off like every other
                // redial path instead of busy-looping against a peer
                // that accepts and closes.
                sleep_or_reconnect(&reconnect, Duration::from_secs(1));
                continue;
            }
            Ok(_) => {}
        }
        let version = serde_json::from_str::<serde_json::Value>(&first)
            .ok()
            .and_then(|v| {
                v.get("server_version")
                    .and_then(|x| x.as_str())
                    .map(|x| x.to_string())
            })
            .unwrap_or_default();
        {
            let hello = serde_json::json!({
                "req_id": "hello",
                "op": { "type": "hello", "client": "desktop", "protocol_version": 1, "token": null }
            })
            .to_string();
            let mut ok = false;
            if let Ok(mut w) = writer_slot.lock() {
                if let Some(s) = w.as_mut() {
                    ok = s.write_all(format!("{hello}\n").as_bytes()).is_ok();
                }
            }
            if !ok {
                if let Ok(mut w) = writer_slot.lock() {
                    *w = None;
                }
                sleep_or_reconnect(&reconnect, Duration::from_secs(1));
                continue;
            }
        }
        if dbg_on() {
            eprintln!(
                "[wot-desktop] connected to wotd {version} via {}",
                path.display()
            );
        }
        push_inbox(
            &inbox,
            &waker,
            serde_json::json!({ "type": "_daemon", "state": "connected", "version": version }),
        );
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let t = line.trim();
                    if t.is_empty() {
                        continue;
                    }
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
                        if dbg_on() {
                            let ty = v.get("type").and_then(|x| x.as_str()).unwrap_or("?");
                            if ty == "error" {
                                eprintln!(
                                    "[wot-desktop] <- error {}: {}",
                                    v.get("code").and_then(|x| x.as_str()).unwrap_or("?"),
                                    v.get("message").and_then(|x| x.as_str()).unwrap_or("")
                                );
                            } else {
                                eprintln!("[wot-desktop] <- {}", ty);
                            }
                        }
                        push_inbox(&inbox, &waker, v);
                    }
                }
            }
        }
        if let Ok(mut w) = writer_slot.lock() {
            *w = None;
        }
        push_inbox(
            &inbox,
            &waker,
            serde_json::json!({ "type": "_daemon", "state": "unreachable" }),
        );
        sleep_or_reconnect(&reconnect, Duration::from_secs(1));
    }
}

/// Daemon status sublabel word for the profile row (the only place
/// daemon status reads; there is no footer banner box). Connected
/// names the live wotd version when known, falling back to the
/// hello `conn_label` tail, then the bare word — never faked.
fn daemon_status_line(connected: bool, daemon_version: &str, conn_label: &str) -> String {
    if !connected {
        return "Daemon not reachable".to_string();
    }
    let version = daemon_version.trim();
    if !version.is_empty() {
        return format!("Daemon connected \u{00b7} wotd {version}");
    }
    if let Some(rest) = conn_label.strip_prefix("Connected \u{00b7} ") {
        let rest = rest.trim();
        if !rest.is_empty() && rest != "wotd" {
            return format!("Daemon connected \u{00b7} {rest}");
        }
    }
    "Daemon connected".to_string()
}

/// Ask the io thread to re-dial now (profile-row Retry, SB-B1): sets
/// the flag its backoff sleeps poll, and reflects the attempt in the
/// status label. In demo/no-thread states the flag simply stays set
/// until the next `io_loop` attempt consumes it.
fn request_reconnect(s: &mut State) {
    s.reconnect.store(true, Ordering::SeqCst);
    if !s.connected {
        s.conn_label = if s.demo {
            "Demo · wotd not reachable yet".into()
        } else {
            "Connecting to wotd…".into()
        };
    }
}

fn setup(s: &mut State, waker: Waker) {
    if rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some() {
        return;
    }
    let inbox = s.inbox.clone();
    let writer = s.writer.clone();
    let reconnect = s.reconnect.clone();
    std::thread::spawn(move || io_loop(inbox, writer, waker, reconnect));
}

fn id_str(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(x) => x.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn get<'a>(v: &'a serde_json::Value, key: &str) -> &'a serde_json::Value {
    v.get(key).unwrap_or(&serde_json::Value::Null)
}

fn get_str(v: &serde_json::Value, key: &str) -> String {
    get(v, key).as_str().unwrap_or("").to_string()
}

fn get_i64(v: &serde_json::Value, key: &str) -> i64 {
    get(v, key).as_i64().unwrap_or(0)
}

/// Fold a `bots` reply; returns whether anything visible changed
/// (Perf-UI1: an unchanged 3s relist must not rebuild the view).
/// `preview`/`status` are carried over from the current roster, so
/// equality against the incoming build is exact.
fn apply_bots(s: &mut State, arr: &[serde_json::Value]) -> bool {
    // F6 hash-skip: an identical relist would rebuild the same roster
    // (carrying preview/status over from the current one, which local
    // folds may have advanced since) — keep the current roster. The
    // selected-bot validity check still runs so a selection gone
    // stale by other means falls through to the full apply.
    let fp = reply_fingerprint(arr);
    if s.bots_reply_seen && fp == s.bots_reply_fp && !s.demo {
        let selected_ok = arr.iter().any(|b| get_str(b, "id") == s.selected_bot);
        if selected_ok || s.bots.is_empty() && arr.is_empty() {
            return false;
        }
    }
    #[cfg(test)]
    BOTS_APPLY_COUNT.fetch_add(1, Ordering::Relaxed);
    let mut changed = s.demo;
    if s.demo {
        s.demo = false;
        s.sessions.retain(|x| !x.id.starts_with("demo-"));
        if matches!(s.sel, Sel::Session(ref id) if id.starts_with("demo-")) {
            s.sel = Sel::Draft;
        }
    }
    let new_bots: Vec<Bot> = arr
        .iter()
        .map(|b| {
            let id = get_str(b, "id");
            let (accent, shape) = appearance(&id);
            // Iteration lookup (F6): rosters are small (a handful of
            // wots), so this avoids cloning the whole old roster into
            // a HashMap on every relist.
            let prev = s.bots.iter().find(|p| p.id == id);
            Bot {
                preview: prev.map(|p| p.preview.clone()).unwrap_or_default(),
                status: prev
                    .map(|p| p.status.clone())
                    .unwrap_or_else(|| "idle".into()),
                is_default: get(b, "is_default").as_bool().unwrap_or(false),
                id,
                accent,
                shape,
                agents_md: get_str(b, "agents_md"),
                model_role_default: {
                    let role = get_str(b, "model_role_default");
                    if role.trim().is_empty() {
                        // Old daemon omitted the field: keep the last
                        // known value instead of flickering to fallback.
                        prev.map(|p| p.model_role_default.clone())
                            .unwrap_or_default()
                    } else {
                        role
                    }
                },
            }
        })
        .collect();
    if new_bots != s.bots {
        changed = true;
        s.roster_gen = s.roster_gen.wrapping_add(1);
    }
    s.bots = new_bots;
    s.bot_index = s
        .bots
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id.clone(), i))
        .collect();
    if s.bots.iter().all(|b| b.id != s.selected_bot) {
        let before = s.selected_bot.clone();
        s.selected_bot = s.default_bot();
        s.draft_bot = s.selected_bot.clone();
        if s.selected_bot != before {
            changed = true;
        }
    }
    s.bots_reply_fp = fp;
    s.bots_reply_seen = true;
    changed
}

/// Fold a `sessions` reply; returns whether anything visible
/// changed (Perf-UI1: an unchanged 3s relist must not rebuild).
/// Subscription sends for already-known sessions don't count.
fn apply_sessions(s: &mut State, arr: &[serde_json::Value]) -> bool {
    // F6 hash-skip: an identical relist would re-apply the same
    // summaries (max-recency keeps local bumps, titles/statuses set
    // to the same values) and recompute the same bot aggregates.
    // Local folds since the last relist are preserved as-is; the
    // next *different* reply (a daemon-visible change) re-applies.
    // The seen flags reset on (re)connect/wipe, so resubscription
    // after a reconnect always runs the full apply.
    let fp = reply_fingerprint(arr);
    if s.sessions_reply_seen && fp == s.sessions_reply_fp && !s.demo {
        return false;
    }
    #[cfg(test)]
    SESSIONS_APPLY_COUNT.fetch_add(1, Ordering::Relaxed);
    let mut changed = false;
    let keep_ids: HashSet<String> = arr.iter().map(|x| get_str(x, "id")).collect();
    let before_len = s.sessions.len();
    s.sessions.retain(|x| keep_ids.contains(&x.id));
    if s.sessions.len() != before_len {
        changed = true;
    }
    // id -> index (F6): replaces the per-summary linear `session()`
    // scan (was O(S) renders of O(S) summaries).
    let mut index: HashMap<String, usize> = s
        .sessions
        .iter()
        .enumerate()
        .map(|(i, x)| (x.id.clone(), i))
        .collect();
    for sum in arr {
        let id = get_str(sum, "id");
        let kind = get(sum, "kind").as_str().map(|x| x.to_string());
        if matches!(kind.as_deref(), Some("sub") | Some("job")) {
            continue; // runs are not chats
        }
        let bot = get_str(sum, "bot");
        let peer = get(sum, "peer").as_str().map(|x| x.to_string());
        let title = get(sum, "title").as_str().map(|x| x.to_string());
        let status = get_str(sum, "status");
        let updated_at_ms = get_i64(sum, "updated_at_ms");
        match index.get(&id).copied() {
            Some(i) => {
                let ses = &mut s.sessions[i];
                if ses.bot != bot || ses.kind != kind || ses.title != title {
                    changed = true;
                }
                ses.bot = bot;
                ses.kind = kind;
                ses.peer = peer;
                ses.title = title;
                let new_status = if ses.status.is_empty() {
                    status.clone()
                } else {
                    ses.status.clone()
                };
                if new_status != ses.status {
                    changed = true;
                }
                ses.status = new_status;
                // Max, so an older daemon's absent field (0) or a relist
                // racing ahead of a local bump never moves recency back.
                if updated_at_ms > ses.updated_at_ms {
                    changed = true;
                }
                bump_session_activity(ses, updated_at_ms);
            }
            None => {
                let mut ses = Session::default();
                ses.id = id.clone();
                ses.bot = bot;
                ses.kind = kind;
                ses.peer = peer;
                ses.title = title;
                ses.status = status;
                ses.updated_at_ms = updated_at_ms;
                index.insert(id.clone(), s.sessions.len());
                s.sessions.push(ses);
                changed = true;
            }
        }
        if !s.subscribed.contains(&id) {
            s.subscribed.insert(id.clone());
            let _ = send_op(
                s,
                serde_json::json!({ "type": "subscribe", "session": id, "since_seq": null }),
            );
        }
    }
    // Bot previews + aggregate status from their sessions (F6): one
    // pass over sessions bucketed by roster index (was O(B·S)).
    // Same winner rules as the old per-bot scan: highest rank wins
    // (earliest session breaks ties), preview is the first non-empty
    // title in session order.
    let mut agg: Vec<(u8, &'static str, String)> = vec![(0, "idle", String::new()); s.bots.len()];
    for ses in &s.sessions {
        // Roster index when current; iteration fallback keeps a
        // directly-built roster (tests/demo) correct without it.
        let bi = match s.bot_index.get(&ses.bot) {
            Some(&i) => i,
            None => match s.bots.iter().position(|b| b.id == ses.bot) {
                Some(i) => i,
                None => continue,
            },
        };
        let (r, st) = match ses.status.as_str() {
            "awaiting_approval" => (3, "awaiting_approval"),
            "paused" => (2, "paused"),
            "running" => (1, "running"),
            _ => (0, "idle"),
        };
        let slot = &mut agg[bi];
        if r > slot.0 {
            slot.0 = r;
            slot.1 = st;
        }
        if slot.2.is_empty() {
            slot.2 = ses.title.clone().unwrap_or_default();
        }
    }
    for (b, (_, agg_status, preview)) in s.bots.iter_mut().zip(agg) {
        if b.status != agg_status {
            changed = true;
        }
        b.status = agg_status.into();
        if !preview.is_empty() {
            if b.preview != preview {
                changed = true;
            }
            b.preview = preview;
        }
    }
    s.sessions_reply_fp = fp;
    s.sessions_reply_seen = true;
    changed
}

fn apply_snapshot_inner(
    s: &mut State,
    snap: &serde_json::Value,
    messages: &[serde_json::Value],
    notices: &[serde_json::Value],
) {
    let id = get_str(snap, "id");
    if id.is_empty() {
        return;
    }
    let bot = get_str(snap, "bot");
    let status = get_str(snap, "status");
    let mut ses = match s.session_mut(&id) {
        Some(x) => {
            x.bot = bot;
            x.status = if status.is_empty() {
                x.status.clone()
            } else {
                status
            };
            // Rebuild items from messages + notices below via a fresh shell state.
            Session {
                id: x.id.clone(),
                bot: x.bot.clone(),
                kind: x.kind.clone(),
                peer: x.peer.clone(),
                title: x.title.clone(),
                status: x.status.clone(),
                updated_at_ms: x.updated_at_ms,
                // F1: a snapshot rebuild is a wholesale item replace —
                // bump the generation so no stale row memo is reused
                // for a same-key item with new content.
                items_gen: x.items_gen.wrapping_add(1),
                tool_cache_gen: x.tool_cache_gen,
                ..Default::default()
            }
        }
        None => {
            let mut n = Session::default();
            n.id = id.clone();
            n.bot = bot;
            n.status = status;
            n
        }
    };
    // `messages`/`notices` arrive borrowed (borrow path) or taken out
    // of the owned snapshot (owned path) — never cloned here (MED 8).
    // Snapshots carry no `updated_at_ms` (only message `ts_ms`): seed
    // recency from the latest message, keeping any fresher local stamp.
    let latest_ms = messages
        .iter()
        .map(|m| get_i64(m, "ts_ms"))
        .max()
        .unwrap_or(0);
    bump_session_activity(&mut ses, latest_ms);
    let mut notice_at: HashMap<usize, Vec<&serde_json::Value>> = HashMap::new();
    for n in notices {
        let at = get(n, "at_message").as_u64().unwrap_or(0) as usize;
        notice_at.entry(at).or_default().push(n);
    }
    let push_notice = |ses: &mut Session, n: &serde_json::Value, idx: usize| {
        ses.items.push(Item::Notice {
            key: format!("notice/snap-{idx}-{}", get_str(n, "kind")),
            kind: get_str(n, "kind"),
            title: get_str(n, "title"),
            detail: get_str(n, "detail"),
        });
    };
    // Snapshot run durations (M-D1): a turn's user-message ts is its
    // start; each assistant message's ts is its end (the store stamps a
    // completed turn's last assistant message with the completion ts).
    let mut turn_starts: HashMap<String, i64> = HashMap::new();
    for (i, m) in messages.iter().enumerate() {
        if let Some(ns) = notice_at.get(&i) {
            for n in ns {
                push_notice(&mut ses, n, i);
            }
        }
        let turn = id_str(get(m, "turn"));
        let text = get_str(m, "text");
        let ts_ms = get_i64(m, "ts_ms");
        let key = format!("msg/{turn}");
        if get_str(m, "role") == "user" {
            if ts_ms > 0 {
                turn_starts.entry(turn.clone()).or_insert(ts_ms);
            }
            // `reactions` (absent on older daemons): strings only,
            // deduped in arrival order.
            let mut reactions: Vec<String> = Vec::new();
            if let Some(list) = get(m, "reactions").as_array() {
                for r in list {
                    if let Some(e) = r.as_str()
                        && !e.is_empty()
                        && !reactions.iter().any(|x| x == e)
                    {
                        reactions.push(e.to_string());
                    }
                }
            }
            ses.items.push(user_item(
                &ses.bot.clone(),
                key,
                turn,
                text,
                ts_ms,
                reactions,
            ));
        } else {
            let worked_s = turn_starts
                .get(&turn)
                .copied()
                .and_then(|start| snapshot_worked_s(start, ts_ms));
            if ts_ms > 0 {
                ses.msg_ts.insert(key.clone(), ts_ms);
            }
            ses.items.push(Item::Assistant {
                scan: AssistantScan::default(),
                key,
                turn,
                text,
                worked_s,
            });
        }
    }
    if let Some(ns) = notice_at.get(&messages.len()) {
        for n in ns {
            push_notice(&mut ses, n, messages.len());
        }
    }
    // Transcript window (client-only lazy render): a snapshot rebuild
    // re-snaps to the tail window; live appends after it never move the
    // start, and `expand_earlier` walks it back on demand.
    ses.visible_from = transcript_window_start(&ses.items, TRANSCRIPT_WINDOW_ITEMS);
    ses.approvals = get(snap, "pending_approvals")
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| Approval {
                    id: get_str(x, "id"),
                    call: id_str(get(x, "call")),
                    tool: get_str(x, "tool"),
                    summary: get_str(x, "summary"),
                    session_approvable: get(x, "session_approvable").as_bool().unwrap_or(false),
                    session_pattern: get(x, "session_pattern").as_str().map(str::to_owned),
                    primary: None,
                    secondary: None,
                })
                .collect()
        })
        .unwrap_or_default();
    ses.secrets = get(snap, "pending_secrets")
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| SecretReq {
                    id: get_str(x, "id"),
                    name: get_str(x, "name"),
                    description: get_str(x, "description"),
                    hosts: get(x, "hosts")
                        .as_array()
                        .map(|h| {
                            h.iter()
                                .filter_map(|x| x.as_str().map(|x| x.to_string()))
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();
    for sec in &ses.secrets {
        if !s.secret_drafts.iter().any(|(k, _)| k == &sec.id) {
            s.secret_drafts.push((sec.id.clone(), TextEdit::new("")));
        }
    }
    ses.queue = get(snap, "queue")
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| QueuedMsg {
                    id: get_str(x, "id"),
                    text: get_str(x, "text"),
                })
                .collect()
        })
        .unwrap_or_default();
    // Spend + usage record (absent on older daemons: spend zeros and
    // no record, deltas then accrue from live events only).
    if let Some(sp) = snap.get("spend") {
        ses.spend_in = get(sp, "input_tokens").as_u64().unwrap_or(0);
        ses.spend_out = get(sp, "output_tokens").as_u64().unwrap_or(0);
        ses.spend_cached = get(sp, "cached_tokens").as_u64().unwrap_or(0);
        ses.spend_seen = true;
    }
    ses.usage = parse_session_usage(get(snap, "usage"));
    // Perf-UI1: the shell above dropped the old indexes/scans with the
    // old items; rebuild both for the snapshot's items.
    fill_assistant_scans(&mut ses.items);
    ses.rebuild_item_index();
    match s.session_mut(&id) {
        Some(x) => *x = ses,
        None => s.sessions.push(ses),
    }
}

/// Borrowed snapshot fold (tests/direct calls): slices the arrays in
/// place instead of cloning the whole messages/notices JSON.
fn apply_snapshot(s: &mut State, snap: &serde_json::Value) {
    static EMPTY: &[serde_json::Value] = &[];
    let messages = get(snap, "messages")
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(EMPTY);
    let notices = get(snap, "notices")
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(EMPTY);
    apply_snapshot_inner(s, snap, messages, notices);
}

/// Owned snapshot fold (the poll drain path): `take`s the
/// messages/notices arrays out of the snapshot value instead of
/// cloning them (MED 8a). Other fields are read by reference first.
fn apply_snapshot_owned(s: &mut State, mut snap: serde_json::Value) {
    let mut messages: Vec<serde_json::Value> = Vec::new();
    let mut notices: Vec<serde_json::Value> = Vec::new();
    if let serde_json::Value::Object(map) = &mut snap {
        if let Some(serde_json::Value::Array(a)) = map.remove("messages") {
            messages = a;
        }
        if let Some(serde_json::Value::Array(a)) = map.remove("notices") {
            notices = a;
        }
    }
    apply_snapshot_inner(s, &snap, &messages, &notices);
}

/// Fold one `delta` event; returns whether anything visible changed
/// (Perf-UI1: deduped replays and no-op deltas — duplicate reactions,
/// empty text deltas, unmatched tool finishes — must not rebuild).
/// Most arms change state by construction and report `true`.
fn apply_delta(s: &mut State, msg: &serde_json::Value) -> bool {
    let sid = get_str(msg, "session");
    let seq = get(msg, "seq").as_u64().unwrap_or(0);
    let ev = get(msg, "event");
    let etype = get_str(ev, "type");
    let suppress_snapshot = s.suppress_edit.clone();
    let mut suppressed_hit = false;
    let now = s.clock_t;
    let ses = match s.session_mut(&sid) {
        Some(x) => x,
        None => return false,
    };
    if seq > 0 && seq <= ses.seq {
        return false; // dedupe replayed deltas
    }
    ses.seq = seq.max(ses.seq);
    // Recency mirrors the daemon, which stamps `updated_ms` on every
    // appended event: the event's own `ts_ms` when it carries one, else
    // this delta's arrival time on the same wall-ms base.
    let ev_ts = get_i64(ev, "ts_ms");
    let at_ms = if ev_ts > 0 { ev_ts } else { now_ms() };
    let activity_bumped = at_ms > ses.updated_at_ms;
    bump_session_activity(ses, at_ms);
    let mut changed = false;
    // A live secret request needs its draft created too (the card only
    // renders when a draft exists): recorded here, created after the
    // match, once the `ses` borrow has ended.
    let mut new_secret_draft: Option<String> = None;
    // Set by the turn-end arms below; published to `poll` after the
    // session borrow ends so its landing site can lock a following
    // reader to the true bottom in the same frame.
    let mut turn_ended = false;
    match etype.as_str() {
        "user_message" => {
            let turn = id_str(get(ev, "turn"));
            let text = get_str(ev, "text");
            if let Some(u) = ses.usage.as_mut() {
                u.run_tokens = 0; // a new run starts (stuck::run_tokens boundary)
            }
            if let Some((t, tx)) = &suppress_snapshot {
                if *t == turn && *tx == text {
                    suppressed_hit = true;
                    ses.status = "running".into();
                }
            }
            if suppressed_hit {
                changed = true; // status flips to running
            } else {
                // Live events carry no ts today, so a live relay omits its
                // time word until a snapshot reload stamps it (M-D1).
                let idx = ses.items.len();
                let turn_key = turn.clone();
                ses.items.push(user_item(
                    &ses.bot.clone(),
                    format!("msg/{turn}"),
                    turn,
                    text,
                    get_i64(ev, "ts_ms"),
                    Vec::new(),
                ));
                if matches!(&ses.items[idx], Item::User { turn: t, .. } if *t == turn_key) {
                    ses.turn_index.entry(turn_key).or_insert(idx);
                }
                ses.status = "running".into();
                changed = true;
            }
        }
        "message_reacted" => {
            let turn = id_str(get(ev, "turn"));
            let emoji = get_str(ev, "emoji");
            if !emoji.is_empty() {
                if let Some(i) = ses.user_item_idx(&turn) {
                    let mut bump = false;
                    if let Item::User { reactions, .. } = &mut ses.items[i]
                        && !reactions.contains(&emoji)
                    {
                        reactions.push(emoji.clone());
                        bump = true;
                        changed = true;
                    }
                    if bump {
                        ses.bump_rev(i);
                    }
                }
            }
        }
        "assistant_text_delta" => {
            let turn = id_str(get(ev, "turn"));
            let text = get_str(ev, "text");
            // No-op delta: empty text for the already-streaming turn
            // whose item already exists — nothing on screen can move.
            let already = text.is_empty()
                && ses.streaming_turn.as_deref() == Some(turn.as_str())
                && ses.status == "running"
                && matches!(ses.items.last(), Some(Item::Assistant { turn: t, .. }) if *t == turn);
            if !already {
                ses.streaming_turn = Some(turn.clone());
                match ses.items.last_mut() {
                    Some(Item::Assistant {
                        turn: t,
                        text: tx,
                        scan,
                        ..
                    }) if *t == turn => {
                        tx.push_str(&text);
                        scan.feed(&text);
                    }
                    _ => ses.items.push(Item::Assistant {
                        scan: scan_of(&text),
                        key: format!("msg/{turn}"),
                        turn,
                        text,
                        worked_s: None,
                    }),
                }
                // F1: the streaming row is excluded from memoization,
                // but its revision still tracks every append so the
                // finished row's first memo build is versioned.
                let last = ses.items.len() - 1;
                ses.bump_rev(last);
                ses.status = "running".into();
                changed = true;
            }
        }
        "assistant_message_done" => {
            if ses.streaming_turn.is_some() {
                changed = true; // plain streaming text swaps to markdown
                turn_ended = true;
            }
            ses.streaming_turn = None;
        }
        "tool_call_started" => {
            let call = id_str(get(ev, "call"));
            let tool = get_str(ev, "tool");
            let args = get(ev, "args");
            let detail = match args {
                serde_json::Value::String(x) => x.clone(),
                serde_json::Value::Null => String::new(),
                other => other.to_string(),
            };
            let label = if detail.is_empty() {
                tool.clone()
            } else {
                format!("{tool} {detail}")
            };
            let idx = ses.items.len();
            ses.tool_index.entry(call.clone()).or_insert(idx);
            // F5: phrases parsed once here, never per view.
            let (phrase, intent) = tool_phrases(&label);
            ses.items.push(Item::Tool {
                key: format!("tool/{call}"),
                call,
                label,
                ok: None,
                output: String::new(),
                phrase,
                intent,
                guardian: None,
            });
            changed = true;
            if let Some(u) = ses.usage.as_mut() {
                u.tool_calls = u.tool_calls.saturating_add(1);
                if tool == "skill" {
                    u.skill_calls = u.skill_calls.saturating_add(1);
                }
                if let Some(srv) = mcp_server_of(&tool) {
                    u.mcp_calls = u.mcp_calls.saturating_add(1);
                    if !u.mcp_servers.iter().any(|x| x == srv) {
                        u.mcp_servers.push(srv.to_string());
                    }
                }
            }
            ses.status = "running".into();
        }
        "tool_call_finished" => {
            let call = id_str(get(ev, "call"));
            let ok = get(ev, "ok").as_bool().unwrap_or(false);
            let out = get_str(ev, "output");
            // First 1200 chars by byte slice (no per-char collect);
            // short outputs move as-is without a copy.
            let truncated = match out.char_indices().nth(1200) {
                Some((byte, _)) => out[..byte].to_string(),
                None => out,
            };
            if let Some(i) = ses.tool_item_idx(&call) {
                let mut bump = false;
                if let Item::Tool { ok: o, output, .. } = &mut ses.items[i] {
                    *o = Some(ok);
                    *output = truncated;
                    bump = true;
                    changed = true;
                }
                if bump {
                    ses.bump_rev(i);
                }
            }
        }
        "approval_requested" => {
            let a = get(ev, "approval");
            ses.approvals.push(Approval {
                id: get_str(a, "id"),
                call: id_str(get(a, "call")),
                tool: get_str(a, "tool"),
                summary: get_str(a, "summary"),
                session_approvable: get(a, "session_approvable").as_bool().unwrap_or(false),
                session_pattern: get(a, "session_pattern").as_str().map(str::to_owned),
                primary: None,
                secondary: None,
            });
            ses.status = "awaiting_approval".into();
            changed = true;
        }
        "approval_resolved" => {
            let aid = id_str(get(ev, "approval"));
            let before = ses.approvals.len();
            ses.approvals.retain(|a| a.id != aid);
            if ses.approvals.len() != before {
                changed = true;
            }
            if ses.status == "awaiting_approval" {
                ses.status = "running".into();
                changed = true;
            }
        }
        "secret_requested" => {
            let r = get(ev, "request");
            let sec_id = get_str(r, "id");
            ses.secrets.push(SecretReq {
                id: sec_id.clone(),
                name: get_str(r, "name"),
                description: get_str(r, "description"),
                hosts: get(r, "hosts")
                    .as_array()
                    .map(|h| {
                        h.iter()
                            .filter_map(|x| x.as_str().map(|x| x.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
            });
            new_secret_draft = Some(sec_id);
            ses.status = "awaiting_approval".into();
            changed = true;
        }
        "secret_resolved" => {
            let rid = id_str(get(ev, "id"));
            let stored = get(ev, "stored").as_bool().unwrap_or(false);
            ses.secrets.retain(|x| x.id != rid);
            // Drafts are pruned in poll after the fold (needs &mut State).
            ses.items.push(Item::Notice {
                key: format!("notice/secret-{rid}"),
                kind: "secret".into(),
                title: if stored {
                    "Secret stored in the vault".into()
                } else {
                    "Secret request declined".into()
                },
                detail: "The value itself is never shown in chat or logged.".into(),
            });
            if ses.status == "awaiting_approval" {
                ses.status = "running".into();
            }
            changed = true;
        }
        "guardian_review" => {
            let call = id_str(get(ev, "call"));
            let verdict = get_str(ev, "verdict");
            let reason = get_str(ev, "reason");
            let label = format!("Guardian {verdict} — {reason}");
            let mut placed = false;
            let mut bump_idx: Option<usize> = None;
            if let Some(i) = ses.tool_item_idx(&call) {
                if let Item::Tool { guardian, .. } = &mut ses.items[i] {
                    *guardian = Some(label.clone());
                    placed = true;
                    bump_idx = Some(i);
                }
            }
            if let Some(i) = bump_idx {
                ses.bump_rev(i);
            }
            if !placed {
                ses.items.push(Item::Notice {
                    key: format!("notice/guardian-{call}"),
                    kind: "guardian".into(),
                    title: label,
                    detail: String::new(),
                });
            }
            changed = true;
        }
        "message_queued" => {
            ses.queue.push(QueuedMsg {
                id: get_str(ev, "id"),
                text: get_str(ev, "text"),
            });
            changed = true;
        }
        "message_dequeued" => {
            let qid = get_str(ev, "id");
            let before = ses.queue.len();
            ses.queue.retain(|q| q.id != qid);
            changed = ses.queue.len() != before;
        }
        "memory_recalled" => {
            let n = get(ev, "count").as_u64().unwrap_or(0);
            ses.items.push(Item::Notice {
                key: format!("notice/mem-{}", id_str(get(ev, "turn"))),
                kind: "memory".into(),
                title: format!("Recalled {n} memories"),
                detail: get_str(ev, "text"),
            });
            changed = true;
        }
        "skills_changed" => {
            ses.items.push(Item::Notice {
                key: format!("notice/skills-{}", id_str(get(ev, "turn"))),
                kind: "skills".into(),
                title: "Skills updated for this turn".into(),
                detail: get_str(ev, "text"),
            });
            changed = true;
        }
        "mcp_tools_changed" => {
            // Legacy logs carry a fake first-sync baseline event before any
            // activity; hide it. A genuine change after activity still shows.
            let has_activity = ses.items.iter().any(|it| {
                matches!(
                    it,
                    Item::Assistant { .. } | Item::Tool { .. } | Item::Relay { .. }
                )
            });
            if has_activity {
                let added = get(ev, "added").as_array().map(|a| a.len()).unwrap_or(0);
                let removed = get(ev, "removed").as_array().map(|a| a.len()).unwrap_or(0);
                ses.items.push(Item::Notice {
                    key: format!("notice/mcp-{seq}"),
                    kind: "mcp".into(),
                    title: format!("MCP tools changed (+{added} −{removed})"),
                    detail: String::new(),
                });
                changed = true;
            }
        }
        "skill_learned" => {
            let name = get_str(ev, "name");
            let kind = get_str(ev, "kind");
            ses.items.push(Item::Notice {
                key: format!("notice/learned-{seq}"),
                kind: "skill_learned".into(),
                title: format!(
                    "{} skill {name}",
                    if kind == "create" {
                        "Learned"
                    } else {
                        "Improved"
                    }
                ),
                detail: get_str(ev, "reason"),
            });
            changed = true;
        }
        "compacted" => {
            let before = get(ev, "tokens_before").as_u64().unwrap_or(0);
            let after = get(ev, "tokens_after").as_u64().unwrap_or(0);
            if let Some(u) = ses.usage.as_mut() {
                let saved = before.saturating_sub(after);
                u.compaction_saved_total =
                    Some(u.compaction_saved_total.unwrap_or(0).saturating_add(saved));
                u.compaction_last_before = Some(before);
                u.compaction_last_after = Some(after);
            }
            let frames = get(ev, "frames").as_array().map(|a| a.len()).unwrap_or(0);
            ses.items.push(Item::Notice {
                key: format!("notice/compact-{seq}"),
                kind: "compacted".into(),
                title: format!("Context compacted · {before} → {after} tokens"),
                detail: {
                    let mut d = get_str(ev, "summary");
                    if frames > 0 {
                        d.push_str(&format!("\n({frames} snap frames — not rendered as chat)"));
                    }
                    if let Some(mem) = get(ev, "saved_memories").as_u64() {
                        if mem > 0 {
                            d.push_str(&format!("\nSaved {mem} memories before compacting."));
                        }
                    }
                    d
                },
            });
            changed = true;
        }
        "shaken" => {
            let before = get(ev, "tokens_before").as_u64().unwrap_or(0);
            let after = get(ev, "tokens_after").as_u64().unwrap_or(0);
            ses.items.push(Item::Notice {
                key: format!("notice/shaken-{seq}"),
                kind: "shaken".into(),
                title: format!("Freed context · {before} → {after} tokens"),
                detail: String::new(),
            });
            changed = true;
        }
        "paused" => {
            let reason = get(ev, "reason");
            let kind = get_str(reason, "kind");
            let detail = get_str(reason, "detail");
            ses.paused_reason = Some(if detail.is_empty() {
                kind
            } else {
                format!("{kind}: {detail}")
            });
            ses.status = "paused".into();
            changed = true;
        }
        "resumed" => {
            ses.paused_reason = None;
            ses.status = "running".into();
            if let Some(u) = ses.usage.as_mut() {
                u.run_tokens = 0; // resume starts a fresh run
            }
            changed = true;
        }
        "usage" => {
            let sp = get(ev, "spend");
            let (inp, out, cached) = (
                get(sp, "input_tokens").as_u64().unwrap_or(0),
                get(sp, "output_tokens").as_u64().unwrap_or(0),
                get(sp, "cached_tokens").as_u64().unwrap_or(0),
            );
            ses.spend_in = ses.spend_in.saturating_add(inp);
            ses.spend_out = ses.spend_out.saturating_add(out);
            ses.spend_cached = ses.spend_cached.saturating_add(cached);
            ses.spend_seen = true;
            let u = ses.usage.get_or_insert_with(SessionUsageData::default);
            u.run_tokens = u.run_tokens.saturating_add(inp).saturating_add(out);
            if inp > 0 {
                // Last reported prompt size (the fold's context fallback).
                u.context_tokens = Some(inp);
            }
            changed = true;
        }
        "turn_completed" => {
            turn_ended = ses.streaming_turn.is_some() || ses.status == "running";
            if ses.status == "running" {
                ses.settle_gen += 1;
            }
            ses.status = "idle".into();
            ses.streaming_turn = None;
            // Action-row time: the event's own ts when it carries one,
            // else the real arrival time of this completion.
            let done_ms = match get_i64(ev, "ts_ms") {
                t if t > 0 => t,
                _ => now_ms(),
            };
            if let Some(k) = ses.items.iter().rev().find_map(|it| match it {
                Item::Assistant { key, .. } => Some(key.clone()),
                _ => None,
            }) {
                ses.msg_ts.entry(k).or_insert(done_ms);
            }
            // Finished meta (M-B1): stamp the run's last assistant item
            // with the real elapsed from the run-start stamp (M-B3).
            if let Some(started) = ses.run_started_t.take() {
                let worked = elapsed_secs(started, now).max(1);
                let mut stamp: Option<usize> = None;
                for (idx, it) in ses.items.iter_mut().enumerate().rev() {
                    if let Item::Assistant { worked_s, .. } = it {
                        *worked_s = Some(worked);
                        stamp = Some(idx);
                        break;
                    }
                }
                if let Some(idx) = stamp {
                    ses.bump_rev(idx);
                }
            }
            changed = true;
        }
        "turn_failed" => {
            turn_ended = ses.streaming_turn.is_some() || ses.status == "running";
            if ses.status == "running" {
                ses.settle_gen += 1;
            }
            ses.status = "idle".into();
            ses.streaming_turn = None;
            ses.run_started_t = None;
            ses.items.push(Item::Notice {
                key: format!("notice/failed-{seq}"),
                kind: "error".into(),
                title: "Turn failed".into(),
                detail: get_str(ev, "message"),
            });
            changed = true;
        }
        "rewound" => {
            ses.items.clear();
            ses.revs.clear();
            ses.items_gen = ses.items_gen.wrapping_add(1);
            ses.tool_cache = None;
            ses.turn_index.clear();
            ses.tool_index.clear();
            ses.run_started_t = None;
            ses.seq = 0;
            let sid2 = sid.clone();
            // Re-snapshot after the borrow of ses ends: handled by caller flag below.
            let _ = ses; // end the session borrow before sending on `s`
            let _ = send_op(
                s,
                serde_json::json!({ "type": "subscribe", "session": sid2, "since_seq": null }),
            );
            return true;
        }
        // Unknown/future events: only the recency stamp can have moved
        // anything visible (sidebar chat order).
        _ => {
            changed = activity_bumped;
        }
    }
    // Mirror the snapshot fold's draft sync (apply_snapshot_inner) for the
    // live path: without this the view's draft lookup misses and the
    // secret card is silently skipped until a later snapshot.
    if let Some(id) = new_secret_draft
        && !s.secret_drafts.iter().any(|(k, _)| k == &id)
    {
        s.secret_drafts.push((id, TextEdit::new("")));
    }
    if suppressed_hit {
        s.suppress_edit = None;
    }
    if turn_ended {
        s.turn_end_pending_for = Some(sid.clone());
    }
    changed
}

/// Post-wipe local reset (the ack of a tracked `wipe_all` op): drop every
/// session and roster entry this client holds, land on the fresh built-in
/// Default wot's empty chat home, and clear the page caches so they
/// refetch clean. The daemon already recreated Default; `list_all`
/// confirms the roster/sessions we now show.
pub(crate) fn reset_after_wipe(s: &mut State) {
    s.settings.wipe_open = false;
    s.settings.wipe_text = TextEdit::new("");
    s.settings.wipe_busy = false;
    s.settings.status = "Everything deleted. Fresh start.".to_string();
    s.settings.status_error = false;
    s.sessions.clear();
    s.subscribed.clear();
    s.bots_reply_seen = false;
    s.sessions_reply_seen = false;
    s.pending.clear();
    s.pending_persistent_send = None;
    s.draft_persistent = false;
    s.pending_delete_chats.clear();
    s.confirm_delete = None;
    s.secret_drafts.clear();
    s.suppress_edit = None;
    s.send_anchor = None;
    s.editing = None;
    s.popup_sel = None;
    s.popup_dismissed = None;
    s.recall_back = None;
    s.draft_model = None;
    s.draft_effort = None;
    s.demo_reply = None;
    let (accent, shape) = appearance("default");
    s.bots = vec![Bot {
        id: "default".to_string(),
        preview: String::new(),
        status: "idle".to_string(),
        is_default: true,
        accent,
        shape,
        agents_md: String::new(),
        model_role_default: String::new(),
    }];
    s.selected_bot = "default".to_string();
    s.draft_bot = "default".to_string();
    s.sel = Sel::Draft;
    s.page = Page::Chat;
    s.last_page = Page::Chat;
    s.last_page_bot = "default".to_string();
    s.library = library::LibraryState::default();
    s.mcp = mcp_page::McpState::default();
    s.jobs = jobs_page::JobsState::default();
    s.secrets_admin = secrets_page::SecretsState::default();
    s.wot_admin = wot_admin::WotAdminState::default();
    s.demo = false;
    set_error_note(s, "Everything deleted. Fresh start.");
    list_all(s);
}

fn apply_message(s: &mut State, msg: &serde_json::Value) -> bool {
    let t = get_str(msg, "type");
    match t.as_str() {
        "_daemon" => {
            match get_str(msg, "state").as_str() {
                "connected" => {
                    s.connected = true;
                    s.daemon_version = get_str(msg, "version");
                    // NOTE: `demo` stays true until the first real `bots` reply
                    // lands (apply_bots swaps the demo seed out wholesale);
                    // clearing it here would strand the selection on demo-launch.
                    s.conn_label = format!("Connected · wotd {}", get_str(msg, "version"));
                    s.subscribed.clear();
                    // F6: a reconnect must re-run the full relist
                    // applies (resubscription), never hash-skip.
                    s.bots_reply_seen = false;
                    s.sessions_reply_seen = false;
                    list_all(s);
                    s.last_list_t = 0.0;
                }
                "connecting" => {
                    if !s.connected {
                        s.conn_label = "Connecting to wotd…".into();
                    }
                }
                _ => {
                    s.connected = false;
                    s.daemon_version.clear();
                    s.subscribed.clear();
                    if s.demo {
                        s.conn_label = "Demo · wotd not reachable yet".into();
                    } else {
                        s.conn_label = "Offline · retrying…".into();
                    }
                }
            }
            true
        }
        "bots" => match get(msg, "bots").as_array() {
            Some(a) => apply_bots(s, a),
            None => false,
        },
        "sessions" => match get(msg, "sessions").as_array() {
            Some(a) => apply_sessions(s, a),
            None => false,
        },
        // Reply to `list_models`: entries are protocol `ModelInfo` objects
        // (`id`/`efforts`/`reasoning`/`context`); plain strings and
        // `name`-keyed objects are tolerated for older daemons. Entries
        // that carry neither shape are skipped. An empty reply clears the
        // requested flag so the next open retries.
        "models" => {
            if let Some(a) = get(msg, "models").as_array() {
                s.models = a
                    .iter()
                    .filter_map(|v| {
                        if let Some(id) = v.as_str() {
                            return Some(ModelEntry {
                                id: id.to_string(),
                                ..Default::default()
                            });
                        }
                        let id = get_str(v, "id");
                        let id = if !id.is_empty() {
                            id
                        } else {
                            get_str(v, "name")
                        };
                        if id.is_empty() {
                            return None;
                        }
                        let efforts: Vec<String> = get(v, "efforts")
                            .as_array()
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|e| e.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default();
                        Some(ModelEntry {
                            id,
                            efforts,
                            reasoning: get(v, "reasoning").as_bool().unwrap_or(false),
                            context: get(v, "context").as_u64(),
                            has_metadata: v.get("reasoning").is_some()
                                || v.get("efforts").is_some()
                                || v.get("context").is_some(),
                        })
                    })
                    .collect();
                s.models_requested = !s.models.is_empty();
                s.models_gen = s.models_gen.wrapping_add(1);
            }
            true
        }
        "go_usage" => {
            s.go_loading = false;
            s.go_fetched_once = true;
            let err = get_str(msg, "error");
            let err_msg = get_str(msg, "message");
            if err.is_empty() {
                s.go_error = None;
                s.go_error_message = None;
                s.go_fetched_at_ms = get_i64(msg, "fetched_at_ms");
                let now = now_ms();
                s.go_windows = get(msg, "windows")
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|w| {
                                let resets_at = get_str(w, "resets_at");
                                GoWindowData {
                                    key: get_str(w, "key"),
                                    percent: get(w, "percent")
                                        .as_f64()
                                        .unwrap_or(0.0)
                                        .round()
                                        .max(0.0)
                                        as u64,
                                    status: get_str(w, "status"),
                                    reset_text: go_reset_text(&resets_at, now),
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            } else {
                // Keep the previous windows + fetch stamp as the stale
                // value; only the error kind/message update.
                s.go_error = Some(err);
                s.go_error_message = if err_msg.is_empty() {
                    None
                } else {
                    Some(err_msg)
                };
            }
            true
        }
        "session_created" => {
            // Wire shape: `session` is a bare SessionId string (protocol SessionCreated),
            // not a SessionSummary — the summary arrives via the next list_sessions.
            let req = get_str(msg, "req_id");
            let (kind, botarg) = s.pending.remove(&req).unwrap_or_default();
            let sv = get(msg, "session");
            let sid = if sv.is_string() {
                get_str(msg, "session")
            } else {
                get_str(sv, "id")
            };
            if !sid.is_empty() {
                if s.session(&sid).is_none() {
                    let mut ses = Session::default();
                    ses.id = sid.clone();
                    ses.bot = botarg.clone();
                    // create_persistent sessions are kind-less mains;
                    // start_chat sessions are quick chats.
                    ses.kind = if kind == "create_persistent" {
                        None
                    } else {
                        Some("chat".into())
                    };
                    s.sessions.push(ses);
                }
                // A just-started chat is by definition the freshest activity.
                if let Some(ses) = s.session_mut(&sid) {
                    bump_session_activity(ses, now_ms());
                }
                if !s.subscribed.contains(&sid) {
                    s.subscribed.insert(sid.clone());
                    let _ = send_op(
                        s,
                        serde_json::json!({ "type": "subscribe", "session": sid, "since_seq": null }),
                    );
                }
                s.sel = Sel::Session(sid.clone());
                if !botarg.is_empty() {
                    s.selected_bot = botarg;
                }
                if kind == "create_persistent" {
                    s.draft_persistent = false;
                    if let Some((text, options)) = s.pending_persistent_send.take() {
                        let _ = send_op(
                            s,
                            serde_json::json!({
                                "type": "send_message", "session": sid, "text": text,
                                "idempotency_key": uid(), "options": options,
                            }),
                        );
                    }
                }
            }
            true
        }
        "snapshot" => {
            apply_snapshot(s, get(msg, "session"));
            true
        }
        "delta" => {
            // Secret drafts for resolved ids are pruned after the fold —
            // but only when a draft is actually stale (Perf-UI1: no
            // per-token HashSet clone when nothing is pending/dangling).
            let changed = apply_delta(s, msg);
            if changed && !s.secret_drafts.is_empty() {
                let has_stale = s.secret_drafts.iter().any(|(id, _)| {
                    !s.sessions
                        .iter()
                        .any(|x| x.secrets.iter().any(|y| &y.id == id))
                });
                if has_stale {
                    let live: HashSet<String> = s
                        .sessions
                        .iter()
                        .flat_map(|x| x.secrets.iter().map(|y| y.id.clone()))
                        .collect();
                    s.secret_drafts.retain(|(id, _)| live.contains(id));
                }
            }
            changed
        }
        "error" => {
            set_error_note(s, get_str(msg, "message"));
            // A failed wipe must unbusy the danger zone and say so where
            // the user is looking (the Settings footer, not just chat).
            let req = get_str(msg, "req_id");
            if let Some((kind, _)) = s.pending.remove(&req) {
                if kind == "wipe_all" {
                    s.settings.wipe_busy = false;
                    s.settings.status =
                        format!("Couldn't delete everything: {}", s.error_note.clone());
                    s.settings.status_error = true;
                } else if kind == "create_persistent" {
                    // Creation failed: hand the stashed first message
                    // back to the composer (still a persistent draft,
                    // so the next send retries the create).
                    if let Some((text, _)) = s.pending_persistent_send.take()
                        && s.draft.text.is_empty()
                    {
                        s.draft = TextEdit::new(text);
                    }
                }
            }
            true
        }
        "memory" | "dreamed" => library::handle_memory(s, msg),
        "skills" | "tidied" => library::handle_skills(s, msg),
        "mcp" | "mcp_auth" => mcp_page::handle_mcp(s, msg),
        "jobs" => jobs_page::handle_jobs(s, msg),
        "runs" => jobs_page::handle_runs(s, msg),
        "secrets" => secrets_page::handle_secrets(s, msg),
        "global_prompt" => wot_admin::handle_global(s, msg),
        "ack" => {
            // Only a tracked wipe ack changes anything (reset local state);
            // every other ack stays a quiet no-op, as before.
            let req = get_str(msg, "req_id");
            match s.pending.remove(&req) {
                Some((kind, _)) if kind == "wipe_all" => {
                    reset_after_wipe(s);
                    true
                }
                _ => false,
            }
        }
        // Unknown/future message kinds may still mount animated elements;
        // report changed so the poll rescue below animates their entrances
        // (animation audit §6 P0-2).
        _ => true,
    }
}

/// Owned-message fold for the poll drain: snapshot messages take their
/// session value (and inside it, messages/notices) instead of cloning
/// (MED 8a); everything else folds by reference exactly as before.
fn apply_message_owned(s: &mut State, mut msg: serde_json::Value) -> bool {
    if get_str(&msg, "type") == "snapshot" {
        if let serde_json::Value::Object(map) = &mut msg {
            if let Some(session) = map.remove("session") {
                apply_snapshot_owned(s, session);
                return true;
            }
        }
    }
    apply_message(s, &msg)
}

/// Show the red chat error banner once: stamped with the poll clock
/// so `poll` retires it after `ERROR_NOTE_TTL`. It used to render
/// forever until some later error replaced it (the reported stuck
/// "wotd: Everything deleted…" line after a debug wipe).
fn set_error_note(s: &mut State, text: impl Into<String>) {
    s.error_note = text.into();
    s.error_note_at = s.clock_t;
}

const ERROR_NOTE_TTL: f64 = 6.0;

/// Belt for the secret card: every pending secret in any session must
/// have a draft, because the view renders a card only when its draft
/// exists. The live-delta arm and the snapshot fold both create drafts;
/// this poll-time pass backfills any path that reached state without
/// one, so no secret request can be stranded hidden. Returns whether
/// any draft was created (a visible change). Cheap when idle: sessions
/// almost never carry pending secrets.
fn ensure_secret_drafts(s: &mut State) -> bool {
    let mut missing: Vec<String> = Vec::new();
    for ses in &s.sessions {
        for sec in &ses.secrets {
            if !s.secret_drafts.iter().any(|(k, _)| k == &sec.id)
                && !missing.iter().any(|id| id == &sec.id)
            {
                missing.push(sec.id.clone());
            }
        }
    }
    let created = !missing.is_empty();
    for id in missing {
        s.secret_drafts.push((id, TextEdit::new("")));
    }
    created
}

fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    s.clock_t = t;
    let mut changed = false;
    if !s.error_note.is_empty() && t - s.error_note_at >= ERROR_NOTE_TTL {
        s.error_note.clear();
        changed = true;
    }
    // Demo reply (offline seed stays alive).
    if let Some((at, text)) = s.demo_reply.clone() {
        if t >= at {
            s.demo_reply = None;
            s.demo_turn += 1;
            let turn = format!("demo-{}", s.demo_turn);
            let demo_done_for = s.cur().map(|x| x.id.clone());
            if let Some(ses) = s.cur_mut() {
                let worked = ses
                    .run_started_t
                    .take()
                    .map(|started| elapsed_secs(started, t).max(1));
                ses.msg_ts.insert(format!("msg/{turn}"), now_ms());
                ses.items.push(Item::Assistant {
                    scan: scan_of(&text),
                    key: format!("msg/{turn}"),
                    turn,
                    text,
                    worked_s: worked,
                });
                if ses.status == "running" {
                    ses.settle_gen += 1;
                }
                ses.status = "idle".into();
                ses.streaming_turn = None;
                bump_session_activity(ses, now_ms());
            }
            if let Some(id) = demo_done_for {
                s.turn_end_pending_for = Some(id);
            }
            changed = true;
        }
    }
    // Periodic re-list (no push for roster changes; same 3s cadence as the web UI).
    if s.connected && t - s.last_list_t > 3.0 {
        list_all(s);
        s.last_list_t = t;
    }
    // Jobs freshness (~10s): there is no jobs/runs broadcast, so while the
    // docked rail is open (Chat/Jobs) or the Jobs page is visible, re-list
    // jobs/runs periodically — a run finishing behind the chat clears its
    // pulse without a page revisit. Guarded offline: `refresh_now` no-ops
    // when disconnected (demo seed stays local).
    if s.connected
        && t - s.jobs.last_refresh_t >= 10.0
        && ((s.jobs.rail_open && matches!(s.page, Page::Chat | Page::Jobs)) || s.page == Page::Jobs)
    {
        jobs_page::refresh_now(s);
    }
    let mut drained: Vec<serde_json::Value> = Vec::new();
    if let Ok(mut q) = s.inbox.lock() {
        while let Some(m) = q.pop_front() {
            drained.push(m);
        }
    }
    let had_drained = !drained.is_empty();
    for m in drained {
        if apply_message_owned(s, m) {
            changed = true;
        }
    }
    // Backfill drafts for any pending secret that has none (see
    // ensure_secret_drafts), before the view renders this frame.
    if ensure_secret_drafts(s) {
        changed = true;
    }
    if s.send_anchor.is_some() {
        try_send_anchor(s, tx);
    }
    // Jump-to-latest button press (set by `on_press`, consumed on the
    // first poll after it): deflate the spacer first so the glide's
    // bottom is the real content bottom — with the spacer inflated the
    // bottom would be the spacer's end, a blank viewport past the last
    // message — then glide there. Landing at the max re-attaches
    // stick-bottom follow. `tail_far_prev` is cleared so the button
    // fades out at once instead of waiting for the next tail-gap
    // report (which would only say not-far anyway at the bottom).
    if s.jump_latest_pending {
        s.jump_latest_pending = false;
        s.spacer_deflated = true;
        s.tail_far_prev = Some(false);
        s.follow_tail = true;
        tx.scroll_to_bottom(BOTTOM_SPACER_KEY);
        changed = true;
    }
    // Tail-follow latch maintenance: a manual wheel/touch landing
    // updates what the reader is following (at the bottom → following,
    // anywhere above → reading). Programmatic motion (anchor glides,
    // stick-follow, guard landings) leaves it untouched — those paths
    // set/clear it at their own sites. Gated on this session's scroller
    // having laid out so a stale cell from the previous session cannot
    // flip it (same gate as the auto-expand trigger below).
    if s.page == Page::Chat
        && let Some(cur_id) = s.cur().map(|x| x.id.clone())
        && s.messages_scroller_session.as_deref() == Some(cur_id.as_str())
    {
        let manual = matches!(
            s.scroll_pos.lock().map(|g| g.source),
            Ok(rune::ScrollSource::Direct | rune::ScrollSource::Momentum)
        );
        if manual {
            s.follow_tail = scroll_at_bottom(s);
        }
    }
    // Turn-end lock-down: a turn just finished in the current session
    // and the reader is following the tail. Deflate the spacer first
    // (so the glide's bottom is the real content bottom, exactly like
    // the jump-to-latest consume above) and land there now — the
    // post-message view is already locked, stick-bottom re-engages at
    // the deflated max, and the reader's next wheel notch has no
    // inflated-spacer crossing left to snap them back with. A reader
    // who scrolled up (`follow_tail` cleared above, or an anchor
    // landing) keeps their exact offset: nothing is issued.
    if let Some(finished_id) = s.turn_end_pending_for.take() {
        let land_here = s.page == Page::Chat
            && s.follow_tail
            && !send_anchor_pending_for_current(s)
            && matches!(s.cur(), Some(x) if x.id == finished_id)
            && s.messages_scroller_session.as_deref() == Some(finished_id.as_str());
        if land_here {
            s.spacer_deflated = true;
            s.tail_far_prev = Some(false);
            tx.scroll_to_bottom(BOTTOM_SPACER_KEY);
            changed = true;
        }
    }
    // Jump-to-latest visibility, recomputed each cycle from the
    // scroll-pos cell: the tail-gap `far` report AND the reported
    // offset standing above the guard landing (`max − spacer − 16`,
    // the stream column's bottom padding). `far` alone also reports
    // true at the pinned guard landing (end−offset there is
    // spacer + 16, just over the margin), so the offset term keeps
    // the button hidden at the bottom and on a transcript that fits
    // the viewport (guard landing clamps to offset 0). The 1.5 pt
    // epsilon only damps sub-pixel landing jitter at the boundary.
    // Mirrors the view's spacer height and empty-transcript gate; a
    // flip flags `changed` so the button fades in/out on SNAP.
    {
        let jump_spacer_h = if s.spacer_deflated && s.send_anchor.is_none() {
            0.0
        } else {
            bottom_spacer_height(s.messages_viewport_h)
        };
        let pos = s.scroll_pos.lock().map(|g| *g).unwrap_or_default();
        let has_transcript = s.cur().is_some_and(|x| {
            !(x.items.is_empty()
                && x.approvals.is_empty()
                && x.secrets.is_empty()
                && x.status != "running"
                && x.status != "paused")
        });
        let jump_visible = s.page == Page::Chat
            && has_transcript
            && s.tail_far_prev == Some(true)
            && pos.offset[1] < pos.max[1] - jump_spacer_h - 16.0 - 1.5;
        if jump_visible != s.jump_latest_visible {
            s.jump_latest_visible = jump_visible;
            changed = true;
        }
    }
    // Transcript-window auto-expand: a manual scroll into the near-top
    // band loads the next earlier step (latched + programmatic-gated
    // inside; see `maybe_auto_expand_earlier`).
    if maybe_auto_expand_earlier(s, tx) {
        changed = true;
    }
    // Idle ticks with &mut State, every cycle (cheap expiry checks
    // inside): Memory pending-forget flush (B-C1/OQ1 — library owns the
    // logic, this is only the call) and deferred chat-delete flush
    // (SB-C2). Both run before the view, so an expired Undo window
    // resolves at its deadline even with no further interaction.
    library::tick_memory(s);
    // Slash popup skills load (once per display bot; no-op otherwise).
    ensure_composer_skills(s);
    // Perf ensures (MED 5/8/9, LOW 10/11): bound retained history, then
    // refresh the once-per-poll caches the views read — sidebar bot
    // activity, the composer popup model, and the Memory/Skills
    // filtered-index lists behind their virtual rows. Each is a no-op
    // when its fingerprint is unchanged.
    enforce_retained_item_caps(s);
    // F5: tool derivations before bot activity (which reads the
    // cache-aware running-tool lookup) — both fingerprint-gated.
    ensure_transcript_tool_cache(s);
    ensure_bot_activity(s);
    ensure_popup_cache(s);
    // F2/F7/F10: page-scoped ensures only — the Memory/Skills filter
    // caches (and the Jobs/Settings views' caches) are read solely by
    // their own page (Jobs also by the docked rail), so fingerprinting
    // facts/skills on every Chat poll was pure waste at streaming
    // rates. Each ensure is itself generation-keyed (no O(N) work
    // when its inputs are unchanged).
    if s.page == Page::Memory {
        library::ensure_memory_filtered(s);
    }
    if s.page == Page::Skills {
        library::ensure_skills_visible(s);
    }
    if s.page == Page::Jobs || s.jobs.rail_open {
        jobs_page::ensure_jobs_cache(s);
    }
    if s.page == Page::Settings {
        settings_page::ensure_model_options(s);
    }
    if flush_expired_chat_deletes(s, t) {
        changed = true;
    }
    // Stamp run starts on the running transition (M-B3): whatever fold
    // set a session running (delta, snapshot, demo send) starts its
    // elapsed clock here, on the poll clock; an already-stamped run
    // keeps its original start across further deltas.
    for ses in s.sessions.iter_mut() {
        if ses.status == "running" && ses.run_started_t.is_none() {
            ses.run_started_t = Some(t);
        }
    }
    // Page/bot transitions fetch their data (on_open sends the list ops, or
    // seeds demo rows when offline).
    let bot_now = s.display_bot();
    if s.page != s.last_page || bot_now != s.last_page_bot {
        // Display-bot change (sidebar/centre-pill/draft/session switches
        // all funnel through `display_bot`): the rail drill belongs to the
        // previous wot, so reset it before the refetch below. The empty
        // initial `last_page_bot` is first-poll bookkeeping, not a switch.
        if !s.last_page_bot.is_empty() && bot_now != s.last_page_bot {
            jobs_page::reset_rail_selection(s);
        }
        match s.page {
            Page::Memory => library::memory_on_open(s),
            Page::Skills => library::skills_on_open(s),
            Page::Mcp => mcp_page::on_open(s),
            Page::Jobs => jobs_page::on_open(s),
            Page::Secrets => secrets_page::on_open(s),
            Page::Settings => settings_page::on_open(s),
            // Bot switch on Chat: the docked rail is scoped to the current
            // wot, so refetch its jobs/runs for the new wot (Jobs page gets
            // the same via `on_open` above).
            Page::Chat => {
                if s.jobs.rail_open {
                    jobs_page::refresh_now(s);
                }
            }
        }
        s.last_page = s.page;
        s.last_page_bot = bot_now;
        changed = true;
    }
    // Sidebar Chats order, recomputed after every fold/flush above (and
    // after handler-side search edits / send stamps): a changed order
    // rekeys the virtual row list in place and flags this frame.
    if refresh_chat_order(s) {
        changed = true;
    }
    if changed || had_drained {
        // Daemon commits are unprompted: entrances would land instantly without
        // this. Animation audit §6 P0-2: rescue every drained fold that could
        // mount animated elements, not only folds whose handler happened to
        // return true — `enter_in_instant` stays on the elements themselves.
        tx.animated();
    }
    changed
}

// ---------------------------------------------------------------- actions

/// A session is waiting on the user: a pending approval card, the
/// awaiting-approval status, or paused for approval (mirrors
/// `bot_activity`'s needs-approval cases).
fn session_needs_approval(ses: &Session) -> bool {
    !ses.approvals.is_empty()
        || ses.status == "awaiting_approval"
        || (ses.status == "paused"
            && ses
                .paused_reason
                .as_deref()
                .is_some_and(|r| r.starts_with("needs_approval")))
}

/// The newest session of `bot_id` waiting on an approval — including a
/// legacy peer session a bot-to-bot turn left hanging — if any. Sub/job
/// runs are excluded: they surface under their job, not the bot row.
fn awaiting_approval_session(s: &State, bot_id: &str) -> Option<String> {
    s.sessions
        .iter()
        .filter(|x| {
            x.bot == bot_id
                && !matches!(x.kind.as_deref(), Some("sub" | "job"))
                && session_needs_approval(x)
        })
        .max_by(|a, b| {
            a.updated_at_ms
                .cmp(&b.updated_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        })
        .map(|x| x.id.clone())
}

fn open_bot(s: &mut State, bot_id: &str) {
    s.error_note.clear();
    s.selected_bot = bot_id.to_string();
    s.draft_bot = bot_id.to_string();
    s.editing = None;
    s.page = Page::Chat;
    close_centre_menu(s);
    close_panels(s);
    // Session switch: a one-shot model/effort never carries over.
    s.draft_model = None;
    s.draft_effort = None;
    s.popup_sel = None;
    s.popup_dismissed = None;
    s.recall_back = None;
    // A session waiting on approval wins (including a legacy peer session:
    // that is where its card is); otherwise the newest ordinary main
    // session for this wot (non-chat, non-peer), else draft.
    let main = awaiting_approval_session(s, bot_id).or_else(|| {
        s.sessions
            .iter()
            .filter(|x| {
                x.bot == bot_id
                    && x.peer.is_none()
                    && !matches!(x.kind.as_deref(), Some("chat" | "sub" | "job"))
                    && !x.id.starts_with("demo-chat")
            })
            .max_by(|a, b| {
                a.updated_at_ms
                    .cmp(&b.updated_at_ms)
                    .then_with(|| a.id.cmp(&b.id))
            })
            .map(|x| x.id.clone())
    });
    // Demo launch session is the main session for launch-bot in the seed.
    let main = main.or_else(|| {
        if bot_id == "launch-bot" {
            s.sessions
                .iter()
                .find(|x| x.id == "demo-launch")
                .map(|x| x.id.clone())
        } else {
            None
        }
    });
    s.sel = match main {
        Some(id) => Sel::Session(id),
        None => Sel::Draft,
    };
    // No persistent session yet: this draft's first send creates the
    // wot's main session (see send_current) instead of a quick chat,
    // so the next click on this wot reopens the same conversation.
    s.draft_persistent = matches!(s.sel, Sel::Draft);
    if let Sel::Session(id) = &s.sel.clone() {
        refetch_evicted_session(s, id);
    }
}

fn new_chat(s: &mut State) {
    s.error_note.clear();
    s.draft_bot = if s.selected_bot.is_empty() {
        s.default_bot()
    } else {
        s.selected_bot.clone()
    };
    s.sel = Sel::Draft;
    // "+ New chat" is always a quick chat, never the persistent one.
    s.draft_persistent = false;
    s.send_anchor = None;
    s.editing = None;
    s.page = Page::Chat;
    close_centre_menu(s);
    close_panels(s);
    // Session switch: a one-shot model/effort never carries over.
    s.draft_model = None;
    s.draft_effort = None;
    s.popup_sel = None;
    s.popup_dismissed = None;
    s.recall_back = None;
}

/// Open any session by id (chat or a sub/job run transcript from the Jobs page),
/// subscribing if needed; the snapshot/deltas fill it in.
fn open_session_by_id(s: &mut State, id: &str) {
    s.error_note.clear();
    if s.session(id).is_none() {
        let mut ses = Session::default();
        ses.id = id.to_string();
        ses.kind = Some("chat".into());
        s.sessions.push(ses);
    }
    if s.connected && !s.subscribed.contains(id) {
        s.subscribed.insert(id.to_string());
        let _ = send_op(
            s,
            serde_json::json!({ "type": "subscribe", "session": id, "since_seq": null }),
        );
    }
    // Already subscribed but history evicted (MED 8): refetch snapshot.
    refetch_evicted_session(s, id);
    s.sel = Sel::Session(id.to_string());
    s.draft_persistent = false;
    s.send_anchor = None;
    s.page = Page::Chat;
    s.editing = None;
    close_centre_menu(s);
    close_panels(s);
    // Session switch: a one-shot model/effort never carries over.
    s.draft_model = None;
    s.draft_effort = None;
    s.popup_sel = None;
    s.popup_dismissed = None;
    s.recall_back = None;
    if let Some(b) = s.session(id).map(|x| x.bot.clone()) {
        if !b.is_empty() {
            s.selected_bot = b;
        }
    }
}

const DEMO_REPLIES: [&str; 3] = [
    "On it. I've queued the next steps and I'll report back here as each one lands — watch the tool rows below for progress.",
    "Done checking. The short version: everything you asked for is in motion, proofs look right, and the remaining item is scheduled. Want me to ping the other wots for a second pass?",
    "Here's what people are saying so far: the subject line is getting quoted, reviewers are posting the cards, and nobody's found a typo yet. I'll keep @Social Bot watching the thread.",
];

/// `/compact [focus]` as the web client parses it (`index.html`):
/// whole text is the command; focus is the trimmed remainder.
fn parse_compact_command(text: &str) -> Option<Option<String>> {
    let rest = text.strip_prefix("/compact")?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let focus = rest.trim();
    Some(if focus.is_empty() {
        None
    } else {
        Some(focus.to_string())
    })
}

/// Wire serialization for a composer draft: each mention pill's
/// display label (the prettified name, e.g. `Data Bot`) is replaced
/// by `@<id>`; every non-pill byte passes through unchanged. Ranges
/// are applied in ascending order; overlapping or out-of-bounds
/// ranges (not producible by the kit's marks) are skipped, leaving
/// their text as plain. With no pills this is a byte-identical
/// passthrough of `text`.
fn serialize_draft_pills(text: &str, pills: &[(std::ops::Range<usize>, String)]) -> String {
    if pills.is_empty() {
        return text.to_string();
    }
    let mut sorted: Vec<&(std::ops::Range<usize>, String)> = pills.iter().collect();
    sorted.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for (range, id) in sorted {
        if range.start < cursor || range.end > text.len() || text.get(range.clone()).is_none() {
            continue;
        }
        out.push_str(&text[cursor..range.start]);
        out.push('@');
        out.push_str(id);
        cursor = range.end;
    }
    out.push_str(&text[cursor..]);
    out
}

fn send_current(s: &mut State, tx: &mut Tx) {
    // The one point where draft display text becomes the outgoing
    // message: pill labels serialize to `@<id>` here, and every
    // downstream consumer below (exact-text commands, slash parse,
    // `/compact`, start_chat/send_message, demo rows) uses this wire
    // text. `s.draft` itself is never mutated — its display text and
    // marks stay until `draft.clear()` on send wipes both. Recall
    // paths read the transcript directly, so they keep display-domain
    // offsets and are unaffected.
    let pills: Vec<(std::ops::Range<usize>, String)> =
        s.draft.pills().map(|(r, id)| (r, id.to_string())).collect();
    let text = serialize_draft_pills(&s.draft.text, &pills)
        .trim()
        .to_string();
    if text.is_empty() {
        return;
    }
    // Last user row before this send: the send anchor waits for a newer one.
    let prev_user = s.cur().and_then(|x| last_user_key(&x.items));
    // Send-anchor gating (see `send_anchor_should_arm`): judged on the
    // pre-send scroll position, before anything below moves rows.
    let arm_anchor = send_anchor_should_arm(s);
    // Exact-text panel/recall commands, never chat messages: opening
    // a panel clears the command text (a closed panel leaves an
    // empty composer); /undo recall replaces it with the recalled
    // text (or errors honestly and keeps it).
    match text.as_str() {
        "/models" => {
            s.draft.clear();
            open_panel(s, MODELS_PANEL_KEY);
            return;
        }
        "/usage" => {
            s.draft.clear();
            open_panel(s, USAGE_PANEL_KEY);
            return;
        }
        "/undo" => {
            recall_last_user(s, false);
            return;
        }
        _ => {}
    }
    // Slash command, not a chat message (web contract): /compact acts
    // on the current session; with no session yet it errors honestly
    // and keeps the draft (nothing to compact).
    if let Some(focus) = parse_compact_command(&text) {
        match s.sel.clone() {
            Sel::Session(sid) => {
                if !s.demo {
                    let _ = send_op(
                        s,
                        serde_json::json!({
                            "type": "compact", "session": sid, "focus": focus,
                        }),
                    );
                }
                s.draft.clear();
                close_panels(s);
                s.popup_sel = None;
                s.popup_dismissed = None;
                s.recall_back = None;
            }
            Sel::Draft => {
                set_error_note(s, "Nothing to compact yet.");
            }
        }
        return;
    }
    match s.sel.clone() {
        Sel::Draft => {
            if s.demo {
                s.demo_turn += 1;
                let sid = format!("demo-chat-{}", s.demo_turn);
                let mut ses = Session::default();
                ses.id = sid.clone();
                ses.bot = s.draft_bot.clone();
                ses.kind = if s.draft_persistent {
                    None
                } else {
                    Some("chat".into())
                };
                ses.title = Some(text.clone());
                ses.status = "running".into();
                ses.updated_at_ms = now_ms();
                let turn = format!("demo-{}", s.demo_turn);
                ses.items.push(Item::User {
                    key: format!("msg/{turn}"),
                    turn,
                    text,
                    reactions: Vec::new(),
                });
                s.sessions.push(ses);
                s.sel = Sel::Session(sid);
                schedule_demo_reply(s);
            } else if s.draft_persistent && s.pending_persistent_send.is_none() {
                // Wot-row draft with no persistent session yet: create
                // the bot's main (kind-less) session first; the stashed
                // first message is sent when SessionCreated lands (see
                // the session_created handler). A second send while the
                // create is in flight falls through to start_chat below
                // rather than overwriting the stash.
                let req = s.next_req();
                s.pending.insert(
                    req.clone(),
                    ("create_persistent".into(), s.draft_bot.clone()),
                );
                s.pending_persistent_send = Some((text.clone(), turn_options_json(s)));
                let _ = send_op_with_id(
                    s,
                    req,
                    serde_json::json!({ "type": "create_session", "bot": s.draft_bot }),
                );
            } else {
                let req = s.next_req();
                s.pending
                    .insert(req.clone(), ("start_chat".into(), s.draft_bot.clone()));
                let _ = send_op_with_id(
                    s,
                    req,
                    serde_json::json!({
                        "type": "start_chat", "bot": s.draft_bot, "text": text,
                        "idempotency_key": uid(), "options": turn_options_json(s)
                    }),
                );
            }
        }
        Sel::Session(sid) => {
            if s.demo {
                s.demo_turn += 1;
                let turn = format!("demo-{}", s.demo_turn);
                if let Some(ses) = s.session_mut(&sid) {
                    ses.items.push(Item::User {
                        key: format!("msg/{turn}"),
                        turn,
                        text,
                        reactions: Vec::new(),
                    });
                    ses.status = "running".into();
                    bump_session_activity(ses, now_ms());
                }
                schedule_demo_reply(s);
            } else {
                // Bump before the daemon echoes the user_message delta, so
                // the chat tops the sidebar Chats list immediately.
                if let Some(ses) = s.session_mut(&sid) {
                    bump_session_activity(ses, now_ms());
                }
                let _ = send_op(
                    s,
                    serde_json::json!({
                        "type": "send_message", "session": sid, "text": text,
                        "idempotency_key": uid(), "options": turn_options_json(s)
                    }),
                );
            }
        }
    }
    // One-shot model + effort are consumed by this send;
    // panels/popup/recall state never survives a send.
    s.draft_model = None;
    s.draft_effort = None;
    close_panels(s);
    s.popup_sel = None;
    s.popup_dismissed = None;
    s.recall_back = None;
    s.draft.clear();
    // A sent message retires any stale error banner with it.
    s.error_note.clear();
    // Send scroll anchor (Claude-style): only when the pre-send gate
    // passed (pinned at the bottom of an overflowing transcript) —
    // arm, then land the new user row at the top of the transcript
    // once it exists (demo: now; live: when the daemon's
    // `user_message` / snapshot folds it in `poll`). Otherwise the
    // view stays exactly where it is: no arm, no spacer inflation.
    if arm_anchor {
        s.send_anchor = Some((prev_user, s.cur().map(|x| x.id.clone()), s.clock_t));
        // Re-inflate the bottom spacer: the anchor needs the full spacer
        // below the new user row to land it at the transcript top. The
        // anchor merely resolving/consuming must not deflate it again —
        // only a later tail-gap crossing (or the turn-end landing in
        // `poll`) does.
        s.spacer_deflated = false;
        try_send_anchor(s, tx);
    }
}

/// Gap between the transcript top and an anchored user row: clears the
/// floating centre pill (10 px inset + 36 px pill + breathing room).
const SEND_ANCHOR_GAP: f32 = 56.0;

/// Key of the trailing bottom spacer in the transcript (M-E1).
const BOTTOM_SPACER_KEY: &str = "messages-bottom-spacer";

/// Key of a session's transcript scroller. Per-session keying means
/// opening a session mounts a fresh `stick_bottom` viewport (pinned load,
/// stopped by the M-E1 guard at the real content bottom) instead of
/// inheriting the offset the previous session was left at. The
/// no-session/empty-draft column keeps the plain `"messages"` key (that
/// column is not a scroller).
fn messages_scroller_key(session_id: &str) -> String {
    format!("messages/{session_id}")
}
/// Fallback transcript viewport height (window points) assumed for the
/// bottom spacer before the `messages` column's first layout report
/// (M-E1): an ordinary desktop window's transcript pane is near this.
const BOTTOM_SPACER_FALLBACK_VIEWPORT_H: f32 = 720.0;

/// A plausible measured viewport height: finite, and leaving room for
/// the send-anchor gap. Anything else is treated as unmeasured.
fn measured_viewport_h(viewport_h: Option<f32>) -> Option<f32> {
    viewport_h.filter(|h| h.is_finite() && *h > SEND_ANCHOR_GAP)
}

/// Trailing spacer height (M-E1): `viewport − SEND_ANCHOR_GAP`, so
/// `scroll_key_to(urow/…, 56)` can always land the newest user row 56 px
/// below the transcript top even when the whole transcript is shorter
/// than one viewport (a first send in a new chat). Unmeasured or
/// implausible measures fall back to a 720 pt viewport.
fn bottom_spacer_height(viewport_h: Option<f32>) -> f32 {
    measured_viewport_h(viewport_h).unwrap_or(BOTTOM_SPACER_FALLBACK_VIEWPORT_H) - SEND_ANCHOR_GAP
}

/// Tail-gap report from the transcript scroller (kit
/// `on_scroll_tail_gap_if`, margin = the full spacer height for the
/// measured viewport): `far` is `end − offset > margin`, reported once
/// after first layout then only on change. With the spacer inflated,
/// `end − offset` at the pinned guard landing (real content bottom at
/// the viewport's bottom edge) is the spacer height plus the stream
/// column's 16 pt bottom padding — just above the margin — so the
/// true→false crossing fires exactly when the reader scrolls down past
/// the real content bottom. Deflate the spacer then, capping the
/// scrollable range at the content bottom instead of a blank viewport
/// of spacer. Returns true only when the flag actually changed (the
/// view-affecting mutation), so other reports rebuild nothing; the
/// `tail_far_prev` bookkeeping always records.
/// Whether the transcript scroller's last reported motion was
/// programmatic (an anchor glide, a landing, stick-follow) rather
/// than manual. Deflate triggers ignore crossings from those frames:
/// an anchor glide toward a short below-row tail crosses the margin
/// by itself, and deflating mid-glide would collapse the spacer the
/// landing needs. A poisoned cell reads as manual (fail open).
fn scroll_was_programmatic(s: &State) -> bool {
    matches!(
        s.scroll_pos.lock().map(|g| g.source),
        Ok(rune::ScrollSource::Programmatic)
    )
}

fn on_messages_tail_gap(s: &mut State, far: bool) -> bool {
    let crossed_down = s.tail_far_prev == Some(true) && !far;
    s.tail_far_prev = Some(far);
    if crossed_down && s.send_anchor.is_none() && !s.spacer_deflated && !scroll_was_programmatic(s)
    {
        s.spacer_deflated = true;
        // A manual crossing down past the real content bottom is a
        // landing at the tail: the reader is following again.
        s.follow_tail = true;
        return true;
    }
    false
}

/// Backstop deflate trigger (kit `on_at_bottom_if`): reaching the
/// inflated scroll max while the tail-gap already reports not-far.
/// Covers the send-from-bottom path the crossing cannot: after the
/// anchor lands a new user row whose short reply leaves only ~a
/// reply-height of content below the viewport, `far` is false at the
/// anchor and stays false to the max, so no crossing ever reports —
/// yet wheeling to that max shows a blank spacer viewport. Deflating
/// there settles back at the content bottom. The `tail_far_prev ==
/// Some(false)` condition keeps the pinned-load transient (stick at
/// max before the guard detaches, no tail report yet) from deflating.
fn on_messages_at_bottom(s: &mut State, at: bool) -> bool {
    if at
        && s.tail_far_prev == Some(false)
        && s.send_anchor.is_none()
        && !s.spacer_deflated
        && !scroll_was_programmatic(s)
    {
        s.spacer_deflated = true;
        s.follow_tail = true;
        return true;
    }
    false
}

/// `messages` column layout report (M-E1): keep the measured viewport
/// height fresh for the bottom spacer. Unchanged heights (scroll moves
/// included) are live-only, like the relay-width report. The first
/// measure also lands the real content's bottom (the spacer's top) at
/// the viewport's bottom edge, correcting the fallback-height frame
/// that preceded it (a missing spacer — the empty-draft column — is a
/// quiet no-op).
///
/// A session change lands the same way: the scroller is keyed per
/// session, but Rune restores a returning key's cached offset across
/// unmounts (scrolling up in A, visiting B, coming back would restore
/// A's mid-transcript offset), so the first layout report for a new
/// session explicitly re-lands at the guard position. Opening a
/// session therefore always shows its latest message; a same-session
/// reload (reconnect/snapshot) keeps its key and tracker value, so its
/// offset is preserved.
fn messages_viewport_layout(st: &mut State, rect: [f32; 4], tx: &mut Tx) {
    let h = rect[3];
    let cur_id = st.cur().map(|x| x.id.clone());
    if st.messages_scroller_session != cur_id {
        st.messages_scroller_session = cur_id;
        // Fresh session, fresh scroller: re-inflate the bottom spacer.
        // The landing below targets the spacer's top either way. The
        // tail-gap report is deliberately left alone here: the kit
        // dispatches a mount's first report before this layout handler,
        // and resetting it would erase that report's prev value.
        st.spacer_deflated = false;
        st.earlier_auto_latched = false;
        // A fresh per-session scroller mounts pinned (stick-bottom +
        // stop guard): the reader starts out following the tail. The
        // empty-draft column has no scroller and follows nothing.
        st.follow_tail = st.messages_scroller_session.is_some();
        st.messages_viewport_h = Some(h);
        if measured_viewport_h(Some(h)).is_some() {
            tx.scroll_key_to(BOTTOM_SPACER_KEY, h);
        }
        return;
    }
    match st.messages_viewport_h {
        Some(old) if (old - h).abs() <= 0.5 => tx.live_only(),
        Some(_) => st.messages_viewport_h = Some(h),
        None => {
            st.messages_viewport_h = Some(h);
            if measured_viewport_h(Some(h)).is_some() {
                tx.scroll_key_to(BOTTOM_SPACER_KEY, h);
            }
        }
    }
}

/// Key of the last user item in a transcript.
fn last_user_key(items: &[Item]) -> Option<String> {
    items.iter().rev().find_map(|it| match it {
        Item::User { key, .. } => Some(key.clone()),
        _ => None,
    })
}

/// Pure send-anchor target: the newest user item, only once it differs
/// from the one that was last before the send (i.e. the sent message has
/// been folded in). `None` while the send is still in flight.
fn send_anchor_target(items: &[Item], prev_last_user: Option<&str>) -> Option<String> {
    let last = last_user_key(items)?;
    (Some(last.as_str()) != prev_last_user).then_some(last)
}

/// Resolve a pending send anchor: scroll the new user row to the top
/// (`Tx::scroll_key_to`) and release bottom-follow so the streaming
/// reply grows below without chasing. Manual scroll stays free (wheel to
/// the end re-arms stick-bottom per Rune). Gives up after 15 s.
///
/// Session binding: an anchor armed in another session is neither
/// consumed nor scrolled against the current transcript (no stick-bottom
/// release either) — it stays armed for its own session and expires at
/// 15 s. Deliberate switch paths (`new_chat`, `open_session_by_id`) clear
/// it outright; this check is the backstop for switches they miss.
fn try_send_anchor(s: &mut State, tx: &mut Tx) {
    let Some((prev, bound, armed)) = s.send_anchor.clone() else {
        return;
    };
    if s.clock_t - armed > 15.0 {
        s.send_anchor = None;
        return;
    }
    if let Some(bound) = bound.as_deref() {
        if !matches!(s.cur(), Some(x) if x.id == bound) {
            return;
        }
    }
    let target = s
        .cur()
        .and_then(|x| send_anchor_target(&x.items, prev.as_deref()));
    if let Some(key) = target {
        // The scroller is keyed per session (see `messages_scroller_key`);
        // releasing the plain `"messages"` key would miss it and the next
        // layout would pin the anchored transcript back to the bottom.
        let scroller_key = s
            .cur()
            .map(|x| messages_scroller_key(&x.id))
            .unwrap_or_else(|| "messages".to_string());
        tx.release_stick_bottom(scroller_key);
        tx.scroll_key_to(format!("urow/{key}"), SEND_ANCHOR_GAP);
        s.send_anchor = None;
        // The anchored reader is deliberately not following the tail:
        // the turn-end landing in `poll` must not yank them back down
        // when this reply finishes.
        s.follow_tail = false;
    }
}

// ---------------------------------------------------------------- transcript window
//
// Client-only lazy rendering: `Session.visible_from` bounds the slice the
// view builds. The daemon payload and the parsed `items` vec are unchanged;
// only the built `El` subtree is capped, so a long chat mounts ~one window
// (plus chrome) instead of every row's markdown spans.

/// Items kept in the initial tail window (and per expand step).
const TRANSCRIPT_WINDOW_ITEMS: usize = 60;
/// One `expand_earlier` step, in items before the user-boundary snap.
const LOAD_EARLIER_STEP_ITEMS: usize = 60;
/// Re-anchor gap after an expansion: the previously-first row lands this
/// far below the viewport top — the sentinel button's own height, so the
/// row the reader was looking at stays put when earlier rows insert above.
const LOAD_EARLIER_ANCHOR_GAP: f32 = 32.0;
/// Near-top band (reported scroll offset) that auto-expands the window on
/// manual scroll. Kept inside the sentinel pill's own height band so the
/// pill stays pressable while the reader is merely approaching the top;
/// only arriving essentially at the very top auto-expands.
const LOAD_EARLIER_NEAR_TOP_OFFSET: f32 = 16.0;

/// Snap `target` down to the greatest user-item index at/before it, or 0
/// when no user item sits there (the full transcript then renders).
fn snap_window_to_user(items: &[Item], target: usize) -> usize {
    if target == 0 || items.is_empty() {
        return 0;
    }
    let upper = target.min(items.len() - 1);
    (0..=upper)
        .rev()
        .find(|&i| matches!(items[i], Item::User { .. }))
        .unwrap_or(0)
}

/// Initial window start for a transcript of `items.len()`: the last user
/// boundary at/before `len − keep` (snapping down keeps the turn that
/// straddles the cut whole, so the window holds at least `keep` items
/// unless no user boundary exists, or the transcript already fits).
fn transcript_window_start(items: &[Item], keep: usize) -> usize {
    if items.len() <= keep {
        return 0;
    }
    snap_window_to_user(items, items.len() - keep)
}

/// Next window start after expanding backwards `step` items from `from`:
/// the previous user boundary at/before `from − step`, or 0 at the top.
/// Always < `from` when `from > 0` and `step > 0`; 0 is a fixed point.
fn expanded_window_start(items: &[Item], from: usize, step: usize) -> usize {
    let from = from.min(items.len());
    if from == 0 || step == 0 {
        return from;
    }
    snap_window_to_user(items, from - step.min(from))
}

/// Clamped window start for a session (a stale `visible_from` past the
/// end — items rebuilt shorter — reads as the empty/full boundary).
fn window_from(ses: &Session) -> usize {
    ses.visible_from.min(ses.items.len())
}

/// The slice the transcript view builds for `ses`.
fn window_items(ses: &Session) -> &[Item] {
    &ses.items[window_from(ses)..]
}

/// Window-relative index of absolute `idx` (enter-delay stagger, run
/// scans); saturates for an index before the window.
fn window_rel_idx(ses: &Session, idx: usize) -> usize {
    idx.saturating_sub(window_from(ses))
}

/// Element key of the row `message_view`/`tool_group_view` builds for an
/// item — the anchor target for the row currently first in the window.
fn item_row_key(item: &Item) -> String {
    match item {
        Item::Date(d) => format!("date/{d}"),
        Item::User { key, .. } => format!("urow/{key}"),
        Item::Assistant { key, .. } => format!("arow/{key}"),
        Item::Relay { key, .. } => key.clone(),
        Item::Tool { key, .. } => key.clone(),
        Item::Notice { key, .. } => format!("nrow/{key}"),
    }
}

/// Whether `stream-inner` carries REFLOW this frame (F4): while a
/// turn streams, animating the whole window's re-layout on every
/// token is pure cost; settled rows keep their own entrance
/// transitions, and the container reflows only when nothing streams.
fn stream_reflow_on(ses: Option<&Session>) -> bool {
    ses.is_none_or(|x| x.streaming_turn.is_none())
}

/// Whether the reported scroll offset sits at the bottom landing: the
/// padded guard position `max − spacer − 16` (the stream column's bottom
/// padding), with the jump-button's 1.5 pt epsilon. A deflated spacer
/// (height 0) and a transcript that fits the viewport (`max` 0) both read
/// as at-bottom.
fn scroll_at_bottom(s: &State) -> bool {
    let spacer_h = if s.spacer_deflated && s.send_anchor.is_none() {
        0.0
    } else {
        bottom_spacer_height(s.messages_viewport_h)
    };
    let pos = s.scroll_pos.lock().map(|g| *g).unwrap_or_default();
    pos.offset[1] >= pos.max[1] - spacer_h - 16.0 - 1.5
}

/// Whether a send should arm the scroll anchor (and re-inflate the
/// spacer), captured against the last reported scroll position before
/// the send mutates anything: only a reader pinned at the bottom of a
/// transcript that actually overflows the viewport gets the
/// jump-to-my-message landing. The overflow test subtracts the
/// effective spacer the same way `scroll_at_bottom` does — with the
/// spacer inflated `max` is positive even for a fitting transcript,
/// so the real-content overflow is `max − spacer − 16` (the guard
/// landing offset), gated by the same 1.5 pt epsilon. Scrolled-up
/// readers, fitting transcripts and a brand-new draft (no bound
/// session/scroller yet) never arm: the view stays exactly where it
/// is and the reply streams in due course.
fn send_anchor_should_arm(s: &State) -> bool {
    let Some(cur_id) = s.cur().map(|x| x.id.clone()) else {
        return false;
    };
    if s.messages_scroller_session.as_deref() != Some(cur_id.as_str()) {
        return false;
    }
    if !scroll_at_bottom(s) {
        return false;
    }
    let spacer_h = if s.spacer_deflated && s.send_anchor.is_none() {
        0.0
    } else {
        bottom_spacer_height(s.messages_viewport_h)
    };
    let pos = s.scroll_pos.lock().map(|g| *g).unwrap_or_default();
    pos.max[1] - spacer_h - 16.0 > 1.5
}

/// Whether a send anchor is armed for the session currently shown (an
/// unbound anchor applies everywhere; one bound to another session does
/// not block this transcript's expands).
fn send_anchor_pending_for_current(s: &State) -> bool {
    let Some((_, bound, _)) = &s.send_anchor else {
        return false;
    };
    match bound {
        None => true,
        Some(id) => s.cur().is_some_and(|x| &x.id == id),
    }
}

/// Expand the current session's transcript window one step backwards and
/// re-anchor in the same `Tx`, so the reader's place does not jump when
/// earlier rows insert above it. While a send anchor for this session is
/// pending the expansion yields entirely (that glide owns the viewport).
/// When pinned at the bottom the re-anchor targets the bottom spacer's
/// guard landing instead of the first-old row: the guard landing has
/// already detached stick-bottom, so an insertion above would otherwise
/// leave the numeric offset unchanged while the latest rows slide a
/// window-height below the viewport.
fn expand_earlier(s: &mut State, tx: &mut Tx) {
    let pinned = scroll_at_bottom(s);
    let yield_to_send_anchor = send_anchor_pending_for_current(s);
    let first_old_key = {
        let Some(ses) = s.cur_mut() else {
            return;
        };
        let from = window_from(ses);
        if from == 0 {
            return;
        }
        let first_old_key = item_row_key(&ses.items[from]);
        let new_from = expanded_window_start(&ses.items, from, LOAD_EARLIER_STEP_ITEMS);
        if new_from == from {
            return;
        }
        ses.visible_from = new_from;
        first_old_key
    };
    if yield_to_send_anchor {
        return;
    }
    if pinned {
        let guard_vh =
            measured_viewport_h(s.messages_viewport_h).unwrap_or(BOTTOM_SPACER_FALLBACK_VIEWPORT_H);
        tx.scroll_key_to(BOTTOM_SPACER_KEY, guard_vh);
    } else {
        tx.scroll_key_to(first_old_key, LOAD_EARLIER_ANCHOR_GAP);
    }
}

/// Auto-expand trigger, run from `poll`: a manual scroll into the
/// near-top band expands one window step (re-anchored by
/// `expand_earlier`). Programmatic motion (anchor glides, stick landings)
/// never fires it, the bottom landing never fires it, and the latch holds
/// it to one step per arrival at the top — the anchor glide reports
/// programmatic offsets, and the latch clears only once the reported
/// offset leaves the band. Returns true when the window moved.
fn maybe_auto_expand_earlier(s: &mut State, tx: &mut Tx) -> bool {
    if s.page != Page::Chat {
        return false;
    }
    let Some(cur_id) = s.cur().map(|x| x.id.clone()) else {
        return false;
    };
    let Some(ses) = s.cur() else {
        return false;
    };
    if window_from(ses) == 0 {
        s.earlier_auto_latched = false;
        return false;
    }
    // The shared scroll-pos cell is only this session's once its scroller
    // has laid out; before that it may still carry the previous session.
    if s.messages_scroller_session.as_deref() != Some(cur_id.as_str()) {
        return false;
    }
    let pos = s.scroll_pos.lock().map(|g| *g).unwrap_or_default();
    if pos.offset[1] > LOAD_EARLIER_NEAR_TOP_OFFSET {
        s.earlier_auto_latched = false;
        return false;
    }
    if s.earlier_auto_latched || scroll_was_programmatic(s) || send_anchor_pending_for_current(s) {
        return false;
    }
    if scroll_at_bottom(s) {
        return false;
    }
    let before = ses.visible_from;
    expand_earlier(s, tx);
    let moved = s.cur().is_some_and(|x| x.visible_from != before);
    if moved {
        s.earlier_auto_latched = true;
    }
    moved
}

/// Quiet sentinel at the top of a windowed transcript: one 32 px pill that
/// expands the window a step. Auto-expand covers scroll-to-top; the pill
/// is the discoverable/precise path (and the test handle).
fn load_earlier_view(sid: &str) -> El {
    // Left-aligned in the transcript column, never centred: at the top of
    // the transcript a centred pill would sit under the floating centre
    // bot pill overlay and could not be pressed.
    row()
        .key(format!("load-earlier-row/{sid}"))
        .w_full()
        .justify_start()
        .child(
            el().key(format!("load-earlier/{sid}"))
                .role("button")
                .label("Load earlier messages".to_string())
                .h(LOAD_EARLIER_ANCHOR_GAP)
                .px(14.0)
                .center()
                .radius(16.0)
                .fill(c("#1a1a1a"))
                .border(1.0, c(BORDER3))
                .hover_fill(c(SURFACE2))
                .press_scale(0.97)
                .motion(motion::SNAP)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .on_press(move |st: &mut State, tx: &mut Tx| expand_earlier(st, tx))
                .child(
                    text("Load earlier messages".to_string())
                        .font(body(13.0, 400.0))
                        .color(c(TEXT2)),
                ),
        )
}

/// Stop the current session's running turn (composer Stop slot).
fn stop_turn(s: &mut State, sid: &str) {
    if s.demo {
        if let Some(ses) = s.session_mut(sid) {
            ses.status = "idle".into();
            ses.streaming_turn = None;
            ses.run_started_t = None;
        }
        s.demo_reply = None;
    } else {
        let _ = send_op(s, serde_json::json!({ "type": "cancel", "session": sid }));
    }
}

/// The composer's one trailing slot, derived from real draft/running
/// state (build debt M13): running → Stop, otherwise Send. There is no
/// Mic state (M-C1): the app has no voice-input path, so the old labelled
/// no-op mic button is gone — an empty draft shows the same Send arrow
/// dimmed and truly disabled (no role, no press), never a fake control.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SlotKind {
    Send,
    Stop,
}

fn slot_state(has_draft: bool, running: bool) -> SlotKind {
    let _ = has_draft; // Send either way when idle; armed-ness is has_draft.
    if running {
        SlotKind::Stop
    } else {
        SlotKind::Send
    }
}

/// Demo replies are scheduled on the poll clock (`clock_t`, stamped every poll).
fn schedule_demo_reply(s: &mut State) {
    let idx = s.demo_reply_idx % DEMO_REPLIES.len();
    s.demo_reply_idx += 1;
    let at = s.clock_t + 1.4;
    s.demo_reply = Some((at, DEMO_REPLIES[idx].to_string()));
}

fn approve(s: &mut State, approval_id: &str, decision: &str, session_id: &str) {
    if s.demo {
        if let Some(ses) = s.session_mut(session_id) {
            let taken: Vec<Approval> = ses
                .approvals
                .drain(..)
                .filter(|a| a.id == approval_id)
                .collect();
            if let Some(a) = taken.first() {
                let word = match decision {
                    "approve_once" => a.primary.clone().unwrap_or_else(|| "Approved".into()),
                    "approve_for_session" => "Approved for session".into(),
                    _ => "Denied".into(),
                };
                ses.items.push(Item::Notice {
                    key: format!("notice/approval-{approval_id}-{decision}"),
                    kind: "approval".into(),
                    title: word,
                    detail: a.summary.clone(),
                });
                ses.status = "running".into();
                schedule_demo_reply(s);
            }
        }
        return;
    }
    let _ = send_op(
        s,
        serde_json::json!({
            "type": "approve", "approval": approval_id, "decision": decision
        }),
    );
}

fn edit_first(s: &mut State, approval: &Approval) {
    // Park the summary in the composer so the user can tweak and send-overwrite.
    s.draft = TextEdit::new(approval.summary.replace('\n', " — "));
}

fn begin_edit(s: &mut State, item_key: &str) {
    let cur = match s.cur() {
        Some(x) => x,
        None => return,
    };
    for it in &cur.items {
        if it.key() == item_key {
            if let Item::User { text, .. } = it {
                s.edit_draft = TextEdit::new(text.clone());
                s.editing = Some(item_key.to_string());
                return;
            }
        }
    }
}

fn save_edit(s: &mut State, session_id: &str, item_key: &str) {
    let text = s.edit_draft.text.trim().to_string();
    s.editing = None;
    if text.is_empty() {
        return;
    }
    let (turn, old_ok) = {
        let ses = match s.session_mut(session_id) {
            Some(x) => x,
            None => return,
        };
        let mut found: Option<(String, bool)> = None;
        let mut edited_idx: Option<usize> = None;
        for (idx, it) in ses.items.iter_mut().enumerate() {
            if it.key() == item_key {
                if let Item::User { turn, text: t, .. } = it {
                    found = Some((turn.clone(), true));
                    *t = text.clone();
                    edited_idx = Some(idx);
                }
            }
        }
        if let Some(idx) = edited_idx {
            ses.bump_rev(idx);
        }
        match found {
            Some((turn, ok)) => (turn, ok),
            None => return,
        }
    };
    let _ = old_ok;
    if s.demo {
        return;
    }
    s.suppress_edit = Some((turn.clone(), text.clone()));
    let _ = send_op(
        s,
        serde_json::json!({
            "type": "edit_message", "session": session_id, "turn": turn, "text": text,
            "idempotency_key": uid(), "options": {}
        }),
    );
}

fn submit_secret(s: &mut State, session_id: &str, req: &SecretReq, value: Option<String>) {
    if s.demo {
        s.secret_drafts.retain(|(id, _)| id != &req.id);
        if let Some(ses) = s.session_mut(session_id) {
            ses.secrets.retain(|x| x.id != req.id);
            ses.items.push(Item::Notice {
                key: format!("notice/secret-demo-{}", req.id),
                kind: "secret".into(),
                title: if value.is_some() {
                    "Secret stored in the vault (demo)".into()
                } else {
                    "Secret request declined".into()
                },
                detail: "The value itself is never shown in chat or logged.".into(),
            });
            ses.status = "running".into();
            schedule_demo_reply(s);
        }
        return;
    }
    let hosts = if req.hosts.is_empty() {
        None
    } else {
        Some(req.hosts.clone())
    };
    let _ = send_op(
        s,
        serde_json::json!({
            "type": "submit_secret", "session": session_id, "request": req.id,
            "value": value, "autonomous": hosts.is_some(), "hosts": hosts
        }),
    );
    s.secret_drafts.retain(|(id, _)| id != &req.id);
}

/// What a chat-row delete-slot press does (SB-B2): the first press arms
/// the confirm state on that row; only a second press while armed
/// deletes. Pure so the arm logic is unit-testable without a frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DeleteAction {
    Arm,
    Confirm,
}

fn chat_delete_action(armed: Option<&str>, sid: &str) -> DeleteAction {
    if armed == Some(sid) {
        DeleteAction::Confirm
    } else {
        DeleteAction::Arm
    }
}

/// Deferred-delete Undo window (SB-C2), on the poll clock — the same
/// 5s window shape as Memory's pending forget, so both destructive
/// undos read the same way.
const CHAT_DELETE_UNDO_WINDOW_SECS: f64 = 5.0;

/// Deadline for a chat deleted (confirmed) at poll time `now`. Pure so
/// the window arithmetic is unit-testable without a frame.
fn chat_delete_deadline(now: f64) -> f64 {
    now + CHAT_DELETE_UNDO_WINDOW_SECS
}

/// Ids whose deferred-delete deadline has passed at `now`, sorted so
/// the flush order is deterministic. Pure over the pending map.
fn expired_chat_deletes(pending: &HashMap<String, f64>, now: f64) -> Vec<String> {
    let mut ids: Vec<String> = pending
        .iter()
        .filter(|(_, deadline)| now >= **deadline)
        .map(|(id, _)| id.clone())
        .collect();
    ids.sort();
    ids
}

/// Chat-row delete press (SB-B2 + SB-C2): arm on first press; a second
/// press while armed hides the row locally as a pending delete with a
/// 5s Undo window — no daemon op yet. Selecting another row clears the
/// arm (the sidebar row press handler), as does the confirm itself.
fn press_chat_delete(s: &mut State, sid: &str) {
    match chat_delete_action(s.confirm_delete.as_deref(), sid) {
        DeleteAction::Arm => s.confirm_delete = Some(sid.to_string()),
        DeleteAction::Confirm => {
            s.confirm_delete = None;
            defer_chat_delete(s, sid, s.clock_t);
        }
    }
}

/// Park a confirmed chat delete (SB-C2): record the deadline, move the
/// selection off the row being hidden, and send nothing. The session
/// row stays in `sessions` (the view renders an Undo strip in its
/// place) until the poll tick flushes it or Undo cancels the entry.
fn defer_chat_delete(s: &mut State, sid: &str, now: f64) {
    if s.session(sid).is_none() || s.pending_delete_chats.contains_key(sid) {
        return;
    }
    s.pending_delete_chats
        .insert(sid.to_string(), chat_delete_deadline(now));
    if s.sel == Sel::Session(sid.to_string()) {
        s.sel = Sel::Draft;
    }
}

/// Undo a pending chat delete (SB-C2): drop the pending entry so the
/// row reappears exactly as it was. No daemon op has been sent for a
/// pending delete and none is sent here. Returns true when an entry
/// was cancelled (false once the window has flushed).
fn undo_chat_delete(s: &mut State, sid: &str) -> bool {
    s.pending_delete_chats.remove(sid).is_some()
}

/// Poll-tick flush for deferred chat deletes (SB-C2): every entry past
/// its deadline becomes the real delete (daemon op + local removal);
/// entries whose session vanished some other way are pruned silently.
/// The op is sent BEFORE the pending entry is dropped: only a
/// successful send (demo counts as sent — there is no daemon) removes
/// the pending entry and the row. A failed send keeps the entry —
/// its deadline is already past, so the next tick retries, mirroring
/// the memory-forget flush requeue in `library.rs`. Returns true when
/// any expired entry was processed this tick (flushed, or kept for
/// retry), so `poll` can mark the frame changed / animated like any
/// other fold.
fn flush_expired_chat_deletes(s: &mut State, now: f64) -> bool {
    s.pending_delete_chats
        .retain(|id, _| s.sessions.iter().any(|x| &x.id == id));
    let expired = expired_chat_deletes(&s.pending_delete_chats, now);
    let mut flushed = false;
    for sid in expired {
        if delete_chat(s, &sid) {
            s.pending_delete_chats.remove(&sid);
        }
        flushed = true;
    }
    flushed
}

/// The real chat delete, reached only from the SB-C2 flush: send the
/// daemon op (unless demo) and, only once it is sent, drop the
/// session locally. Returns false when the op could not be sent, so
/// the caller keeps the pending delete for the next tick's retry.
fn delete_chat(s: &mut State, sid: &str) -> bool {
    if !s.demo
        && !send_op(
            s,
            serde_json::json!({ "type": "delete_chat", "session": sid }),
        )
    {
        return false;
    }
    if s.confirm_delete.as_deref() == Some(sid) {
        s.confirm_delete = None;
    }
    s.sessions.retain(|x| x.id != sid);
    if s.sel == Sel::Session(sid.to_string()) {
        s.sel = Sel::Draft;
    }
    true
}

// ---------------------------------------------------------------- view helpers

fn rich_text(source: &str, color: Color, style: rune::TextStyle) -> El {
    // Paragraphs: each becomes a wrapping row of word spans. Plain
    // @mentions inherit the body colour (M-B2) — no blue span.
    let mut out = col().key("rich").w_full().gap(8.0);
    let mut any = false;
    for para in source.split('\n') {
        any = true;
        let mut row = row().key("rich-line").w_full().flex_wrap().gap(0.0);
        if para.is_empty() {
            row = row.child(text(" ".to_string()).font(style).color(color));
        }
        for word in para.split_inclusive(' ') {
            row = row.child(text(word.to_string()).font(style).color(color).shrink());
        }
        out = out.child(row);
    }
    if !any {
        out = out.child(text(source.to_string()).font(style).color(color).w_full());
    }
    out
}

/// Parse a wot-to-wot delivery out of a user turn's text. The daemon
/// prepends exactly `From @<bot>: ` when it hands one wot's words to
/// another (`daemon.rs::deliver`); the event carries no sender field, so
/// this anchored prefix parse (bot-name charset per AGENTS.md:
/// `[a-z0-9][a-z0-9_-]{0,31}`) is the only signal. Returns
/// `(sender, body)`.
///
/// The caller still rejects a sender equal to the session's own bot: a
/// wot never relays to itself, and that keeps a user who literally types
/// the prefix at their own wot from being misread as a relay.
fn parse_relay(text: &str) -> Option<(String, String)> {
    let rest = text.strip_prefix("From @")?;
    let (name, body) = rest.split_once(": ")?;
    let valid = (1..=32).contains(&name.len())
        && name
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
        && name
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-');
    if !valid || body.is_empty() {
        return None;
    }
    Some((name.to_string(), body.to_string()))
}

/// Fold a user-role message into the right item shape: a relay from
/// another wot becomes `Item::Relay`, anything else a plain user item.
fn user_item(
    session_bot: &str,
    key: String,
    turn: String,
    text: String,
    ts_ms: i64,
    reactions: Vec<String>,
) -> Item {
    if let Some((sender, body)) = parse_relay(&text) {
        if sender != session_bot {
            return Item::Relay {
                key,
                sender,
                text: body,
                ts_ms,
            };
        }
    }
    Item::User {
        key,
        turn,
        text,
        reactions,
    }
}

/// Relay divider time word (M-D1, Signature C): `HH:MM` (UTC, like the
/// jobs page's `fmt_ms`) from the message ts, muted next to "messaged
/// you". Absent/zero ts omits the word — never faked.
fn relay_time_label(ts_ms: i64) -> Option<String> {
    if ts_ms <= 0 {
        return None;
    }
    let tod = (ts_ms.div_euclid(1_000)).rem_euclid(86_400);
    Some(format!("{:02}:{:02}", tod / 3_600, (tod % 3_600) / 60))
}

/// Snapshot "Worked N s" (M-D1): whole seconds from turn-start ts to the
/// assistant message's ts (completion for a finished turn), floored at
/// 1s like the live meta. `None` unless both timestamps are present and
/// ordered — a snapshot from an older daemon simply omits the meta. The
/// live path (`turn_completed` on the poll clock) is unchanged.
fn snapshot_worked_s(start_ts_ms: i64, end_ts_ms: i64) -> Option<u64> {
    if start_ts_ms <= 0 || end_ts_ms < start_ts_ms {
        return None;
    }
    Some((((end_ts_ms - start_ts_ms) / 1_000) as u64).max(1))
}

/// Whole elapsed seconds on the poll clock (floored, never negative).
fn elapsed_secs(started: f64, now: f64) -> u64 {
    (now - started).max(0.0) as u64
}

/// Thinking-row label (M-B3): the honest live verb plus elapsed seconds
/// from the run-start stamp — `"Working · 3s"`. With no stamp (the
/// running fold has not been stamped yet) the bare verb shows.
fn thinking_label(verb: &str, run_started_t: Option<f64>, now: f64) -> String {
    match run_started_t {
        Some(started) => format!("{verb} · {}s", elapsed_secs(started, now)),
        None => verb.to_string(),
    }
}

/// True when `items[idx]` opens a wot reply run: an assistant item
/// whose preceding non-tool item is not itself an assistant item.
/// Tool rows inside a turn do not restart the run. Grouping only —
/// it bounds the run whose closing "Worked N s" meta (and tool count)
/// renders at the run's last assistant item; no leader face renders.
fn assistant_run_start(items: &[Item], idx: usize) -> bool {
    if !matches!(items.get(idx), Some(Item::Assistant { .. })) {
        return false;
    }
    let mut i = idx;
    while i > 0 {
        i -= 1;
        match &items[i] {
            Item::Tool { .. } => continue,
            Item::Assistant { .. } => return false,
            _ => return true,
        }
    }
    true
}

/// True when `items[idx]` closes a wot reply run: an assistant
/// item with no later assistant item before the next non-tool break.
/// The finished "Worked N s" meta line renders only here.
fn assistant_run_last(items: &[Item], idx: usize) -> bool {
    if !matches!(items.get(idx), Some(Item::Assistant { .. })) {
        return false;
    }
    let mut i = idx + 1;
    while i < items.len() {
        match &items[i] {
            Item::Tool { .. } => i += 1,
            Item::Assistant { .. } => return false,
            _ => return true,
        }
    }
    true
}

// --- Latest run: working avatar + message actions (Claude-style) -------

/// Index of the first item of the latest wot activity run: the first
/// assistant/tool item after the last user/relay turn boundary. `None`
/// when nothing has answered the latest user turn yet.
fn latest_run_start(items: &[Item]) -> Option<usize> {
    let boundary = items
        .iter()
        .rposition(|it| matches!(it, Item::User { .. } | Item::Relay { .. }))
        .map(|i| i + 1)
        .unwrap_or(0);
    (boundary..items.len())
        .find(|&i| matches!(items[i], Item::Assistant { .. } | Item::Tool { .. }))
}

/// Assistant item keys and texts of the latest run (from its start to the
/// end of the transcript), in order.
fn latest_run_texts(items: &[Item]) -> Vec<(String, String)> {
    let Some(start) = latest_run_start(items) else {
        return Vec::new();
    };
    items[start..]
        .iter()
        .filter_map(|it| match it {
            Item::Assistant { key, text, .. } => Some((key.clone(), text.clone())),
            _ => None,
        })
        .collect()
}

/// Muted relative time for the action row; `None` when the ts is unknown
/// (`<= 0`), so the row omits it instead of inventing one.
fn rel_time(ts_ms: i64, now_ms: i64) -> Option<String> {
    if ts_ms <= 0 {
        return None;
    }
    let secs = (now_ms - ts_ms).max(0) / 1000;
    Some(if secs < 60 {
        "Just now".to_string()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    })
}

/// Like / dislike toggle stored in `expanded` as `like/{key}` /
/// `dislike/{key}`; the two are mutually exclusive.
fn toggle_reaction(set: &mut HashSet<String>, key: &str, like: bool) {
    let (on, off) = if like {
        (format!("like/{key}"), format!("dislike/{key}"))
    } else {
        (format!("dislike/{key}"), format!("like/{key}"))
    };
    set.remove(&off);
    if !set.remove(&on) {
        set.insert(on);
    }
}

/// The bot's own face once, leading the latest run (or the pending
/// thinking row). Working: the blob itself breathes (scale loop, fps 30)
/// with widened eyes; finished: the plain face. The blob is the only
/// living signal — no ornament orbit around it.
fn latest_avatar_view(
    bot: Option<&Bot>,
    working: bool,
    expr: Expr,
    settle: u32,
    accent_hex: &str,
) -> El {
    let face = match bot {
        Some(b) => avatar_with(b, 28.0, 0, working, expr, settle),
        None => el()
            .key("latest-face-fallback")
            .size(28.0, 28.0)
            .radius(14.0)
            .fill(c(accent_hex)),
    };
    let slot = el().key("latest-avatar-slot").size(36.0, 36.0).shrink();
    // F4: no wrapper scale loop — `avatar_with` already breathes this
    // face whenever it is animated (28px + working/non-idle), and two
    // 30fps loops on the same face only added wakeups. The static
    // wrapper keeps one node path either way.
    let face_wrap = el().key("latest-face").absolute(4.0, 4.0).size(28.0, 28.0);
    let slot = slot.child(face_wrap.child(face));
    row()
        .key("latest-avatar-row")
        .w_full()
        .justify_start()
        .ml(-4.0)
        .transition(enter_snap())
        .enter_in_instant()
        .child(slot)
}

/// Drawn copy icon: two overlapping outlined rounded squares (16 px).
fn copy_icon(key: &str, colour: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .child(
            el().key(format!("{key}-back"))
                .absolute(1.0, 1.0)
                .size(9.0, 10.0)
                .radius(2.5)
                .border(1.5, c(colour)),
        )
        .child(
            el().key(format!("{key}-front"))
                .absolute(5.5, 5.0)
                .size(9.0, 10.0)
                .radius(2.5)
                .fill(c(APP_BG))
                .border(1.5, c(colour)),
        )
}

/// Drawn thumb (16 px): cuff + palm + raised thumb; `down` turns it
/// over. Active is filled ("expressed"), resting is outlined.
fn thumb_icon(key: &str, colour: &str, active: bool, down: bool) -> El {
    let part = |k: &str, x: f32, y: f32, w: f32, h: f32, r: f32| {
        let e = el()
            .key(format!("{key}-{k}"))
            .absolute(x, y)
            .size(w, h)
            .radius(r);
        if active {
            e.fill(c(colour))
        } else {
            e.border(1.5, c(colour))
        }
    };
    let mut icon = el()
        .key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .child(part("cuff", 0.5, 7.0, 3.5, 8.0, 1.0))
        .child(part("thumb", 6.0, 0.5, 4.0, 7.5, 2.0).rotate(0.3))
        .child(part("palm", 5.0, 6.5, 10.0, 8.5, 2.5));
    if down {
        icon = icon.rotate(std::f32::consts::PI);
    }
    icon
}

fn action_button(
    key: String,
    label: &str,
    icon: El,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label.to_string())
        .size(28.0, 28.0)
        .center()
        .radius(8.0)
        .hover_fill(c(SURFACE))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(on_press)
        .child(icon)
}

/// Claude-style quiet action row under the latest finished run: Copy
/// (real clipboard via `Tx::copy_then`), Like / Dislike toggles and the
/// muted relative time when the message ts is known.
fn message_actions_view(s: &State, ses: &Session) -> Option<El> {
    let texts = latest_run_texts(window_items(ses));
    let (last_key, _) = texts.last()?.clone();
    let copy_text = texts
        .iter()
        .map(|(_, t)| t.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let liked = s.expanded.contains(&format!("like/{last_key}"));
    let disliked = s.expanded.contains(&format!("dislike/{last_key}"));
    let copied = s.expanded.contains(&format!("copied/{last_key}"));
    let ck = last_key.clone();
    let copy_btn = action_button(
        format!("act-copy/{last_key}"),
        if copied { "Copied" } else { "Copy" },
        if copied {
            text("Copied")
                .key("act-copied")
                .font(body(12.0, 500.0))
                .color(c(TEXT2))
        } else {
            copy_icon("act-copy-icon", TEXT3)
        },
        move |_st: &mut State, tx: &mut Tx| {
            let k = ck.clone();
            tx.copy_then(
                copy_text.clone(),
                move |st: &mut State, res, _tx: &mut Tx| {
                    if res.is_ok() {
                        st.expanded.insert(format!("copied/{k}"));
                    }
                },
            );
        },
    );
    let copy_btn = if copied { copy_btn.w(56.0) } else { copy_btn };
    let lk = last_key.clone();
    let like_btn = action_button(
        format!("act-like/{last_key}"),
        "Like",
        thumb_icon(
            "act-like-icon",
            if liked { TEXT } else { TEXT3 },
            liked,
            false,
        ),
        move |st: &mut State, _tx: &mut Tx| toggle_reaction(&mut st.expanded, &lk, true),
    );
    let dk = last_key.clone();
    let dislike_btn = action_button(
        format!("act-dislike/{last_key}"),
        "Dislike",
        thumb_icon(
            "act-dislike-icon",
            if disliked { TEXT } else { TEXT3 },
            disliked,
            true,
        ),
        move |st: &mut State, _tx: &mut Tx| toggle_reaction(&mut st.expanded, &dk, false),
    );
    let mut r = row()
        .key("message-actions")
        .gap(2.0) // 28 px hit slots around 16 px icons: 14 px visual gap
        .center_y()
        .ml(-6.0)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(0.08)
        .child(copy_btn)
        .child(like_btn)
        .child(dislike_btn);
    let ts = ses.msg_ts.get(&last_key).copied().unwrap_or(0);
    if let Some(word) = rel_time(ts, now_ms()) {
        r = r.child(
            text(word)
                .key("act-time")
                .ml(6.0)
                .font(body(12.0, 400.0))
                .color(c(TEXT3)),
        );
    }
    Some(
        row()
            .key("message-actions-row")
            .w_full()
            .justify_start()
            .child(r),
    )
}

// --- Living sidebar: per-wot activity from real state ------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BotActivity {
    Thinking,
    Tool,
    Editing,
    Memory,
    NeedsApproval,
    Error,
}

/// Activity class of a running tool label.
fn tool_activity_kind(label: &str) -> BotActivity {
    match tool_name_of(label) {
        "write" | "edit" | "patch" => BotActivity::Editing,
        "memory" | "skill" => BotActivity::Memory,
        _ => BotActivity::Tool,
    }
}

/// A wot's live activity, derived ONLY from real state: its loaded
/// sessions (running tool row, streaming turn, approvals, paused reason)
/// and, for wots whose sessions are not loaded, the aggregated
/// `Bot.status` from the daemon's session list. `None` = idle (the
/// static row). The verb is `Some` only when it is actually known.
fn bot_activity(bot_status: &str, sessions: &[&Session]) -> Option<(BotActivity, Option<String>)> {
    for ses in sessions {
        if !ses.approvals.is_empty() || ses.status == "awaiting_approval" {
            return Some((BotActivity::NeedsApproval, Some("Needs approval".into())));
        }
        if ses.status == "paused" {
            let needs = ses
                .paused_reason
                .as_deref()
                .is_some_and(|r| r.starts_with("needs_approval"));
            return Some(if needs {
                (BotActivity::NeedsApproval, Some("Needs approval".into()))
            } else {
                (BotActivity::Error, None)
            });
        }
    }
    for ses in sessions {
        if ses.status != "running" {
            continue;
        }
        if let Some(label) = running_tool_label(ses) {
            let kind = tool_activity_kind(label);
            let verb = match kind {
                BotActivity::Editing => "Editing file…".to_string(),
                BotActivity::Memory if tool_name_of(label) == "memory" => {
                    if memory_label_saves(label) {
                        "Saving memory…".into()
                    } else {
                        "Recalling memory…".into()
                    }
                }
                BotActivity::Memory => "Using a skill…".into(),
                _ => match tool_name_of(label) {
                    "glob" | "grep" | "search" | "find" | "search_files" | "find_files" => {
                        "Searching folders…".into()
                    }
                    _ => format!("{}…", tool_step_phrase(label)),
                },
            };
            return Some((kind, Some(verb)));
        }
        if ses.streaming_turn.is_some() {
            return Some((BotActivity::Thinking, Some("Writing…".into())));
        }
        return Some((BotActivity::Thinking, Some("Thinking…".into())));
    }
    match bot_status {
        "running" => Some((BotActivity::Thinking, Some("Working…".into()))),
        "awaiting_approval" => Some((BotActivity::NeedsApproval, Some("Needs approval".into()))),
        "paused" => Some((BotActivity::Error, None)),
        _ => None,
    }
}

/// Sidebar row dot colour for a known activity: static, never animated
/// (the breathing blob face is the row's only living signal). Working
/// kinds use this wot's own accent; needs-approval amber; error red.
fn activity_dot_fill(kind: BotActivity, accent_hex: &str) -> Color {
    match kind {
        BotActivity::Thinking | BotActivity::Tool | BotActivity::Editing | BotActivity::Memory => {
            c(accent_hex)
        }
        BotActivity::NeedsApproval => c(AMBER),
        BotActivity::Error => c(RED),
    }
}

// --- Tool activity groups (Claude-style grouped steps) -----------------
//
// The fold stores a tool call as one `label` string: `"{tool} {args}"`
// where args is the raw JSON arguments (or a bare string argument).
// All grouping/phrasing below derives from that label at render time —
// no new fold fields.

const TOOL_FILENAME_MAX: usize = 40;
const TOOL_COMMAND_MAX: usize = 48;
const TOOL_ARGS_SHOWN_MAX: usize = 600;

/// First whitespace-delimited token of a tool label (the tool name).
fn tool_name_of(label: &str) -> &str {
    label.split_whitespace().next().unwrap_or("")
}

/// The args remainder of a tool label (everything after the tool name).
fn tool_args_of(label: &str) -> &str {
    let trimmed = label.trim_start();
    let name = tool_name_of(trimmed);
    trimmed[name.len()..].trim_start()
}

/// A tool item joins an activity group unless it is pending approval
/// (its call id is in `approval_calls`): approval-pending tools render
/// as their existing approval card, never as a group step.
fn tool_is_groupable(item: &Item, approval_calls: &HashSet<String>) -> bool {
    matches!(item, Item::Tool { call, .. } if !approval_calls.contains(call))
}

/// Ranges of consecutive groupable tool items in `items`. Any non-tool
/// item (assistant text, user, relay, notice, date) breaks a run, and
/// an approval-pending tool both breaks and is excluded from the run.
fn tool_activity_ranges(items: &[Item], approval_calls: &HashSet<String>) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < items.len() {
        if !tool_is_groupable(&items[i], approval_calls) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < items.len() && tool_is_groupable(&items[i], approval_calls) {
            i += 1;
        }
        ranges.push((start, i));
    }
    ranges
}

/// Middle-truncate to at most `max` chars total (head + "…" + tail).
fn middle_truncate(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if max == 1 {
        return "\u{2026}".to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    if max < 4 {
        return chars[..max].iter().collect();
    }
    let keep = max - 1;
    let head = keep.div_ceil(2);
    let tail = keep - head;
    let mut out: String = chars[..head].iter().collect();
    out.push('\u{2026}');
    out.extend(&chars[chars.len() - tail..]);
    out
}

/// Last path segment of a file path (either separator), middle-truncated.
fn display_filename(path: &str) -> String {
    let clean = path.trim().trim_end_matches(['/', '\\']);
    let base = clean.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let base = if base.is_empty() { clean } else { base };
    middle_truncate(base, TOOL_FILENAME_MAX)
}

/// JSON-object string field lookup in raw args text. A bare JSON string
/// argument is its own value. Non-string or missing fields are skipped.
fn arg_string_field(args: &str, fields: &[&str]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(args.trim()).ok()?;
    match &value {
        serde_json::Value::Object(map) => {
            for field in fields {
                if let Some(serde_json::Value::String(s)) = map.get(*field) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
            None
        }
        serde_json::Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => None,
    }
}

/// Bare (non-JSON) argument text, for folds whose args arrived as a raw
/// string (`bash ls -la`, a bare path). JSON objects/arrays return None.
fn arg_bare_text(args: &str) -> Option<String> {
    let trimmed = args.trim();
    if trimmed.is_empty() || trimmed.starts_with('{') || trimmed.starts_with('[') {
        return None;
    }
    if let Ok(serde_json::Value::String(s)) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let s = s.trim().to_string();
        return if s.is_empty() { None } else { Some(s) };
    }
    Some(trimmed.to_string())
}

/// Host part of a URL-ish string: strips scheme, userinfo, port, path.
fn host_of_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let after_scheme = trimmed.split("://").last().unwrap_or(trimmed);
    let authority = after_scheme
        .split(['/', ':', '?', '#'])
        .next()
        .unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or(authority).trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

/// Lowercase space-joined words of a snake/kebab name (`search_code` ->
/// `search code`), for humanised tool/server phrases.
fn lower_words(name: &str) -> String {
    name.split(['_', '-'])
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Human gerund step phrase for a tool label (no tool jargon in the
/// label). Tool inventory from the fold: read/write/edit/bash/skill/
/// memory/http/delegate/job/secret, glob/grep/search-like, `mcp__*`,
/// plus the unknown-tool fallback.
fn tool_step_phrase(label: &str) -> String {
    let tool = tool_name_of(label);
    if tool.is_empty() {
        return "Working".to_string();
    }
    let args = tool_args_of(label);
    let bare = arg_bare_text(args);
    let file = arg_string_field(args, &["path", "file", "filename", "file_path", "filepath"])
        .map(|path| display_filename(&path))
        .or_else(|| {
            bare.as_deref()
                .filter(|text| !text.chars().any(|c| c.is_whitespace()))
                .map(display_filename)
        });
    match tool {
        "read" => match file {
            Some(name) => format!("Reading {name}"),
            None => "Reading a file".to_string(),
        },
        "write" | "edit" | "patch" => match file {
            Some(name) => format!("Updating {name}"),
            None => "Updating a file".to_string(),
        },
        "glob" | "grep" | "search" | "find" | "search_files" | "find_files" => {
            "Searching through your folders".to_string()
        }
        "bash" | "shell" => {
            let command =
                arg_string_field(args, &["command", "cmd", "script"]).or_else(|| bare.clone());
            match command {
                Some(raw) => {
                    let first_line = raw.lines().next().unwrap_or("");
                    let compact = first_line.split_whitespace().collect::<Vec<_>>().join(" ");
                    if compact.is_empty() {
                        "Running a shell command".to_string()
                    } else {
                        format!("Running {}", middle_truncate(&compact, TOOL_COMMAND_MAX))
                    }
                }
                None => "Running a shell command".to_string(),
            }
        }
        "skill" => {
            let name = arg_string_field(args, &["name", "skill", "skill_name"])
                .map(|text| middle_truncate(text.trim(), TOOL_FILENAME_MAX));
            let action = arg_string_field(args, &["action", "op", "mode"])
                .unwrap_or_default()
                .to_lowercase();
            match (name, action.contains("load")) {
                (Some(name), true) => format!("Loading skill {name}"),
                (Some(name), false) => format!("Using skill {name}"),
                (None, true) => "Loading a skill".to_string(),
                (None, false) => "Using a skill".to_string(),
            }
        }
        "memory" => "Checking memory".to_string(),
        // Never the query itself: searches can carry private text.
        "websearch" | "web_search" | "websearch_tool" => "Searching the web".to_string(),
        "http" | "fetch" => {
            let host = arg_string_field(args, &["url", "host", "endpoint"])
                .and_then(|url| host_of_url(&url))
                .or_else(|| {
                    bare.as_deref()
                        .filter(|text| !text.chars().any(|c| c.is_whitespace()))
                        .and_then(host_of_url)
                });
            match host {
                Some(host) => format!("Using {}", middle_truncate(&host, TOOL_FILENAME_MAX)),
                None => "Using the web".to_string(),
            }
        }
        "delegate" => {
            let bot = arg_string_field(args, &["bot", "to", "name", "agent", "target"]);
            match bot {
                Some(name) => {
                    let clean = name.trim().trim_start_matches('@').to_string();
                    format!(
                        "Handing off to {}",
                        middle_truncate(&prettify(&clean), TOOL_FILENAME_MAX)
                    )
                }
                None => "Handing off work".to_string(),
            }
        }
        "job" => {
            let name = arg_string_field(args, &["name", "job", "title", "task"])
                .map(|text| middle_truncate(text.trim(), TOOL_FILENAME_MAX));
            match name {
                Some(name) => format!("Working on {name}"),
                None => "Working on a job".to_string(),
            }
        }
        "secret" | "secret_request" | "request_secret" => "Asking for a secret".to_string(),
        "wots" => {
            let action = arg_string_field(args, &["action", "op", "mode"])
                .unwrap_or_default()
                .to_lowercase();
            if action == "create" {
                "Creating a wot".to_string()
            } else {
                "Checking the wots".to_string()
            }
        }
        _ if tool.contains("__") => {
            // `mcp__<server>__<tool>` (and any namespaced tool): server
            // prettified, tool words lowered — `Using Github search code`.
            let namespaced = tool.strip_prefix("mcp__").unwrap_or(tool);
            let mut parts = namespaced.split("__").filter(|part| !part.is_empty());
            let server = parts.next().unwrap_or("");
            let rest: Vec<String> = parts
                .map(lower_words)
                .filter(|text| !text.is_empty())
                .collect();
            let mut humanised = prettify(server);
            if !rest.is_empty() {
                humanised.push(' ');
                humanised.push_str(&rest.join(" "));
            }
            format!(
                "Using {}",
                middle_truncate(&humanised, TOOL_FILENAME_MAX + 16)
            )
        }
        _ => format!(
            "Using {}",
            middle_truncate(&lower_words(tool), TOOL_FILENAME_MAX)
        ),
    }
}

/// One-line intent phrase for a collapsed multi-step tool group: what
/// the wot is doing in human words, never the tool name or a raw
/// command/URL. Pure mapping from the tool label (kind + args), reusing
/// `tool_step_phrase` only for the unknown-tool fallback (which shows
/// the humanised tool name, never its args).
fn tool_intent_phrase(label: &str) -> String {
    let tool = tool_name_of(label);
    if tool.is_empty() {
        return tool_step_phrase(label);
    }
    let args = tool_args_of(label);
    let bare = arg_bare_text(args);
    let file = arg_string_field(args, &["path", "file", "filename", "file_path", "filepath"])
        .map(|path| display_filename(&path))
        .or_else(|| {
            bare.as_deref()
                .filter(|text| !text.chars().any(|c| c.is_whitespace()))
                .map(display_filename)
        });
    let action = arg_string_field(args, &["action", "op", "mode"])
        .unwrap_or_default()
        .to_lowercase();
    let hay = args.to_lowercase();
    match tool {
        "memory" => {
            if action.contains("forget") {
                "Updating memory".to_string()
            } else if ["remember", "save", "share", "block"]
                .iter()
                .any(|a| action.contains(a))
            {
                "Saving to memory".to_string()
            } else {
                "Checking memory".to_string()
            }
        }
        "skill" => {
            if action.contains("rate") {
                "Rating a skill".to_string()
            } else if action.contains("load") || action.contains("use") {
                "Loading a skill".to_string()
            } else if ["create", "patch", "update", "save"]
                .iter()
                .any(|a| action.contains(a))
            {
                "Updating a skill".to_string()
            } else {
                tool_step_phrase(label)
            }
        }
        "read" => match &file {
            Some(name) => format!("Reading {name}"),
            None => "Reading a file".to_string(),
        },
        "write" | "edit" | "patch" => match &file {
            Some(name) => format!("Editing {name}"),
            None => "Editing a file".to_string(),
        },
        "glob" | "grep" | "search" | "find" | "list" | "ls" | "search_files" | "find_files" => {
            "Searching your files".to_string()
        }
        "delegate" => "Handing work to a sub-agent".to_string(),
        "websearch" | "web_search" | "websearch_tool" => "Searching the web".to_string(),
        "job" => "Running a scheduled job".to_string(),
        "task" | "background" => "Running in the background".to_string(),
        "secret" | "secret_request" | "request_secret" => "Using a secret".to_string(),
        "wots" => {
            if action == "create" {
                "Creating a wot".to_string()
            } else {
                "Checking the wots".to_string()
            }
        }
        "bash" | "shell" => {
            let background = serde_json::from_str::<serde_json::Value>(args.trim())
                .ok()
                .and_then(|v| v.get("background").and_then(|b| b.as_bool()))
                .unwrap_or(false);
            if background {
                return "Running in the background".to_string();
            }
            let command = arg_string_field(args, &["command", "cmd", "script"])
                .or_else(|| bare.clone())
                .unwrap_or_else(|| args.to_string());
            let hay = command.to_lowercase();
            let has_word = |word: &str| {
                hay.split(|c: char| c.is_whitespace() || matches!(c, '|' | ';' | '&'))
                    .any(|token| token == word)
            };
            let first = hay.split_whitespace().next().unwrap_or("");
            let script = hay.contains("python")
                || has_word("node")
                || [".py", ".sh", ".js", ".rb"]
                    .iter()
                    .any(|ext| hay.contains(ext));
            if ["weather", "wttr", "open-meteo", "openmeteo", "forecast"]
                .iter()
                .any(|k| hay.contains(k))
            {
                "Checking the weather".to_string()
            } else if ["calendar", "gcal", "ical"].iter().any(|k| hay.contains(k)) {
                "Getting your calendar".to_string()
            } else if ["gmail", "inbox", "imap", "mail."]
                .iter()
                .any(|k| hay.contains(k))
            {
                "Checking your email".to_string()
            } else if first == "date" {
                "Checking the current date and time".to_string()
            } else if has_word("git") {
                if has_word("status") {
                    "Checking Git status".to_string()
                } else {
                    "Working with Git".to_string()
                }
            } else if hay.contains("curl") || hay.contains("wget") {
                "Fetching from the web".to_string()
            } else if script {
                "Running a script".to_string()
            } else if has_word("ls") || has_word("find") || has_word("tree") {
                "Looking through your files".to_string()
            } else {
                "Running a command".to_string()
            }
        }
        "http" | "fetch" => {
            if ["weather", "wttr", "open-meteo", "openmeteo", "forecast"]
                .iter()
                .any(|k| hay.contains(k))
            {
                "Checking the weather".to_string()
            } else if ["calendar", "gcal", "ical"].iter().any(|k| hay.contains(k)) {
                "Getting your calendar".to_string()
            } else if ["gmail", "inbox", "imap", "mail."]
                .iter()
                .any(|k| hay.contains(k))
            {
                "Checking your email".to_string()
            } else {
                "Fetching from the web".to_string()
            }
        }
        _ if tool.starts_with("mcp__") => {
            let namespaced = tool.to_lowercase();
            if ["gmail", "mail", "inbox", "email"]
                .iter()
                .any(|k| namespaced.contains(k))
            {
                "Checking your email".to_string()
            } else if ["calendar", "gcal"].iter().any(|k| namespaced.contains(k)) {
                "Getting your calendar".to_string()
            } else if ["weather", "forecast"]
                .iter()
                .any(|k| namespaced.contains(k))
            {
                "Checking the weather".to_string()
            } else if namespaced.contains("slack") {
                "Checking Slack".to_string()
            } else if namespaced.contains("github") {
                "Checking GitHub".to_string()
            } else if namespaced.contains("notion") {
                "Checking Notion".to_string()
            } else if namespaced.contains("drive") {
                "Looking through your files".to_string()
            } else {
                let server = tool
                    .strip_prefix("mcp__")
                    .unwrap_or(tool)
                    .split("__")
                    .next()
                    .unwrap_or("");
                if server.is_empty() {
                    tool_step_phrase(label)
                } else {
                    format!("Using {}", prettify(server))
                }
            }
        }
        _ => tool_step_phrase(label),
    }
}

/// Both phrases for a tool label, computed once at fold time (F5) and
/// cached on the `Item::Tool`: the per-step phrase and the collapsed
/// group intent phrase. Identical strings to the derivations.
fn tool_phrases(label: &str) -> (String, String) {
    (tool_step_phrase(label), tool_intent_phrase(label))
}

/// Expanded-detail args text: trimmed, capped so a huge write payload
/// cannot flood the step; `wrap_text` chunks long tokens from here.
fn tool_args_shown(args: &str) -> String {
    let trimmed = args.trim();
    if trimmed.chars().count() <= TOOL_ARGS_SHOWN_MAX {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(TOOL_ARGS_SHOWN_MAX - 1).collect();
        format!("{head}\u{2026}")
    }
}

/// 3-line clamp budget in characters, derived from the measured body
/// width (Messages A M15): at 15px a character averages ~8.8px, so the
/// 600px relay measure fits ~68 chars/line; 3 lines ≈ 204 chars.
fn relay_clamp_budget(body_w: f32, char_w: f32) -> usize {
    ((body_w / char_w) as usize) * 3
}

/// The relay text to show plus whether a Show relay/Show less toggle is
/// needed. Un-expanded text is cut at a word boundary within the budget
/// and marked with an ellipsis. `body_w` is the relay body's measured
/// width (M-D2; `RELAY_BODY_W` before the first layout report).
fn relay_body_shown(text: &str, expanded: bool, body_w: f32) -> (String, bool) {
    let budget = relay_clamp_budget(body_w, 8.8);
    if text.chars().count() <= budget {
        return (text.to_string(), false);
    }
    if expanded {
        return (text.to_string(), true);
    }
    let mut shown = String::new();
    let mut n = 0usize;
    for word in text.split_inclusive(' ') {
        let w = word.chars().count();
        if n + w > budget {
            break;
        }
        shown.push_str(word);
        n += w;
    }
    (format!("{}…", shown.trim_end()), true)
}

/// True when any whitespace-separated token is longer than 28 chars —
/// the point where plain word spans stop breaking inside their box and
/// the text needs pre-chunking (Memory B pattern).
#[allow(dead_code)] // scan-test reference implementation; see `flags` note
fn has_long_token(text: &str) -> bool {
    text.split_whitespace().any(|w| w.chars().count() > 28)
}

/// Inline @mention chip for chat bodies: SURFACE2 pill with a BORDER3
/// ring, bold TEXT label, 18px own-accent avatar when the bot is
/// known. A known chip shows the bot's prettified name without the `@`
/// (`@data-bot` → `Data Bot`); an unknown @word keeps its text exactly
/// as typed (`@Social`) in the same pill, without an avatar. The
/// darker-than-bubble fill plus the lighter ring reads on BOTH the
/// APP_BG assistant surface and the BUBBLE_BOT user bubble. One flex
/// item.
fn mention_chip(key: String, bots: &[Bot], mention: &str) -> El {
    let mut chip = el()
        .key(key)
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER3))
        .shrink();
    let mut label = mention.to_string();
    if let Some(bi) = mention_token_bot(bots, &mention[1..]) {
        chip = chip.child(avatar(&bots[bi], 18.0, bi, false));
        label = prettify(&bots[bi].id);
    }
    chip.child(text(label).font(body(13.0, 700.0)).color(c(TEXT)).shrink())
}

/// Word-span wrapping text with long-token chunking (ported from the
/// Memory B `wrap_text` pattern): words over 28 chars are emitted
/// as consecutive 28-char spans, so even a 60-char unbroken token wraps
/// mid-token instead of running past the box. Paragraphs split on `\n`.
/// With `bots` (chat bodies only), `@name` words render as mention
/// chips in the same flex-wrap flow; `None` keeps plain spans (tool
/// output and other non-chat surfaces).
fn wrap_text(
    key: &str,
    source: &str,
    color: Color,
    style: rune::TextStyle,
    bots: Option<&[Bot]>,
) -> El {
    let mut out = col().key(key.to_string()).w_full().gap(8.0);
    for (pi, para) in source.split('\n').enumerate() {
        let mut row = row()
            .key(format!("{key}-p{pi}"))
            .w_full()
            .flex_wrap()
            .gap(0.0);
        if para.is_empty() {
            row = row.child(text(" ".to_string()).font(style).color(color).shrink());
        }
        for (wi, word) in para.split_inclusive(' ').enumerate() {
            let trailing_space = word.ends_with(' ');
            let core = word.trim_end_matches(' ');
            if core.is_empty() {
                continue;
            }
            if core.chars().count() <= 28 {
                if let Some(bots) = bots {
                    if let Some((mention, suffix)) = split_mention_word(core) {
                        row = row.child(mention_chip(
                            format!("{key}-mention-{pi}-{wi}"),
                            bots,
                            &mention,
                        ));
                        if !suffix.is_empty() {
                            row = row.child(text(suffix).font(style).color(color).shrink());
                        }
                        if trailing_space {
                            row =
                                row.child(text(" ".to_string()).font(style).color(color).shrink());
                        }
                        continue;
                    }
                }
                row = row.child(text(word.to_string()).font(style).color(color).shrink());
                continue;
            }
            let chars: Vec<char> = core.chars().collect();
            let chunks = chars.chunks(28).len();
            for (i, chunk) in chars.chunks(28).enumerate() {
                let mut piece: String = chunk.iter().collect();
                if i + 1 == chunks && trailing_space {
                    piece.push(' ');
                }
                row = row.child(text(piece).font(style).color(color).shrink());
            }
        }
        out = out.child(row);
    }
    out
}

/// Hover fill for `pill_button`: primary pills hover to white (their
/// label stays near-black, so contrast holds), but a non-primary dark
/// pill must never hover to white — its label is near-white TEXT and
/// would vanish on a white fill (the "Dream now" bug). Non-primary
/// hover is one surface step up (`SURFACE2`), keeping the TEXT label.
fn pill_hover_fill(primary: bool) -> &'static str {
    if primary { "#ffffff" } else { SURFACE2 }
}

fn pill_button(
    key: String,
    label: String,
    primary: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let (fill, fg, border) = if primary {
        (c("#f5f5f5"), c("#111111"), c("#f5f5f5"))
    } else {
        (c("#1a1a1a"), c(TEXT), c(BORDER3))
    };
    el().key(key)
        .role("button")
        .label(label.clone())
        .h(PILL_BUTTON_HEIGHT)
        .px(PILL_BUTTON_PADDING_X)
        .center()
        .radius(PILL_BUTTON_RADIUS)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(c(pill_hover_fill(primary)))
        .press_scale(0.96)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .shrink()
        .min_w(0.0)
        .on_press(on_press)
        .child(
            text(label)
                .font(body(13.5, 600.0))
                .color(fg)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

/// Drawn-shape 16px icon family (Sidebar winner SB14): every icon is
/// `el()` bars/rings in a fixed 16×16 slot, one colour, no text glyphs.
#[derive(Clone, Copy)]
enum NavIcon {
    Memory,
    Skills,
    Mcp,
    Jobs,
    Secrets,
    Persona,
    Search,
    Plus,
    Overflow,
    /// Monitor/screen: the docked "{Bot}'s computer" rail toggle.
    Monitor,
    Gear,
}

#[allow(clippy::too_many_arguments)]
fn ni_bar(key: &str, x: f32, y: f32, w: f32, h: f32, r: f32, angle: f32, colour: &str) -> El {
    el().key(key.to_string())
        .absolute(x, y)
        .size(w, h)
        .radius(r)
        .fill(c(colour))
        .rotate(angle)
}

fn ni_ring(key: &str, x: f32, y: f32, size: f32, colour: &str) -> El {
    el().key(key.to_string())
        .absolute(x, y)
        .size(size, size)
        .radius(size / 2.0)
        .border(2.0, c(colour))
}

fn nav_icon(kind: NavIcon, key: &str, colour: &str) -> El {
    let mut s = el().key(key.to_string()).size(16.0, 16.0).shrink();
    match kind {
        // Memory: layered diamond sheets (top diamond over two wider Vs).
        NavIcon::Memory => {
            let a = 0.46365_f32; // atan(3/6)
            s = s
                .child(ni_bar(
                    &format!("{key}-t1"),
                    7.45,
                    1.7,
                    7.1,
                    2.0,
                    1.0,
                    a,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-t2"),
                    7.45,
                    4.7,
                    7.1,
                    2.0,
                    1.0,
                    -a,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-t3"),
                    1.45,
                    4.7,
                    7.1,
                    2.0,
                    1.0,
                    a,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-t4"),
                    1.45,
                    1.7,
                    7.1,
                    2.0,
                    1.0,
                    -a,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-m1"),
                    1.15,
                    8.7,
                    7.3,
                    2.0,
                    1.0,
                    a,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-m2"),
                    7.55,
                    8.7,
                    7.3,
                    2.0,
                    1.0,
                    -a,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-b1"),
                    1.15,
                    12.1,
                    7.3,
                    2.0,
                    1.0,
                    a,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-b2"),
                    7.55,
                    12.1,
                    7.3,
                    2.0,
                    1.0,
                    -a,
                    colour,
                ));
        }
        // Skills: star badge — upright square over a 45°-rotated square.
        NavIcon::Skills => {
            s = s
                .child(ni_bar(
                    &format!("{key}-dia"),
                    2.5,
                    2.5,
                    11.0,
                    11.0,
                    0.6,
                    std::f32::consts::FRAC_PI_4,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-sq"),
                    2.5,
                    2.5,
                    11.0,
                    11.0,
                    0.6,
                    0.0,
                    colour,
                ));
        }
        // MCP: plug — two prongs, body, centred cable.
        NavIcon::Mcp => {
            s = s
                .child(ni_bar(
                    &format!("{key}-p1"),
                    4.0,
                    1.0,
                    2.0,
                    4.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-p2"),
                    10.0,
                    1.0,
                    2.0,
                    4.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-body"),
                    2.0,
                    5.0,
                    12.0,
                    7.0,
                    2.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-cable"),
                    7.0,
                    12.0,
                    2.0,
                    4.0,
                    1.0,
                    0.0,
                    colour,
                ));
        }
        // Jobs: clock — ring, hands up + right.
        NavIcon::Jobs => {
            s = s
                .child(ni_ring(&format!("{key}-ring"), 1.5, 1.5, 13.0, colour))
                .child(ni_bar(
                    &format!("{key}-hup"),
                    7.0,
                    3.0,
                    2.0,
                    5.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-hright"),
                    8.0,
                    7.0,
                    4.0,
                    2.0,
                    1.0,
                    0.0,
                    colour,
                ));
        }
        // Secrets: key — ring bow, shaft, one tooth.
        NavIcon::Secrets => {
            s = s
                .child(ni_ring(&format!("{key}-bow"), 1.0, 4.5, 7.0, colour))
                .child(ni_bar(
                    &format!("{key}-shaft"),
                    7.0,
                    7.0,
                    8.0,
                    2.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-tooth"),
                    12.0,
                    8.0,
                    2.0,
                    4.0,
                    1.0,
                    0.0,
                    colour,
                ));
        }
        // Persona: head circle + shoulders bar.
        NavIcon::Persona => {
            s = s
                .child(ni_bar(
                    &format!("{key}-head"),
                    5.0,
                    1.0,
                    6.0,
                    6.0,
                    3.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-shoulders"),
                    2.0,
                    10.0,
                    12.0,
                    3.0,
                    1.5,
                    0.0,
                    colour,
                ));
        }
        // Search: magnifier — ring + diagonal handle.
        NavIcon::Search => {
            s = s
                .child(ni_ring(&format!("{key}-lens"), 1.0, 1.0, 9.0, colour))
                .child(ni_bar(
                    &format!("{key}-handle"),
                    10.0,
                    8.0,
                    2.0,
                    6.0,
                    1.0,
                    -std::f32::consts::FRAC_PI_4,
                    colour,
                ));
        }
        NavIcon::Plus => {
            s = s
                .child(ni_bar(
                    &format!("{key}-h"),
                    2.0,
                    7.0,
                    12.0,
                    2.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-v"),
                    7.0,
                    2.0,
                    2.0,
                    12.0,
                    1.0,
                    0.0,
                    colour,
                ));
        }
        NavIcon::Overflow => {
            s = s
                .child(ni_bar(
                    &format!("{key}-d1"),
                    2.5,
                    6.5,
                    3.0,
                    3.0,
                    1.5,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-d2"),
                    6.5,
                    6.5,
                    3.0,
                    3.0,
                    1.5,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-d3"),
                    10.5,
                    6.5,
                    3.0,
                    3.0,
                    1.5,
                    0.0,
                    colour,
                ));
        }
        // Monitor: screen outline (top/left/right/bottom bars), stand neck
        // and base — the reference's "{Bot}'s computer" affordance.
        NavIcon::Monitor => {
            s = s
                .child(ni_bar(
                    &format!("{key}-top"),
                    1.0,
                    1.5,
                    14.0,
                    2.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-left"),
                    1.0,
                    1.5,
                    2.0,
                    10.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-right"),
                    13.0,
                    1.5,
                    2.0,
                    10.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-bottom"),
                    1.0,
                    9.5,
                    14.0,
                    2.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-neck"),
                    7.0,
                    11.5,
                    2.0,
                    2.0,
                    0.5,
                    0.0,
                    colour,
                ))
                .child(ni_bar(
                    &format!("{key}-base"),
                    4.0,
                    13.5,
                    8.0,
                    2.0,
                    1.0,
                    0.0,
                    colour,
                ));
        }
        // Gear: the `settings_gear` teeth/disc drawing on its native
        // 16 px grid (scale 1, centred in the 16 px slot), so menu
        // rows keep the 16 px icon slot the other nav icons use.
        NavIcon::Gear => {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                let cx = 8.0 + 5.25 * a.sin();
                let cy = 8.0 - 5.25 * a.cos();
                s = s.child(ni_bar(
                    &format!("{key}-tooth{k}"),
                    cx - 1.75,
                    cy - 2.25,
                    3.5,
                    4.5,
                    0.8,
                    a,
                    colour,
                ));
            }
            s = s.child(ni_bar(
                &format!("{key}-disc"),
                2.5,
                2.5,
                11.0,
                11.0,
                5.5,
                0.0,
                colour,
            ));
        }
    }
    s
}

/// Chat-row delete ×: two 10×2 bars rotated ±45° in a 24px slot.
fn delete_icon(key: &str, colour: &str) -> El {
    el().key(key.to_string())
        .size(24.0, 24.0)
        .shrink()
        .child(ni_bar(
            &format!("{key}-a"),
            7.0,
            11.0,
            10.0,
            2.0,
            1.0,
            std::f32::consts::FRAC_PI_4,
            colour,
        ))
        .child(ni_bar(
            &format!("{key}-b"),
            7.0,
            11.0,
            10.0,
            2.0,
            1.0,
            -std::f32::consts::FRAC_PI_4,
            colour,
        ))
}

/// Queued-row send-now glyph: drawn paper plane (send-icon outline:
/// tip / tail / notch / leading edge plus the centre crease) in a
/// 16px slot, five `ni_bar` strokes, no text glyph.
fn queue_send_icon(key: &str, colour: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .child(ni_bar(
            &format!("{key}-top"),
            0.9,
            2.65,
            14.2,
            2.0,
            1.0,
            -0.337,
            colour,
        ))
        .child(ni_bar(
            &format!("{key}-lead"),
            1.0,
            6.35,
            6.6,
            2.0,
            1.0,
            0.422,
            colour,
        ))
        .child(ni_bar(
            &format!("{key}-tail",),
            5.35,
            10.7,
            6.6,
            2.0,
            1.0,
            1.149,
            colour,
        ))
        .child(ni_bar(
            &format!("{key}-edge"),
            5.25,
            7.0,
            14.2,
            2.0,
            1.0,
            -1.234,
            colour,
        ))
        .child(ni_bar(
            &format!("{key}-crease"),
            5.75,
            4.0,
            10.5,
            2.0,
            1.0,
            -0.785,
            colour,
        ))
}

/// Queued-row remove glyph: drawn × (two 11×2 bars at ±45°) in a
/// 16px slot, the 16px-family scalemate of `delete_icon`.
fn queue_remove_icon(key: &str, colour: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .child(ni_bar(
            &format!("{key}-a"),
            2.5,
            7.0,
            11.0,
            2.0,
            1.0,
            std::f32::consts::FRAC_PI_4,
            colour,
        ))
        .child(ni_bar(
            &format!("{key}-b"),
            2.5,
            7.0,
            11.0,
            2.0,
            1.0,
            -std::f32::consts::FRAC_PI_4,
            colour,
        ))
}

/// One queued-row icon-only action (28px square, radius = half):
/// no visible text — the accessible name (`.label`) and the hover
/// tooltip (`.help`, Rune's `El::help` tooltip mechanism) carry the
/// verb, hover lifts to SURFACE2, press scales 0.97 on SNAP.
fn queue_icon_button(
    key: String,
    label: &'static str,
    glyph: El,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label.to_string())
        .help(label)
        .size(28.0, 28.0)
        .center()
        .radius(14.0)
        .hover_fill(c(SURFACE2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .preserve_focus_on_press(true)
        .on_press(on_press)
        .shrink()
        .child(glyph)
}

/// Drawn composer-slot glyphs (Messages A): arrow-up bars and the stop
/// square — all `el()` shapes, never text. No mic glyph (M-C1): there
/// is no voice-input path to draw a control for.
fn slot_glyph(key: &str, kind: &str, color: Color) -> El {
    match kind {
        "stop" => el()
            .key(format!("{key}-stop"))
            .size(11.0, 11.0)
            .radius(3.0)
            .fill(color)
            .motion(motion::MORPH),
        _ => el()
            .key(key.to_string())
            .size(20.0, 20.0)
            .shrink()
            .motion(motion::MORPH)
            .child(
                el().key(format!("{key}-shaft"))
                    .absolute(9.0, 3.0)
                    .size(2.0, 13.0)
                    .radius(1.0)
                    .fill(color),
            )
            .child(
                el().key(format!("{key}-head-l"))
                    .absolute(2.0, 4.0)
                    .size(9.0, 2.0)
                    .radius(1.0)
                    .fill(color)
                    .rotate(-0.785),
            )
            .child(
                el().key(format!("{key}-head-r"))
                    .absolute(9.0, 4.0)
                    .size(9.0, 2.0)
                    .radius(1.0)
                    .fill(color)
                    .rotate(0.785),
            ),
    }
}

/// Empty-transcript centre identity: just the floating centre pill,
/// centred in the empty area (the caller spaces it vertically). No
/// hero face, name line or guide — the pill carries the bot's name.
fn empty_bot_view(s: &State) -> El {
    let bot_name = prettify(&s.display_bot());
    match centre_bot_pill(s) {
        Some(pill) => row().key("empty-centre").w_full().center().child(pill),
        None => row().key("empty-centre").w_full().center().child(
            text(bot_name)
                .font(body(13.0, 600.0))
                .color(c(TEXT))
                .shrink(),
        ),
    }
}

fn hairline_el(key: &str, colour: &str) -> El {
    el().key(key.to_string()).w_full().h(1.0).fill(c(colour))
}

/// Thinking row: the live verb and elapsed seconds, as data text. The
/// latest avatar's breathing blob just above is the motion; no orbit.
fn thinking_row(verb: &str) -> El {
    row()
        .key("thinking")
        .gap(10.0)
        .center_y()
        .transition(
            Transition::opacity()
                .combined(Transition::scale(0.92))
                .springs(motion::pair::SETTLE),
        )
        .enter_in_instant()
        .enter_delay(0.12)
        .min_h(22.0)
        .child(
            text(verb.to_string())
                // Key on the verb stem only: the elapsed suffix ticks
                // every second and must update in place, not remount.
                .key(format!("verb/{}", verb.split(" · ").next().unwrap_or(verb)))
                .font(body(13.0, 500.0))
                .color(c(TEXT3))
                .transition(Transition::opacity().springs(motion::pair::SNAP)),
        )
}

fn status_dot(status: &str) -> El {
    match status {
        // No bot in context here (identity law): the running dot is neutral
        // brightest text, never the global teal `ACCENTS[0]`. Rows that do
        // name a wot paint that wot's own accent instead (sidebar bot rows).
        "running" => el()
            .size(8.0, 8.0)
            .radius(4.0)
            .fill(c(TEXT))
            .looping(LoopSpec::opacity(1.6, 0.0, 0.35, 1.0).fps(30.0)),
        "awaiting_approval" => el()
            .size(8.0, 8.0)
            .radius(4.0)
            .fill(c(AMBER))
            .looping(LoopSpec::opacity(1.1, 0.0, 0.3, 1.0).fps(30.0)),
        "paused" => el().size(8.0, 8.0).radius(4.0).fill(c(RED)),
        _ => el().size(8.0, 8.0).radius(4.0).fill(c("#3a3a3a")),
    }
}

/// Current bot's light accent end for a session's tool steps (falls
/// back to neutral muted when the bot is unknown — never ACCENTS[0]).
fn session_accent_hex(s: &State, ses: &Session) -> &'static str {
    s.bot(&ses.bot)
        .map(|bot| ACCENTS[bot.accent % ACCENTS.len()].0)
        .unwrap_or(TEXT3)
}

/// Drawn running asterisk: four 14x2 bars through the centre of a 16px
/// slot (8 spokes), in the chat wot's accent. Static: the running step
/// is marked by its accent glyph and bold label, not by motion.
fn tool_asterisk(key: &str, accent_hex: &str) -> El {
    let mut rot = el()
        .key(format!("{key}-spin"))
        .absolute(0.0, 0.0)
        .size(16.0, 16.0);
    for i in 0..4 {
        rot = rot.child(ni_bar(
            &format!("{key}-spoke{i}"),
            1.0,
            7.0,
            14.0,
            2.0,
            1.0,
            i as f32 * std::f32::consts::FRAC_PI_4,
            accent_hex,
        ));
    }
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .child(rot)
}

/// Drawn completed check: a short bar down to the vertex and a long bar
/// up from it (two rotated `ni_bar` bars) in a 16px slot.
fn tool_check_icon(key: &str, colour: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .child(ni_bar(
            &format!("{key}-short"),
            1.25,
            6.75,
            7.0,
            2.0,
            1.0,
            std::f32::consts::FRAC_PI_4,
            colour,
        ))
        .child(ni_bar(
            &format!("{key}-long"),
            5.0,
            6.0,
            10.0,
            2.0,
            1.0,
            -std::f32::consts::FRAC_PI_4,
            colour,
        ))
}

/// Drawn failed cross: two 10x2 bars rotated ±45° in a 16px slot.
fn tool_cross_icon(key: &str, colour: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .child(ni_bar(
            &format!("{key}-a"),
            3.0,
            7.0,
            10.0,
            2.0,
            1.0,
            std::f32::consts::FRAC_PI_4,
            colour,
        ))
        .child(ni_bar(
            &format!("{key}-b"),
            3.0,
            7.0,
            10.0,
            2.0,
            1.0,
            -std::f32::consts::FRAC_PI_4,
            colour,
        ))
}

/// One grouped tool-activity step. Collapsed it is a single borderless
/// line (glyph + human phrase + chevron); expanded (`s.expanded` under
/// the item key `tool/{call}`) a detail block indents under the label:
/// tool-name chip, wrapped args, status line, output tail, and the
/// guardian verdict line when present. No text-gradient sweep exists in
/// the kit for labels (only avatar shape gradients), so the running
/// label shimmers with an opacity pulse .55-1 at fps30 instead.
fn tool_step_view(s: &State, ses: &Session, item: &Item, idx: usize, accent_hex: &str) -> El {
    let (key, call, label, phrase, ok, output, guardian) = match item {
        Item::Tool {
            key,
            call,
            label,
            phrase,
            ok,
            output,
            guardian,
            ..
        } => (key, call, label, phrase, ok, output, guardian),
        _ => {
            return el().key("tool-step-empty").size(16.0, 16.0).shrink();
        }
    };
    // F5: fold-time cached phrase (fallback derivation when empty).
    let phrase: String = tool_item_phrase(phrase, label).into_owned();
    let expanded = s.expanded.contains(key);
    // A stale unfinished row (idle session, older run) is not running:
    // it takes the completed-style glyph and says "Stopped".
    let stale = ok.is_none() && !tool_pending_live(ses, idx);
    let glyph_ok = if stale { Some(true) } else { *ok };
    let (glyph, fg, weight) = match glyph_ok {
        None => (
            tool_asterisk(&format!("tool-glyph/{call}"), accent_hex),
            TEXT,
            600.0,
        ),
        Some(true) => (
            tool_check_icon(&format!("tool-glyph/{call}"), TEXT3),
            TEXT3,
            400.0,
        ),
        Some(false) => (
            tool_cross_icon(&format!("tool-glyph/{call}"), RED),
            TEXT2,
            400.0,
        ),
    };
    let label_el = text(phrase.clone())
        .key(format!("tool-label/{call}"))
        .font(body(13.5, weight))
        .color(c(fg))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .truncate();
    let toggle = key.clone();
    let header = row()
        .key(format!("tool-step/{call}"))
        .role("button")
        .label(phrase)
        .w_full()
        .gap(8.0)
        .center_y()
        .on_press(move |st: &mut State| {
            toggle_expanded_key(st, &toggle);
        })
        .child(glyph)
        .child(label_el)
        .child(centre_chevron(&format!("tool-chevron/{call}"), expanded));
    let mut step = col()
        .key(key.clone())
        .w_full()
        .motion(motion::REFLOW)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay((window_rel_idx(ses, idx) % 5) as f32 * 0.03)
        .child(header);
    if expanded {
        let tool_name = tool_name_of(label);
        let status_line = match *ok {
            None if stale => "Stopped",
            None => "Running",
            Some(true) => "Done",
            Some(false) => "Failed",
        };
        let mut detail = col()
            .key(format!("tool-detail/{call}"))
            .w_full()
            .ml(24.0)
            .mt(4.0)
            .gap(6.0)
            .motion(motion::REFLOW)
            .transition(enter_snap())
            .enter_in_instant()
            .child(
                row()
                    .key(format!("tool-chip-row/{call}"))
                    .w_full()
                    .justify_start()
                    .child(
                        el().key(format!("tool-chip/{call}"))
                            .px(8.0)
                            .py(3.0)
                            .center()
                            .radius(6.0)
                            .fill(c(SURFACE2))
                            .shrink()
                            .child(
                                text(if tool_name.is_empty() {
                                    "tool".to_string()
                                } else {
                                    tool_name.to_string()
                                })
                                .font(body(13.0, 600.0).mono())
                                .color(c(TEXT2)),
                            ),
                    ),
            )
            .child(
                text(status_line.to_string())
                    .key(format!("tool-status/{call}"))
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3)),
            );
        let args_text = tool_args_shown(tool_args_of(label));
        if !args_text.is_empty() {
            detail = detail.child(wrap_text(
                &format!("wrap/{key}-args"),
                &args_text,
                c(TEXT3),
                body(13.0, 400.0).mono(),
                None,
            ));
        }
        if !output.is_empty() {
            detail = detail.child(
                wrap_text(
                    &format!("wrap/{key}-out"),
                    output,
                    c(TEXT3),
                    body(13.0, 400.0).mono(),
                    None,
                )
                .mt(2.0),
            );
        }
        if let Some(verdict) = guardian {
            detail = detail.child(
                text(verdict.clone())
                    .key(format!("guardian/{call}"))
                    .font(body(13.0, 500.0))
                    .color(c(AMBER)),
            );
        }
        step = step.child(detail);
    }
    step
}

/// One activity group: consecutive tool steps between non-tool items,
/// rendered borderless as a single column (no per-tool cards).
///
/// A single-step group renders its step row directly, exactly as
/// before. A multi-step group collapses to one summary line by default
/// — status glyph + live intent phrase (`tool_intent_phrase` of the
/// latest running step, else the last step) + "· N tools" + chevron —
/// and pressing it (`s.expanded` under the group key, its own namespace
/// apart from the step keys, so per-step expansion survives) reveals
/// the step rows below, each still toggling its own detail. The
/// summary row carries no enter of its own: the group container's
/// REFLOW enter covers the whole group, collapsed or expanded.
fn tool_group_view(s: &State, ses: &Session, start: usize, end: usize, accent_hex: &str) -> El {
    let first_key = ses.items[start].key().to_string();
    let group_key = format!("tool-group/{first_key}");
    let n = end - start;
    let mut group = col()
        .key(group_key.clone())
        .w_full()
        .max_w(640.0)
        .gap(4.0)
        .motion(motion::REFLOW)
        .transition(enter_snap())
        .enter_in_instant();
    let mut show_steps = true;
    if n >= 2 {
        let mut latest_running: Option<&Item> = None;
        let mut last_item: Option<&Item> = None;
        let mut last_ok: Option<Option<bool>> = None;
        // Running (accent asterisk + shimmer) only while the session is
        // executing a tool of THIS group; a stale unfinished row (idle
        // session after a stop, or an older run) renders completed-style.
        // F5: executing index + intent phrase come from the poll cache
        // / fold-time item fields, never a rescan or args re-parse.
        let executing = cached_executing_tool_index(ses).filter(|i| (start..end).contains(i));
        let any_running = executing.is_some();
        if let Some(it) = executing.map(|i| &ses.items[i]) {
            latest_running = Some(it);
        }
        for item in &ses.items[start..end] {
            if let Item::Tool { ok, .. } = item {
                last_item = Some(item);
                last_ok = Some(*ok);
            }
        }
        let intent = match latest_running.or(last_item) {
            Some(Item::Tool { intent, label, .. }) => tool_item_intent(intent, label).into_owned(),
            _ => tool_intent_phrase(""),
        };
        // Glyph + intent style follow the step label styles: running is
        // the accent asterisk in TEXT 600, a latest-step failure the red
        // cross in TEXT2 400, all-done the muted check in TEXT3 400.
        let (glyph, fg, weight) = if any_running {
            (
                tool_asterisk(&format!("tool-group-glyph/{first_key}"), accent_hex),
                TEXT,
                600.0,
            )
        } else if last_ok == Some(Some(false)) {
            (
                tool_cross_icon(&format!("tool-group-glyph/{first_key}"), RED),
                TEXT2,
                400.0,
            )
        } else {
            (
                tool_check_icon(&format!("tool-group-glyph/{first_key}"), TEXT3),
                TEXT3,
                400.0,
            )
        };
        let mut intent_el = text(intent.clone())
            .key(format!("tool-group-intent/{first_key}"))
            .font(body(13.5, weight))
            .color(c(fg))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate();
        if any_running {
            // Shimmer only while a step runs. Low/high are swapped so
            // phase 0 — the first beat, and the Reduce Motion hold —
            // is opacity 1.0, dipping to 0.55 mid-cycle.
            intent_el = intent_el.looping(LoopSpec::opacity(1.4, 0.0, 1.0, 0.55).fps(30.0));
        }
        let expanded = s.expanded.contains(&group_key);
        show_steps = expanded;
        let toggle = group_key.clone();
        let summary = row()
            .key(format!("tool-group-summary/{first_key}"))
            .role("button")
            .label(intent)
            .w_full()
            .gap(8.0)
            .center_y()
            .on_press(move |st: &mut State| {
                toggle_expanded_key(st, &toggle);
            })
            .child(glyph)
            .child(intent_el)
            .child(
                text(format!("· {n} tools"))
                    .key(format!("tool-group-count/{first_key}"))
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3))
                    .shrink(),
            )
            .child(centre_chevron(
                &format!("tool-group-chevron/{first_key}"),
                expanded,
            ));
        group = group.child(summary);
    }
    if show_steps {
        for idx in start..end {
            group = group.child(tool_step_view(s, ses, &ses.items[idx], idx, accent_hex));
        }
    }
    row()
        .key(format!("tool-group-row/{first_key}"))
        .w_full()
        .justify_start()
        .child(group)
}

// --- Transcript row memoization (F1) -----------------------------------
//
// Every settled transcript row is built inside `memo(id, version)`:
// later commits reuse the subtree (same elements/hooks) until any
// input the builder reads moves. The id is the row's existing root
// key, so element keys are unchanged; the session id rides in the
// version, so switching sessions rebuilds instead of cross-reusing.
// The version mixes, per row: the session's `items_gen` (wholesale
// rebuilds), the item's fold-maintained revision (`revs`), its
// window-relative index (enter stagger + run scans), the roster
// generation and size (mention chips, relay faces), and the row's
// own expanded/editing/paused/width state — everything `message_view`
// / `tool_group_view` reads. The actively-streaming assistant row is
// excluded (caret loop, per-token text): it rebuilds every token and
// memoizes only once the turn finishes.

/// Whether `item` is the actively-streaming assistant row.
fn item_is_streaming(ses: &Session, item: &Item) -> bool {
    matches!(item, Item::Assistant { key, .. }
        if ses.streaming_turn.as_deref()
            == Some(key.strip_prefix("msg/").unwrap_or("")))
}

/// Memo version for one transcript row: every input `message_view`
/// reads for the item at `idx` (window-relative `rel`).
fn transcript_row_version(s: &State, ses: &Session, idx: usize, rel: usize) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    h = fnv_str(h, &ses.id);
    h = fnv_mix(h, ses.items_gen);
    h = fnv_mix(h, ses.rev_at(idx));
    h = fnv_mix(h, rel as u64);
    h = fnv_mix(h, s.roster_gen);
    h = fnv_mix(h, s.bots.len() as u64);
    match &ses.items[idx] {
        Item::Date(d) => {
            h = fnv_str(h, d);
        }
        Item::User {
            key,
            text,
            reactions,
            ..
        } => {
            h = fnv_mix(h, 1);
            h = fnv_mix(h, text.len() as u64);
            h = fnv_mix(h, reactions.len() as u64);
            for r in reactions {
                h = fnv_str(h, r);
            }
            let editing = s.editing.as_deref() == Some(key.as_str());
            h = fnv_mix(h, editing as u64);
            if editing {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                s.edit_draft.hash(&mut hasher);
                h = fnv_mix(h, hasher.finish());
            }
        }
        Item::Assistant {
            text,
            worked_s,
            scan,
            ..
        } => {
            h = fnv_mix(h, 2);
            h = fnv_mix(h, text.len() as u64);
            h = fnv_mix(h, scan.len as u64);
            h = fnv_mix(h, worked_s.map(|w| w.wrapping_add(1)).unwrap_or(0));
            h = fnv_mix(h, (ses.status == "paused") as u64);
        }
        Item::Relay {
            key,
            sender,
            text,
            ts_ms,
            ..
        } => {
            h = fnv_mix(h, 3);
            h = fnv_str(h, sender);
            h = fnv_mix(h, text.len() as u64);
            h = fnv_mix(h, *ts_ms as u64);
            h = fnv_mix(h, s.expanded.contains(&format!("relay/{key}")) as u64);
            let body_w = s
                .relay_widths
                .get(key)
                .copied()
                .filter(|w| *w > 0.0)
                .unwrap_or(RELAY_BODY_W);
            h = fnv_mix(h, body_w.to_bits() as u64);
        }
        Item::Tool {
            key,
            label,
            phrase,
            ok,
            output,
            guardian,
            ..
        } => {
            h = fnv_mix(h, 4);
            h = fnv_mix(h, label.len() as u64);
            h = fnv_mix(h, phrase.len() as u64);
            h = fnv_mix(
                h,
                match ok {
                    None => 0,
                    Some(true) => 1,
                    Some(false) => 2,
                },
            );
            h = fnv_mix(h, output.len() as u64);
            h = fnv_mix(h, guardian.is_some() as u64);
            h = fnv_mix(h, s.expanded.contains(key) as u64);
            h = fnv_str(h, &ses.status);
            h = fnv_mix(
                h,
                ses.tool_cache
                    .as_ref()
                    .and_then(|c| c.latest_run_abs)
                    .map(|r| r as u64)
                    .unwrap_or(u64::MAX),
            );
        }
        Item::Notice {
            key,
            kind,
            title,
            detail,
        } => {
            h = fnv_mix(h, 5);
            h = fnv_str(h, kind);
            h = fnv_mix(h, title.len() as u64);
            h = fnv_mix(h, detail.len() as u64);
            h = fnv_mix(h, s.expanded.contains(key) as u64);
        }
    }
    h
}

/// Memo version for one tool activity group: every input
/// `tool_group_view`/`tool_step_view` reads over `[start, end)`.
fn tool_group_memo_version(
    s: &State,
    ses: &Session,
    start: usize,
    end: usize,
    accent_hex: &str,
) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    h = fnv_str(h, &ses.id);
    h = fnv_mix(h, ses.items_gen);
    h = fnv_mix(h, start as u64);
    h = fnv_mix(h, (end - start) as u64);
    h = fnv_mix(h, window_rel_idx(ses, start) as u64);
    h = fnv_str(h, accent_hex);
    h = fnv_str(h, &ses.status);
    h = fnv_mix(
        h,
        cached_executing_tool_index(ses)
            .map(|i| i as u64)
            .unwrap_or(u64::MAX),
    );
    h = fnv_mix(
        h,
        s.expanded
            .contains(&format!("tool-group/{}", ses.items[start].key())) as u64,
    );
    for idx in start..end {
        h = fnv_mix(h, ses.rev_at(idx));
        if let Item::Tool {
            key,
            ok,
            output,
            guardian,
            ..
        } = &ses.items[idx]
        {
            h = fnv_mix(
                h,
                match ok {
                    None => 0,
                    Some(true) => 1,
                    Some(false) => 2,
                },
            );
            h = fnv_mix(h, output.len() as u64);
            h = fnv_mix(h, guardian.is_some() as u64);
            h = fnv_mix(h, s.expanded.contains(key) as u64);
        }
    }
    h
}

/// Memo version for the latest-run avatar row: bot identity/accent/
/// shape, expression, working flag and settle generation.
fn latest_avatar_memo_version(
    s: &State,
    ses: &Session,
    bot: Option<&Bot>,
    working: bool,
    expr: Expr,
    settle: u32,
    accent_hex: &str,
) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    h = fnv_str(h, &ses.id);
    h = fnv_mix(h, s.roster_gen);
    h = fnv_mix(h, s.bots.len() as u64);
    h = fnv_mix(h, working as u64);
    h = fnv_str(h, expr.slug());
    h = fnv_mix(h, settle as u64);
    h = fnv_str(h, accent_hex);
    match bot {
        Some(b) => {
            h = fnv_str(h, &b.id);
            h = fnv_mix(h, b.accent as u64);
            h = fnv_mix(h, b.shape as u64);
        }
        None => h = fnv_mix(h, u64::MAX),
    }
    h
}

/// One settled transcript row, memoized (streaming rows excluded).
fn memo_transcript_row(s: &State, ses: &Session, idx: usize, rel: usize) -> El {
    let item = &ses.items[idx];
    if item_is_streaming(ses, item) {
        return message_view(s, ses, item, idx);
    }
    let version = transcript_row_version(s, ses, idx, rel);
    let id = item_row_key(item);
    memo(id, version, || message_view(s, ses, item, idx))
}

/// One tool activity group, memoized as a unit.
fn memo_tool_group(s: &State, ses: &Session, start: usize, end: usize, accent_hex: &str) -> El {
    let version = tool_group_memo_version(s, ses, start, end, accent_hex);
    let id = format!("tool-group-row/{}", ses.items[start].key());
    memo(id, version, || {
        tool_group_view(s, ses, start, end, accent_hex)
    })
}

/// The latest-run avatar row, memoized. Its two call sites (before
/// the run, before the thinking row) are mutually exclusive per
/// build, so one memo id serves both.
fn memo_latest_avatar(
    s: &State,
    ses: &Session,
    bot: Option<&Bot>,
    working: bool,
    expr: Expr,
    settle: u32,
    accent_hex: &str,
) -> El {
    let version = latest_avatar_memo_version(s, ses, bot, working, expr, settle, accent_hex);
    memo("latest-avatar-row", version, || {
        latest_avatar_view(bot, working, expr, settle, accent_hex)
    })
}

/// Quiet context note for the two collapsed notes attached to a user
/// turn (`memory_recalled` / `skills_changed`): no fill, border or box —
/// one muted meta line at the column's left edge (drawn glyph, 12 px
/// title, tiny chevron when there is detail) that toggles the detail
/// under a left hairline. All other notice kinds keep the pill in
/// `message_view`. The line is the press target only when detail is
/// non-empty; hovering it lifts the title one text level (TEXT3 ->
/// TEXT2) via the kit hover group (`group_color`, as in library B12).
fn context_note_view(s: &State, key: &str, kind: &str, title: &str, detail: &str) -> El {
    let (prefix, icon) = if kind == "memory" {
        ("memory-note", NavIcon::Memory)
    } else {
        ("skills-note", NavIcon::Skills)
    };
    let base = format!("{prefix}/{key}");
    let expanded = s.expanded.contains(key);
    let has_detail = !detail.is_empty();
    // Glyph: the existing 16 px nav icon drawn at 13 px in a 14 px slot.
    let glyph = el()
        .key(format!("{base}/glyph-slot"))
        .size(14.0, 14.0)
        .shrink()
        .center()
        .child(nav_icon(icon, &format!("{base}/glyph"), TEXT3).scale(13.0 / 16.0));
    let mut title_el = text(title.to_string())
        .key(format!("{base}/title"))
        .font(body(13.0, 500.0))
        .color(c(TEXT3))
        .truncate();
    if has_detail {
        title_el = title_el.group_color(c(TEXT2));
    }
    let toggle = key.to_string();
    let mut line = row()
        .key(base.clone())
        .h(20.0)
        .gap(6.0)
        .center_y()
        .child(glyph)
        .child(title_el);
    if has_detail {
        // Chevron: the settings-dropdown chevron at 12 px (16 px slot
        // scaled down), rotating PI on SNAP when expanded.
        line = line.child(
            el().key(format!("{base}/chevron-slot"))
                .size(12.0, 12.0)
                .shrink()
                .center()
                .child(centre_chevron(&format!("{base}/chevron"), expanded).scale(0.75)),
        );
        line = line
            .role("button")
            .label(title.to_string())
            .hover_group()
            .preserve_focus_on_press(true)
            .press_scale(0.97)
            .motion(motion::SNAP)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .on_press(move |st: &mut State| {
                toggle_expanded_key(st, &toggle);
            });
    }
    let mut col_el = col()
        .key(key.to_string())
        .max_w(640.0)
        .motion(motion::REFLOW)
        .transition(enter_snap())
        .enter_in_instant()
        .child(line);
    if expanded && has_detail {
        // Detail: indented to the title's start (glyph slot + gap), a
        // 1 px BORDER2 hairline strip beside the muted detail text.
        col_el = col_el.child(
            row()
                .key(format!("{base}/detail"))
                .ml(20.0)
                .mt(6.0)
                .gap(8.0)
                .child(
                    el().key(format!("{base}/hairline"))
                        .w(1.0)
                        .h_full()
                        .fill(c(BORDER2))
                        .shrink(),
                )
                .child(
                    el().key(format!("{base}/detail-text"))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(rich_text(detail, c(TEXT3), body(13.0, 400.0))),
                ),
        );
    }
    row()
        .key(format!("nrow/{key}"))
        .w_full()
        .justify_start()
        .child(col_el)
}

fn message_view(s: &State, ses: &Session, item: &Item, idx: usize) -> El {
    match item {
        Item::Date(d) => row()
            .key(format!("date/{d}"))
            .w_full()
            .center()
            .py(6.0)
            .child(text(d.clone()).font(body(13.0, 500.0)).color(c("#777777"))),
        Item::User {
            key,
            text: txt,
            reactions,
            ..
        } => {
            let editing = s.editing.as_deref() == Some(item.key());
            // Claude-style user bubble (design §3): small dark raised
            // fill, body-white text, radius 18, ~70% of the 720 column.
            let bubble_fill = if editing { c("#2c2c2c") } else { c(BUBBLE_BOT) };
            let mut bubble = col()
                .key(key.clone())
                .radius(if editing { 16.0 } else { USER_BUBBLE_RADIUS })
                .fill(bubble_fill)
                .px(14.0)
                .py(10.0)
                .max_w(if editing { 640.0 } else { USER_BUBBLE_MAX_W })
                .motion(motion::MORPH)
                .transition(enter_rise())
                .enter_in_instant()
                .enter_delay((window_rel_idx(ses, idx) % 5) as f32 * 0.03);
            let mut wrap = el().key("usermsg-wrap");
            if editing {
                let field = text_input(&s.edit_draft, body(15.0, 400.0))
                    .key(format!("edit/{key}"))
                    .label("Edit message")
                    .color(c(TEXT))
                    .align_y(Align::Center)
                    .grow(1.0)
                    .h(34.0)
                    .on_edit(|st: &mut State| &mut st.edit_draft)
                    .on_submit(|st: &mut State, _tx: &mut Tx| {
                        let (sid, k) = (
                            current_session_id(st),
                            st.editing.clone().unwrap_or_default(),
                        );
                        save_edit(st, &sid, &k);
                    });
                let sid_save = ses.id.clone();
                let key_save = key.clone();
                let save_btn = pill_button(
                    format!("edit-save/{key}"),
                    "Save".into(),
                    true,
                    move |st: &mut State| {
                        save_edit(st, &sid_save, &key_save);
                    },
                );
                let cancel_key = key.clone();
                let cancel_sid = ses.id.clone();
                let cancel_btn = pill_button(
                    format!("edit-cancel/{key}"),
                    "Cancel".into(),
                    false,
                    move |st: &mut State| {
                        st.editing = None;
                        let _ = (&cancel_sid, &cancel_key);
                    },
                );
                bubble = bubble.child(field).child(
                    row()
                        .gap(8.0)
                        .mt(8.0)
                        .transition(enter_snap())
                        .enter_delay(0.06)
                        .child(save_btn)
                        .child(cancel_btn),
                );
            } else {
                bubble = bubble.child(wrap_text(
                    &format!("wrap/{key}"),
                    txt,
                    c(TEXT),
                    body(15.0, 400.0),
                    Some(&s.bots),
                ));
                // Hover affordance is press-based here (no per-element hover state in
                // the view): a small ghost "Edit" pill under the bubble opens the morph.
                let k2 = key.clone();
                bubble = bubble.on_press(move |st: &mut State| begin_edit(st, &k2));
            }
            wrap = wrap.child(bubble);
            if !reactions.is_empty() && !editing {
                // Emoji reactions (from the wot's `react` tool): a row of
                // small pills pinned over the bubble's bottom-right
                // corner, each popping in with a slight stagger.
                let mut badges = row()
                    .key(format!("reactions/{key}"))
                    .pin(None, None, Some(12.0), Some(-9.0))
                    .gap(4.0);
                for (i, emoji) in reactions.iter().enumerate() {
                    badges = badges.child(
                        el().key(format!("reaction/{key}/{i}"))
                            .h(20.0)
                            .px(6.0)
                            .center()
                            .radius(10.0)
                            .fill(c(SURFACE2))
                            .border(1.0, c("#3a3a3a"))
                            .shadow(2.0, 8.0, c("#00000066"))
                            .transition(
                                Transition::scale(0.7)
                                    .combined(Transition::opacity())
                                    .springs(motion::pair::POP),
                            )
                            .enter_in_instant()
                            .enter_delay(i as f32 * 0.05)
                            .child(
                                text(emoji.clone())
                                    .key(format!("reaction/{key}/{i}/text"))
                                    .font(body(13.0, 400.0))
                                    .color(c(TEXT)),
                            ),
                    );
                }
                wrap = wrap.child(badges);
            }
            row()
                .key(format!("urow/{key}"))
                .w_full()
                .justify_end()
                .child(wrap)
        }
        // Bubble-free wot reply run (design §3): no bubble fill and no
        // leader face/name — identity is the floating centre pill. The
        // finished "Worked N s" meta closes the run.
        Item::Assistant {
            key,
            text: txt,
            worked_s,
            scan,
            ..
        } => {
            let streaming = ses.streaming_turn.as_deref()
                == Some(item.key().strip_prefix("msg/").unwrap_or(""));
            // No per-run leader face/name: bot identity is the floating
            // centre pill, so assistant items render bubble-free text
            // only (plus the closing Worked meta below).
            let mut inner = col()
                .key(key.clone())
                .w_full()
                .motion(motion::REFLOW)
                .transition(enter_rise())
                .enter_in_instant()
                .enter_delay((window_rel_idx(ses, idx) % 5) as f32 * 0.03)
                .opacity(if ses.status == "paused" { 0.65 } else { 1.0 });
            let mut body_col = col()
                .key(format!("abody/{key}"))
                .w_full()
                .max_w(640.0)
                // Perf-UI1: while streaming, plain text only — no
                // markdown parse per token (the final frame at
                // `assistant_message_done` parses once, from cache).
                // Visual delta during the stream: raw markers/mentions
                // until the turn completes. One exception: when the
                // item's incremental `AssistantScan` (fed per delta at
                // fold time, so this is an O(1) flag read, never a
                // rescan) has flagged a >28-char token, the single
                // `text()` would shape that token on one line past the
                // window edge (probe: 4515pt) and hide the following
                // words — chunk it with plain `wrap_text` instead.
                // Short-token streams keep the single-text fast path.
                // Finished messages: word-span markdown (cached parse)
                // with the roster for @mention chips; over-long span
                // words are chunked at render (markdown::chunk_span_text)
                // so they wrap mid-token inside their box. This branch
                // used to fall back to plain wrap_text for the whole
                // message when a >28-char token (e.g. a link URL in the
                // raw text) or an @mention appeared anywhere in it —
                // which made **bold**/[links] render literally in
                // exactly the messages that contained URLs or mentions.
                .child(if streaming {
                    if scan.long {
                        wrap_text(
                            &format!("md-plain-wrap/{key}"),
                            txt,
                            c(TEXT),
                            body(15.0, 400.0),
                            None,
                        )
                    } else {
                        text(txt.clone())
                            .key(format!("md-plain/{key}"))
                            .font(body(15.0, 400.0))
                            .color(c(TEXT))
                            .w_full()
                    }
                } else {
                    markdown::render_markdown_parsed(&s.md_parsed(key, txt), Some(&s.bots), key)
                });
            if streaming {
                body_col = body_col.child(
                    el().key("stream-caret")
                        .mt(6.0)
                        .size(2.0, 14.0)
                        .radius(1.0)
                        .fill(c(TEXT3))
                        .looping(LoopSpec::opacity(1.06, 0.0, 0.15, 1.0).fps(30.0)),
                );
            }
            inner = inner.child(body_col);
            if let Some(worked) = worked_s {
                // Run scans run over the rendered window (absolute `idx`
                // translated), so a window starting mid-transcript closes
                // runs exactly as the full slice would at its tail.
                let window = window_items(ses);
                let rel = idx.checked_sub(window_from(ses));
                if rel.is_some_and(|r| assistant_run_last(window, r)) {
                    // Tool count inside this run, for the meta tail.
                    let mut tools = 0usize;
                    let mut i = rel.unwrap();
                    loop {
                        if matches!(&window[i], Item::Tool { .. }) {
                            tools += 1;
                        }
                        if i == 0 || assistant_run_start(window, i) {
                            break;
                        }
                        i -= 1;
                    }
                    let meta = if tools > 0 {
                        format!("Worked {worked} s · {tools} tools")
                    } else {
                        format!("Worked {worked} s")
                    };
                    inner = inner.child(
                        text(meta)
                            .key(format!("worked/{key}"))
                            .mt(6.0)
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3)),
                    );
                }
            }
            row()
                .key(format!("arow/{key}"))
                .w_full()
                .justify_start()
                .child(inner)
        }
        // Centred relay notice (Messages A fingerprint): hairlines either
        // side of the sender's own avatar face + neutral name, never a user
        // bubble. The relayed body sits below as a quiet left row, clamped
        // to 3 measured lines unless expanded (`relay/{key}` in `expanded`),
        // with a REFLOW-layout toggle. The muted time word rides the
        // divider only when the message ts is known (M-D1).
        Item::Relay {
            key,
            sender,
            text: txt,
            ts_ms,
            ..
        } => {
            let toggle = format!("relay/{key}");
            let show_all = s.expanded.contains(&toggle);
            // M-D2 measured clamp: budget against the relay body's real
            // laid-out width once reported; the 600px token measure
            // before the first report.
            let body_w = s
                .relay_widths
                .get(key)
                .copied()
                .filter(|w| *w > 0.0)
                .unwrap_or(RELAY_BODY_W);
            let (shown, needs_toggle) = relay_body_shown(txt, show_all, body_w);
            let face = match s.bot(sender) {
                Some(bot) => avatar(bot, 18.0, idx, false),
                None => el()
                    .key(format!("relay-face-fallback/{key}"))
                    .size(18.0, 18.0)
                    .radius(9.0)
                    .fill(c(SURFACE2))
                    .border(1.0, c(BORDER2))
                    .shrink(),
            };
            let mut sig = row()
                .key(format!("relay-sig/{key}"))
                .gap(6.0)
                .center_y()
                .shrink()
                .min_w(0.0)
                .child(face)
                .child(
                    text(sender.clone())
                        .font(body(13.0, 600.0))
                        .color(c(TEXT))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    text("messaged you".to_string())
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                );
            if let Some(time) = relay_time_label(*ts_ms) {
                sig = sig.child(
                    text(time)
                        .key(format!("relay-time/{key}"))
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                );
            }
            let relay_layout_key = key.clone();
            let mut body_col = col()
                .key(key.clone())
                .w_full()
                .gap(4.0)
                .motion(motion::REFLOW)
                .transition(enter_rise())
                .enter_in_instant()
                .enter_delay((window_rel_idx(ses, idx) % 5) as f32 * 0.03)
                .child(
                    row()
                        .key(format!("relay-divider/{key}"))
                        .w_full()
                        .gap(12.0)
                        .center_y()
                        .child(
                            el().key(format!("relay-rule-l/{key}"))
                                .grow(1.0)
                                .h(1.0)
                                .fill(c(BORDER2)),
                        )
                        .child(sig)
                        .child(
                            el().key(format!("relay-rule-r/{key}"))
                                .grow(1.0)
                                .h(1.0)
                                .fill(c(BORDER2)),
                        ),
                )
                .child(
                    row()
                        .key(format!("relay-body-row/{key}"))
                        .w_full()
                        .justify_start()
                        .child(
                            col()
                                .key(format!("relay-body/{key}"))
                                .w_full()
                                .max_w(RELAY_BODY_W)
                                // M-D2: report the body's laid-out
                                // width so the clamp budgets against
                                // the real measure. Unchanged widths
                                // (scroll moves included) are live-only.
                                .on_layout_tx(move |st: &mut State, rect: [f32; 4], tx: &mut Tx| {
                                    let w = rect[2];
                                    let old = st.relay_widths.get(&relay_layout_key).copied();
                                    match old {
                                        Some(old) if (old - w).abs() <= 0.5 => tx.live_only(),
                                        _ => {
                                            st.relay_widths.insert(relay_layout_key.clone(), w);
                                        }
                                    }
                                })
                                .child(wrap_text(
                                    &format!("relay-wrap/{key}"),
                                    &shown,
                                    c(TEXT2),
                                    body(15.0, 400.0),
                                    Some(&s.bots),
                                )),
                        ),
                );
            if needs_toggle {
                let on_key = toggle.clone();
                body_col = body_col.child(
                    row()
                        .key(format!("relay-more-row/{key}"))
                        .w_full()
                        .justify_start()
                        .child(
                            el().key(format!("relay-toggle/{key}"))
                                .role("button")
                                .label(if show_all {
                                    "Show less".to_string()
                                } else {
                                    "Show relay".to_string()
                                })
                                .h(28.0)
                                .px(12.0)
                                .center()
                                .radius(14.0)
                                .fill(c(SURFACE2))
                                .border(1.0, c(BORDER2))
                                .hover_fill(c(BUBBLE_BOT))
                                .shrink()
                                .press_scale(0.97)
                                .motion(motion::SNAP)
                                .token_press_motion(motion::INSTANT, motion::SNAP)
                                .on_press(move |st: &mut State| {
                                    if !st.expanded.remove(&on_key) {
                                        st.expanded.insert(on_key.clone());
                                    }
                                })
                                .child(
                                    text(if show_all {
                                        "Show less".to_string()
                                    } else {
                                        "Show relay".to_string()
                                    })
                                    .font(body(13.0, 600.0))
                                    .color(c(TEXT2)),
                                ),
                        ),
                );
            }
            body_col
        }
        // A lone tool item (the stream loop renders consecutive tools as
        // one group via `tool_group_view`): the same borderless step.
        Item::Tool { .. } => tool_step_view(s, ses, item, idx, session_accent_hex(s, ses)),
        Item::Notice {
            key,
            kind,
            title,
            detail,
        } => {
            // The two collapsed context notes attached to a user turn
            // (memory_recalled / skills_changed) render as a quiet meta
            // line, not the pill below; every other notice kind keeps it.
            if kind == "memory" || kind == "skills" {
                return context_note_view(s, key, kind, title, detail);
            }
            let dot = match kind.as_str() {
                "compacted" => "#5aa9ff",
                "skill_learned" => GREEN_OK,
                "error" => RED,
                "secret" => AMBER,
                "approval" => GREEN_OK,
                _ => TEXT3,
            };
            let expanded = s.expanded.contains(key);
            let mut col_el = col()
                .key(key.clone())
                .radius(14.0)
                .fill(c("#171717"))
                .border(1.0, c(BORDER2))
                .px(12.0)
                .py(7.0)
                .max_w(640.0)
                .motion(motion::REFLOW)
                .transition(enter_snap())
                .enter_in_instant()
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(
                            el().key("notice-dot")
                                .size(7.0, 7.0)
                                .radius(3.5)
                                .fill(c(dot))
                                .motion(motion::SNAP),
                        )
                        .child(
                            text(title.clone())
                                .font(body(13.0, 500.0))
                                .color(c(TEXT2))
                                .truncate(),
                        ),
                );
            if expanded && !detail.is_empty() {
                col_el = col_el.child(
                    rich_text(detail, c(TEXT3), body(13.0, 400.0))
                        .mt(6.0)
                        .w_full(),
                );
            }
            let toggle = key.clone();
            let col_el = if detail.is_empty() {
                col_el
            } else {
                col_el.on_press(move |st: &mut State| {
                    if !st.expanded.remove(&toggle) {
                        st.expanded.insert(toggle.clone());
                    }
                })
            };
            row()
                .key(format!("nrow/{key}"))
                .w_full()
                .justify_start()
                .child(col_el)
        }
    }
}

fn current_session_id(s: &State) -> String {
    match &s.sel {
        Sel::Session(id) => id.clone(),
        Sel::Draft => String::new(),
    }
}

/// Label for the "approve for session" button: plain when the daemon sent
/// no pattern, otherwise `For session · {pattern}` with the pattern cut to
/// ~32 chars (char-boundary safe ellipsis) so an exact interpreter command
/// cannot blow up the card. Display only — the daemon recomputes the key.
fn session_button_label(pattern: Option<&str>) -> String {
    match pattern {
        Some(p) if !p.is_empty() => {
            const MAX: usize = 32;
            if p.chars().count() > MAX {
                let head: String = p.chars().take(MAX).collect();
                format!("For session · {head}…")
            } else {
                format!("For session · {p}")
            }
        }
        _ => "For session".to_owned(),
    }
}

fn approval_view(ses: &Session, a: &Approval, idx: usize) -> El {
    let sid = ses.id.clone();
    let aid = a.id.clone();
    let mut lines = a.summary.splitn(2, '\n');
    let title = lines.next().unwrap_or(a.tool.as_str()).to_string();
    let subtitle = lines.next().unwrap_or("").to_string();
    let primary_label = a.primary.clone().unwrap_or_else(|| "Approve once".into());
    let secondary_label = a.secondary.clone();
    let mut buttons = row()
        .key("approval-buttons")
        .w_full()
        .gap(10.0)
        .mt(16.0)
        .flex_wrap();
    {
        let (sid1, aid1) = (sid.clone(), aid.clone());
        buttons = buttons.child(pill_button(
            "approval-primary".into(),
            primary_label,
            true,
            move |st: &mut State| {
                approve(st, &aid1, "approve_once", &sid1);
            },
        ));
    }
    if let Some(sec) = secondary_label {
        let a2 = a.clone();
        buttons = buttons.child(pill_button(
            "approval-secondary".into(),
            sec,
            false,
            move |st: &mut State| {
                edit_first(st, &a2);
            },
        ));
    } else {
        // Only offer "For session" when the daemon will honor it; for
        // non-session-approvable calls (MCP management, secrets) it is ignored.
        if a.session_approvable {
            let (sid2, aid2) = (sid.clone(), aid.clone());
            buttons = buttons.child(pill_button(
                "approval-session".into(),
                session_button_label(a.session_pattern.as_deref()),
                false,
                move |st: &mut State| {
                    approve(st, &aid2, "approve_for_session", &sid2);
                },
            ));
        }
        let (sid3, aid3) = (sid.clone(), aid.clone());
        buttons = buttons.child(pill_button(
            "approval-deny".into(),
            "Deny".into(),
            false,
            move |st: &mut State| {
                approve(st, &aid3, "deny", &sid3);
            },
        ));
    }
    let mut card = col()
        .key(format!("approval/{}", a.id))
        .w_full()
        .max_w(560.0)
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c("#2a2a2a"))
        .px(18.0)
        .py(16.0)
        .shadow(8.0, 24.0, c("#00000055"))
        .motion(motion::MORPH)
        .transition(enter_card())
        .transition_opacity_motion(
            Curve::tween(0.16, Easing::EASE_OUT),
            Curve::tween(0.11, Easing::EASE_IN),
        )
        .enter_in_instant()
        .enter_delay(idx as f32 * 0.05)
        .child(
            text("Needs your OK".to_string())
                .font(body(13.0, 600.0))
                .color(c("#8a8a8a")),
        )
        .child(
            wrap_text(
                &format!("approval-title/{}", a.id),
                &title,
                c("#ffffff"),
                body(16.5, 600.0),
                None,
            )
            .mt(6.0),
        );
    if !subtitle.is_empty() {
        card = card.child(
            wrap_text(
                &format!("approval-subtitle/{}", a.id),
                &subtitle,
                c("#9a9a9a"),
                body(13.5, 400.0),
                None,
            )
            .mt(3.0),
        );
    }
    card = card.child(buttons);
    row()
        .key(format!("approval-row/{}", a.id))
        .w_full()
        .justify_start()
        .child(card)
}

fn secret_view(s: &State, ses: &Session, sec: &SecretReq, draft_idx: usize) -> El {
    let sid = ses.id.clone();
    let req = sec.clone();
    let hosts_note = if sec.hosts.is_empty() {
        "No hosts suggested — this secret will ask every time.".to_string()
    } else {
        format!("Allowed hosts: {}", sec.hosts.join(", "))
    };
    let idx = draft_idx;
    let field = text_input(&s.secret_drafts[idx].1, body(14.0, 400.0))
        .key(format!("secret-input/{}", sec.id))
        .label(format!("Secret {}", sec.name))
        .placeholder(
            "Value — stored in the vault, never shown to the wot",
            c(TEXT3),
        )
        .color(c(TEXT))
        .align_y(Align::Center)
        .secure()
        .grow(1.0)
        .h(40.0)
        .px(12.0)
        .radius(10.0)
        .fill(c("#101010"))
        .border(1.0, c(BORDER3))
        .motion(motion::SNAP)
        .on_edit(move |st: &mut State| &mut st.secret_drafts[idx].1);
    let (sid1, req1) = (sid.clone(), req.clone());
    let submit = pill_button(
        "secret-submit".into(),
        "Store secret".into(),
        true,
        move |st: &mut State| {
            let v = st
                .secret_drafts
                .iter()
                .find(|(k, _)| k == &req1.id)
                .map(|(_, d)| d.text.clone())
                .filter(|x| !x.trim().is_empty());
            submit_secret(st, &sid1, &req1, v);
        },
    );
    let (sid2, req2) = (sid.clone(), req.clone());
    let decline = pill_button(
        "secret-decline".into(),
        "Decline".into(),
        false,
        move |st: &mut State| {
            submit_secret(st, &sid2, &req2, None);
        },
    );
    col()
        .key(format!("secret/{}", sec.id))
        .w_full()
        .max_w(560.0)
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(AMBER))
        .px(18.0)
        .py(16.0)
        .motion(motion::MORPH)
        .transition(enter_card())
        .enter_in_instant()
        .child(
            text("Needs a secret".to_string())
                .font(body(13.0, 600.0))
                .color(c(AMBER)),
        )
        .child(
            wrap_text(
                &format!("secret-title/{}", sec.id),
                &format!("{} — vault it", sec.name),
                c("#ffffff"),
                body(16.0, 600.0),
                None,
            )
            .mt(6.0),
        )
        .child(
            wrap_text(
                &format!("secret-desc/{}", sec.id),
                &sec.description,
                c(TEXT2),
                body(13.0, 400.0),
                None,
            )
            .mt(3.0),
        )
        .child(row().mt(10.0).child(field))
        .child(
            wrap_text(
                &format!("secret-hosts/{}", sec.id),
                &hosts_note,
                c(TEXT3),
                body(13.0, 400.0),
                None,
            )
            .mt(6.0),
        )
        .child(row().gap(10.0).mt(14.0).child(submit).child(decline))
}

/// Uniform wot row (Sidebar winner): every wot is the same h44 row —
/// its own 28px blob face, name + one-line preview truncating in-row,
/// and a small dot that is this wot's own accent while running (data,
/// not chrome). Selected = the same neutral raised fill for every wot.
/// Wot-row highlight: only while viewing this wot's persistent
/// (kind-less, incl. legacy peer) session. A quick chat (kind=chat)
/// selected from the Chats section highlights its chat row only —
/// the wot row stays unselected even though the chat is this wot's.
fn bot_row_selected(s: &State, bot_id: &str) -> bool {
    match &s.sel {
        Sel::Session(id) => s.session(id).is_some_and(|x| {
            x.bot == bot_id && !matches!(x.kind.as_deref(), Some("chat" | "sub" | "job"))
        }),
        Sel::Draft => false,
    }
}

fn bot_row(s: &State, bot: &Bot, idx: usize) -> El {
    let selected = bot_row_selected(s, &bot.id);
    let id = bot.id.clone();
    // F11: prettified once per row (label + name text share it).
    let pretty = prettify(&bot.id);
    // Needs-approval row: the click goes straight to the awaiting session
    // (a main, or a legacy peer) where the card can be answered.
    let awaiting = awaiting_approval_session(s, &bot.id);
    let mut row_el = el()
        .key(format!("botrow/{}", bot.id))
        .role("button")
        .label(pretty.clone())
        .w_full()
        .h(44.0)
        .px(10.0)
        .radius(10.0)
        .center_y()
        .hover_fill(c(SURFACE))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_delay(idx as f32 * 0.04)
        .on_press(move |st: &mut State| match &awaiting {
            Some(sid) => open_session_by_id(st, sid),
            None => open_bot(st, &id),
        });
    if selected {
        row_el = row_el.fill(c(SURFACE2));
    }
    let dot_fill = match bot.status.as_str() {
        "running" => c(ACCENTS[bot.accent % ACCENTS.len()].0),
        "awaiting_approval" => c(AMBER),
        "paused" => c(RED),
        _ => c(BORDER3),
    };
    // Living row (design §3): activity only from real state; idle rows
    // are exactly the static row. Read the per-bot precomputed entry
    // (MED 5, built in poll); the on-the-fly derivation is only a
    // fallback for a view rendered before the first poll built it.
    let (activity, expr, settle_gen) = match s.bot_activity_map.get(&bot.id) {
        Some(p) => (p.activity.clone(), p.expr, p.settle_gen),
        None => {
            let bot_sessions: Vec<&Session> =
                s.sessions.iter().filter(|x| x.bot == bot.id).collect();
            (
                bot_activity(&bot.status, &bot_sessions),
                activity_expr(&bot.status, &bot_sessions),
                bot_settle_gen(&bot_sessions),
            )
        }
    };
    let accent_hex = ACCENTS[bot.accent % ACCENTS.len()].0;
    // The wrapper always mounts so the face keeps one node path (and its
    // blink/breathe loop phase) when the row turns active or idle; only
    // the active breathe loop toggles on it.
    let mut face = el().key("botrow-face-breathe").size(28.0, 28.0).shrink();
    if matches!(
        activity,
        Some((
            BotActivity::Thinking | BotActivity::Tool | BotActivity::Editing | BotActivity::Memory,
            _
        ))
    ) {
        face = face.looping(LoopSpec::scale(1.6, idx as f64 * 0.2, 0.95, 1.06).fps(30.0));
    }
    let face = face.child(avatar_with(
        bot,
        28.0,
        idx,
        bot.status == "running",
        expr,
        settle_gen,
    ));
    let preview = match &activity {
        Some((_, Some(verb))) => text(verb.clone())
            .key(format!("bot-activity/{verb}"))
            .font(body(13.0, 400.0))
            .color(c(TEXT3))
            .truncate(),
        _ => text(bot.preview.clone())
            .key("bot-preview")
            .font(body(13.0, 400.0))
            .color(c(TEXT3))
            .truncate(),
    };
    let dot_fill = match activity {
        Some((kind, _)) => activity_dot_fill(kind, accent_hex),
        None => dot_fill,
    };
    let trailing = el()
        .key("botrow-dot")
        .size(8.0, 8.0)
        .radius(4.0)
        .fill(dot_fill)
        .ml(8.0)
        .shrink();
    row_el
        .child(face)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .ml(10.0)
                .child(
                    text(pretty)
                        .key("bot-name")
                        .font(body(14.0, 600.0))
                        .color(c(TEXT))
                        .truncate(),
                )
                .child(preview),
        )
        .child(trailing)
}

fn mini_pill(key: &str, label: &str, accent: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .h(30.0)
        .px(11.0)
        .center()
        .radius(15.0)
        .fill(if accent { c("#f5f5f5") } else { c("#1a1a1a") })
        .border(1.0, if accent { c("#f5f5f5") } else { c(BORDER3) })
        .hover_fill(if accent { c("#ffffff") } else { c("#2a2a2a") })
        .press_scale(0.96)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(on_press)
        .shrink()
        .min_w(0.0)
        .child(
            text(label.to_string())
                .font(body(13.0, 600.0))
                .color(if accent { c("#111111") } else { c(TEXT) })
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

/// Sidebar section label (winner): small bold plain muted text, no
/// uppercase tint, no dot bullet.
fn section_label(key: &str, label: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .ml(10.0)
        .mt(16.0)
        .mb(6.0)
        .font(body(13.0, 600.0))
        .color(c(TEXT3))
}

/// Pinned Library icon row (Sidebar winner): five equal cells, each a
/// drawn 16px icon centred over its 13px label; press navigates to the
/// existing page. Active cell is the neutral raised state (icon + label
/// brightest text) — no accent dot anywhere. The nav word is "MCP".
fn library_icon_row(s: &State) -> El {
    let items: [(&str, NavIcon, Page); 5] = [
        ("Memory", NavIcon::Memory, Page::Memory),
        ("Skills", NavIcon::Skills, Page::Skills),
        ("MCP", NavIcon::Mcp, Page::Mcp),
        ("Jobs", NavIcon::Jobs, Page::Jobs),
        ("Secrets", NavIcon::Secrets, Page::Secrets),
    ];
    let mut r = row().key("library-icons").w_full().mt(2.0).px(2.0).gap(2.0);
    for &(label, icon, page) in items.iter() {
        let active = s.page == page;
        let colour = if active { TEXT } else { TEXT3 };
        r = r.child(
            el().key(format!("library-cell-{label}"))
                .role("button")
                .label(label.to_string())
                .grow(1.0)
                .h(52.0)
                .center()
                .radius(8.0)
                .hover_fill(c(SURFACE))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    st.page = page;
                })
                .child(
                    col()
                        .key(format!("library-cell-inner-{label}"))
                        .child(
                            row()
                                .key(format!("library-cell-icon-{label}"))
                                .center()
                                .child(nav_icon(icon, &format!("library-icon-{label}"), colour)),
                        )
                        .child(
                            row()
                                .key(format!("library-cell-label-{label}"))
                                .mt(2.0)
                                .center()
                                .child(
                                    text(label.to_string())
                                        .font(body(13.0, 500.0))
                                        .color(c(colour)),
                                ),
                        ),
                ),
        );
    }
    r
}

/// Rail gear (Jobs rail): a 28 px box with a 20 px gear centred in
/// it. Tooth/disc gear drawn on a 16 px grid, scaled by 20/16. The
/// 16 px menu-slot version is `NavIcon::Gear`.
fn settings_gear(key: &str, colour: &str) -> El {
    const BOX: f32 = 28.0;
    const K: f32 = 20.0 / 16.0;
    let mid = BOX / 2.0;
    let mut s = el().key(key.to_string()).size(BOX, BOX).shrink();
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::FRAC_PI_4;
        let cx = mid + 5.25 * K * a.sin();
        let cy = mid - 5.25 * K * a.cos();
        s = s.child(ni_bar(
            &format!("{key}-tooth{k}"),
            cx - 1.75 * K,
            cy - 2.25 * K,
            3.5 * K,
            4.5 * K,
            0.8 * K,
            a,
            colour,
        ));
    }
    let d = 11.0 * K;
    s.child(ni_bar(
        &format!("{key}-disc"),
        mid - d / 2.0,
        mid - d / 2.0,
        d,
        d,
        d / 2.0,
        0.0,
        colour,
    ))
}

/// Expanded-set key for the chat-header overflow (`…`) menu. The
/// relocated profile menu reuses this key (and `dismiss_keys_outside`
/// below) rather than open-coding another literal.
pub(crate) const HEADER_MENU_KEY: &str = "header-menu-open";

/// Non-blocking outside-press dismissal for a popup card, on the
/// kit's `El::on_any_press` observer (runs before the press's target
/// actions and cannot cancel them, so a bot-row switch or composer
/// focus under the press still happens): a press outside the card
/// (`p.x`/`p.y` are card-local, `p.w`/`p.h` its size) and outside the
/// caller's `exempt` trigger region runs `close`. Presses inside the
/// card never close — item presses act and close themselves. The
/// trigger region must be exempt: observers run before the trigger's
/// own `on_press` toggle, so dismissing there would close-then-reopen.
fn dismiss_outside<F, C>(el: El, exempt: F, close: C) -> El
where
    F: Fn(PointerEvent) -> bool + 'static,
    C: Fn(&mut State) + 'static,
{
    el.on_any_press(move |s: &mut State, _btn, p, _tx| {
        if p.x >= 0.0 && p.y >= 0.0 && p.x <= p.w && p.y <= p.h {
            return;
        }
        if exempt(p) {
            return;
        }
        close(s);
    })
}

/// `dismiss_outside` for the common case: closing drops `keys` from
/// `expanded`.
fn dismiss_keys_outside<F>(el: El, exempt: F, keys: Vec<String>) -> El
where
    F: Fn(PointerEvent) -> bool + 'static,
{
    dismiss_outside(el, exempt, move |s: &mut State| {
        for k in &keys {
            s.expanded.remove(k);
        }
    })
}

/// Chat-header overflow menu (winner): one card of icon+label rows
/// (Memory, Skills, MCP, Persona, Settings) separated by hairlines,
/// POP-entering when the `…` button toggles it. Every press closes
/// the menu and acts: pages navigate, Persona opens the existing
/// wot-admin modal flow.
fn overflow_menu(persona_bot: &str) -> El {
    let items: [(&str, NavIcon, Option<Page>); 5] = [
        ("Memory", NavIcon::Memory, Some(Page::Memory)),
        ("Skills", NavIcon::Skills, Some(Page::Skills)),
        ("MCP", NavIcon::Mcp, Some(Page::Mcp)),
        ("Persona", NavIcon::Persona, None),
        ("Settings", NavIcon::Gear, Some(Page::Settings)),
    ];
    let mut menu = col()
        .key("header-menu")
        .w(220.0)
        .px(6.0)
        .py(6.0)
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .motion(motion::POP)
        .enter_in_instant();
    for (i, (label, icon, page)) in items.iter().enumerate() {
        if i > 0 {
            menu = menu.child(hairline_el(&format!("header-menu-div-{i}"), BORDER));
        }
        let page = *page;
        let persona_bot = persona_bot.to_string();
        menu = menu.child(
            el().key(format!("header-menu-{label}"))
                .role("button")
                .label(label.to_string())
                .w_full()
                .h(32.0)
                .px(8.0)
                .radius(8.0)
                .center_y()
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    st.expanded.remove(HEADER_MENU_KEY);
                    match page {
                        Some(p) => st.page = p,
                        None => wot_admin::open_edit(st, &persona_bot),
                    }
                })
                .child(nav_icon(*icon, &format!("header-menu-icon-{label}"), TEXT3))
                .child(
                    text(label.to_string())
                        .ml(8.0)
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        );
    }
    // Outside press closes (non-blocking: the press below still acts).
    // The `…` trigger sits above the card's right edge (card right =
    // button right, card top 64 vs button y12..44): exempt that strip
    // so the button's own toggle is the only closer there.
    dismiss_keys_outside(
        menu,
        |p: PointerEvent| p.x >= p.w - 32.0 && p.y < 0.0,
        vec![HEADER_MENU_KEY.to_string()],
    )
}

/// Profile popup: the overflow card's styling with a single Settings
/// row, POP-entering above the profile row when the row toggles it.
/// Pressing Settings closes both header menus (the profile menu and
/// the overflow menu, mutually exclusive with this one) and navigates.
fn profile_menu() -> El {
    let card = col()
        .key("profile-menu")
        .w(220.0)
        .px(6.0)
        .py(6.0)
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .motion(motion::POP)
        .enter_in_instant()
        .child(
            el().key("profile-menu-Settings")
                .role("button")
                .label("Settings".to_string())
                .w_full()
                .h(32.0)
                .px(8.0)
                .radius(8.0)
                .center_y()
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    st.expanded.remove(PROFILE_MENU_KEY);
                    st.expanded.remove(HEADER_MENU_KEY);
                    st.page = Page::Settings;
                })
                .child(nav_icon(NavIcon::Gear, "profile-menu-icon-Settings", TEXT3))
                .child(
                    text("Settings".to_string())
                        .ml(8.0)
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        );
    // Outside press closes (non-blocking). The trigger — the profile
    // row — sits BELOW the card (the card floats above it), so exempt
    // the row band under the card; the row's own toggle stays the only
    // closer there.
    dismiss_keys_outside(
        card,
        |p: PointerEvent| p.y > p.h && p.y < p.h + 64.0 && p.x >= 0.0 && p.x <= p.w + 16.0,
        vec![PROFILE_MENU_KEY.to_string()],
    )
}

/// Expanded-set keys for the header overflow menu and the profile
/// popup. The two menus are mutually exclusive: opening either one
/// removes the other's key (and a menu item press removes its own).
const PROFILE_MENU_KEY: &str = "profile-menu-open";

/// Expanded-set key for the floating centre-pill bot menu (closed by
/// default; cleared on every draft/session switch — `open_bot`,
/// `new_chat`, `open_session_by_id`).
const CENTRE_BOT_MENU_KEY: &str = "centre-bot-menu-open";

/// Close the centre-bot menu and reset its search state (query,
/// keyboard selection, field focus). Every close point goes through
/// here: pill toggle, `select_centre_bot`, Esc, and the draft/session
/// switches (`open_bot`, `new_chat`, `open_session_by_id`).
fn close_centre_menu(s: &mut State) {
    s.expanded.remove(CENTRE_BOT_MENU_KEY);
    s.centre_query.clear();
    s.centre_query.focused = false;
    s.centre_sel = None;
}

/// Pill press: open with the search field focused (model-driven
/// `TextEdit.focused`, the kit's proven focus path — the field mounts
/// already focused so typing searches at once) or close and hand
/// typing back to the composer.
fn toggle_centre_menu(s: &mut State) {
    // Defence in depth: the pill is interactive only in a draft (a
    // started session's bot is fixed), so a stray press there is a no-op.
    if !matches!(s.sel, Sel::Draft) {
        return;
    }
    if s.expanded.contains(CENTRE_BOT_MENU_KEY) {
        close_centre_menu(s);
        s.draft.focused = true;
    } else {
        s.expanded.insert(CENTRE_BOT_MENU_KEY.to_string());
        s.centre_query.clear();
        s.centre_sel = None;
        s.centre_query.focused = true;
    }
}

/// Bots matching the centre-menu query, in `bots` order: the exact
/// @mention-popup semantics (`filter_by_query` — prefix match on id
/// or prettified name, case-insensitive, substring fallback; empty
/// query = all).
fn centre_bot_matches(bots: &[Bot], query: &str) -> Vec<usize> {
    let forms: Vec<Vec<String>> = bots
        .iter()
        .map(|b| vec![b.id.clone(), prettify(&b.id)])
        .collect();
    filter_by_query(&forms, query)
}

/// Centre-menu search-field keys (`text_input.on_input_key`): Enter
/// opens the keyboard-selected (else first filtered) bot's chat and
/// returns focus to the composer; Esc closes likewise; Up/Down move
/// the selection (clamped, no wrap); edit keys reset the selection
/// and type through. Returns true = consumed.
fn centre_menu_on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let filtered = centre_bot_matches(&s.bots, &s.centre_query.text);
    let n = filtered.len();
    match &ev.key {
        Key::Enter => {
            if n == 0 {
                return true;
            }
            let i = s.centre_sel.filter(|&i| i < n).unwrap_or(0);
            let bid = s.bots[filtered[i]].id.clone();
            select_centre_bot(s, &bid);
            tx.focus("composer", false);
            true
        }
        Key::Escape => {
            close_centre_menu(s);
            tx.focus("composer", false);
            true
        }
        Key::Down => {
            if n > 0 {
                let next = match s.centre_sel.filter(|&i| i < n) {
                    None => 0,
                    Some(i) => (i + 1).min(n - 1),
                };
                s.centre_sel = Some(next);
            }
            true
        }
        Key::Up => {
            if n > 0 {
                let next = match s.centre_sel.filter(|&i| i < n) {
                    None => n - 1,
                    Some(i) => i.saturating_sub(1),
                };
                s.centre_sel = Some(next);
            }
            true
        }
        Key::Text(_) | Key::Backspace | Key::Delete => {
            s.centre_sel = None;
            false
        }
        _ => false,
    }
}

/// Centre-pill menu selection. In draft it sets the bot the next chat
/// starts with. In a started session the session's bot is fixed and
/// the pill is static, so selection there is unreachable — and if it
/// somehow fires it is a no-op beyond closing the menu: it never
/// creates a draft or repoints the next chat (switching bots is the
/// sidebar's job, via `open_bot`).
fn select_centre_bot(s: &mut State, bot_id: &str) {
    close_centre_menu(s);
    // The search field held focus while the menu was open; typing
    // belongs to the composer again (mouse picks land here too).
    s.draft.focused = true;
    if matches!(s.sel, Sel::Draft) {
        s.draft_bot = bot_id.to_string();
        s.selected_bot = bot_id.to_string();
    }
}

/// Toggle `key` in `s.expanded`; returns the new open state.
fn toggle_expanded_key(s: &mut State, key: &str) -> bool {
    if s.expanded.remove(key) {
        false
    } else {
        s.expanded.insert(key.to_string());
        true
    }
}

/// Small drawn down-chevron in a 16px slot (settings-dropdown
/// geometry); the slot rotates PI on SNAP when open.
fn centre_chevron(key: &str, open: bool) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .rotate(if open { std::f32::consts::PI } else { 0.0 })
        .motion(motion::SNAP)
        .child(
            el().key(format!("{key}/arm-l"))
                .absolute(0.0, 5.0)
                .size(9.0, 2.0)
                .radius(1.0)
                .fill(c(TEXT3))
                .rotate(0.785),
        )
        .child(
            el().key(format!("{key}/arm-r"))
                .absolute(7.0, 5.0)
                .size(9.0, 2.0)
                .radius(1.0)
                .fill(c(TEXT3))
                .rotate(-0.785),
        )
}

/// Which composer trigger the final token opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TriggerKind {
    Mention,
    Command,
}

/// Trailing composer trigger: the final whitespace-delimited token
/// starts with `@` (mention) or `/` (command) at text start or after
/// whitespace — never mid-word (`a@b`, `and/or`). A bare `@`/`/`
/// (empty query) triggers too. Returns (byte index of the trigger
/// char, query after it, kind).
fn composer_trigger(text: &str) -> Option<(usize, String, TriggerKind)> {
    let mut start = 0usize;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            start = i + c.len_utf8();
        }
    }
    let token = &text[start..];
    token
        .strip_prefix('@')
        .map(|q| (start, q.to_string(), TriggerKind::Mention))
        .or_else(|| {
            token
                .strip_prefix('/')
                .map(|q| (start, q.to_string(), TriggerKind::Command))
        })
}

fn trigger_key(query: &str, kind: TriggerKind) -> String {
    format!(
        "{}:{query}",
        if kind == TriggerKind::Mention {
            "m"
        } else {
            "c"
        }
    )
}

/// Lowercased, whitespace-free comparison form (`Launch Bot` → `launchbot`).
fn mention_key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Prefix match (case-insensitive, per item any of its name forms),
/// falling back to substring when no prefix hits; empty query = all.
fn filter_by_query(forms: &[Vec<String>], query: &str) -> Vec<usize> {
    let q = mention_key(query);
    if q.is_empty() {
        return (0..forms.len()).collect();
    }
    let mut hits: Vec<usize> = forms
        .iter()
        .enumerate()
        .filter(|(_, fs)| fs.iter().any(|f| mention_key(f).starts_with(&q)))
        .map(|(i, _)| i)
        .collect();
    if hits.is_empty() {
        hits = forms
            .iter()
            .enumerate()
            .filter(|(_, fs)| fs.iter().any(|f| mention_key(f).contains(&q)))
            .map(|(i, _)| i)
            .collect();
    }
    hits
}

/// Known-bot lookup for a mention token (exact, case-insensitive, on
/// the bot id or its spaceless display name).
fn mention_token_bot(bots: &[Bot], token: &str) -> Option<usize> {
    let key = mention_key(token);
    if key.is_empty() {
        return None;
    }
    bots.iter()
        .position(|b| mention_key(&b.id) == key || mention_key(&prettify(&b.id)) == key)
}

/// Split a raw word into its `@name` core and trailing punctuation
/// suffix (`@jarvis,` → `@jarvis` + `,`). None when not a mention word.
fn split_mention_word(word: &str) -> Option<(String, String)> {
    let rest = word.strip_prefix('@')?;
    let name_len = rest.trim_end_matches(['.', ',', '!', '?', ';', ':']).len();
    let name = &rest[..name_len];
    if name.is_empty() {
        return None;
    }
    Some((format!("@{name}"), rest[name_len..].to_string()))
}

#[allow(dead_code)] // scan-test reference implementation; see `flags` note
fn has_mention_token(text: &str) -> bool {
    text.split_whitespace()
        .any(|w| split_mention_word(w).is_some())
}

/// A completed typed mention ending exactly at `caret`: the final
/// token of `text[..caret]` is `@<known bot>` (exact id or display
/// form, via `mention_token_bot`) and is not already a pill. Returns
/// the byte range to pill-ify and the bot index. Partial (`@def`),
/// unknown (`@jarvis`), and punctuation-suffixed (`@data-bot,`)
/// tokens never convert — only a space-terminated exact token does.
fn typed_mention_at_caret(
    bots: &[Bot],
    text: &str,
    caret: usize,
    pill_ranges: &[std::ops::Range<usize>],
) -> Option<(std::ops::Range<usize>, usize)> {
    let caret = caret.min(text.len());
    let (at, query, TriggerKind::Mention) = composer_trigger(&text[..caret])? else {
        return None;
    };
    if query.is_empty() || pill_ranges.iter().any(|r| r.start < caret && at < r.end) {
        return None;
    }
    let bi = mention_token_bot(bots, &query)?;
    Some((at..caret, bi))
}

/// Snapshot the draft's mention pills fully inside `..upto`, for
/// re-installing after a `replace_text` (which wipes marks) whose
/// prefix text is unchanged — slash/popup completions at the tail.
fn draft_pills_before(draft: &TextEdit, upto: usize) -> Vec<MarkRange> {
    draft
        .pills()
        .filter(|(r, _)| r.end <= upto)
        .map(|(r, id)| MarkRange::new(r, Mark::Pill(id.to_string())))
        .collect()
}

/// Replace the draft text, restoring pills from `keep` (captured by
/// `draft_pills_before` on the prefix this replacement preserves).
fn replace_draft_text_keep_pills(s: &mut State, new: String, keep: Vec<MarkRange>) {
    s.draft.replace_text(new);
    if !keep.is_empty() {
        s.draft.set_marks(keep);
    }
}

/// Replace from byte `at` (the trigger char) to end-of-text with
/// `replacement` (insertions carry their trailing space).
fn apply_trigger_insert(text: &str, at: usize, replacement: &str) -> String {
    let mut out = String::with_capacity(at + replacement.len());
    out.push_str(&text[..at]);
    out.push_str(replacement);
    out
}

/// What a slash row does on activation. Every command here is real
/// in the shipped clients (or wired by this build): `/compact` text
/// is executed by `send_current`'s parse, `/models`/`/usage` open
/// panels, `/undo` recalls locally. No invented commands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SlashAction {
    /// Insert `/name ` text completion (send-path executes it).
    Insert,
    OpenModels,
    OpenUsage,
    Recall,
}

struct SlashCommand {
    name: &'static str,
    desc: &'static str,
    args: &'static str,
    action: SlashAction,
}

const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        name: "compact",
        desc: "Compact this chat's context",
        args: "[focus]",
        action: SlashAction::Insert,
    },
    SlashCommand {
        name: "models",
        desc: "Pick the model for your next message",
        args: "",
        action: SlashAction::OpenModels,
    },
    SlashCommand {
        name: "usage",
        desc: "Show session usage",
        args: "",
        action: SlashAction::OpenUsage,
    },
    SlashCommand {
        name: "undo",
        desc: "Recall your last message to edit and resend",
        args: "",
        action: SlashAction::Recall,
    },
];

const MODELS_PANEL_KEY: &str = "models-panel-open";
const USAGE_PANEL_KEY: &str = "usage-panel-open";

/// Reset the `/models` search state (query, highlight, field focus)
/// and the picker step. Every panel close goes through
/// `close_panels` (and every open through `open_panel`), so neither
/// the query nor step 2 survives a close/reopen.
fn reset_model_search(s: &mut State) {
    s.model_query.clear();
    s.model_query.focused = false;
    s.model_sel = None;
    s.model_step = ModelPickerStep::Models;
}

/// Open exactly one composer panel (models/usage), reset popup state.
/// Opening `/models` focuses its search field (model-driven
/// `TextEdit.focused`, the centre-menu path) so typing filters at once.
fn open_panel(s: &mut State, key: &str) {
    s.expanded.remove(MODELS_PANEL_KEY);
    s.expanded.remove(USAGE_PANEL_KEY);
    s.expanded.insert(key.to_string());
    s.popup_sel = None;
    s.popup_dismissed = None;
    if key == MODELS_PANEL_KEY {
        reset_model_search(s);
        s.model_query.focused = true;
        // Load the saved defaults first (the picker must not depend on
        // Settings having been opened), sanitizing the saved/one-shot
        // effort for the effective model.
        settings_page::reload_saved_defaults(s);
        request_models(s);
    }
    if key == USAGE_PANEL_KEY {
        request_go_usage(s);
    }
}

fn close_panels(s: &mut State) {
    s.expanded.remove(MODELS_PANEL_KEY);
    s.expanded.remove(USAGE_PANEL_KEY);
    reset_model_search(s);
}

fn panel_is_open(s: &State) -> bool {
    s.expanded.contains(MODELS_PANEL_KEY) || s.expanded.contains(USAGE_PANEL_KEY)
}

/// The daemon-broadcast default model (`BotInfo.model_role_default`):
/// the default bot's value, else the `default_bot()` bot's, else the
/// first non-empty. `None` when no bot carries one (demo seed / old
/// daemon / not yet listed).
fn daemon_default_model(s: &State) -> Option<String> {
    let pick = |b: &Bot| {
        let t = b.model_role_default.trim();
        (!t.is_empty()).then(|| t.to_string())
    };
    s.bots
        .iter()
        .find(|b| b.is_default)
        .and_then(pick)
        .or_else(|| s.bot(&s.default_bot()).and_then(pick))
        .or_else(|| s.bots.iter().find_map(pick))
}

/// Effective saved-default model, in precedence order: the daemon's
/// `BotInfo.model_role_default` (always the saved truth, refreshed on
/// every `list_bots` poll), then the locally loaded settings text,
/// else the built-in kimi-k3 fallback the settings page documents.
/// Picker chosen/first/Default-badge all derive from this, so a chat
/// opened before Settings ever was shows the saved model, not the
/// fallback.
fn effective_default_model(s: &State) -> String {
    if let Some(m) = daemon_default_model(s) {
        return m;
    }
    let t = s.settings.default_model.text.trim();
    if t.is_empty() {
        "kimi-k3".to_string()
    } else {
        t.to_string()
    }
}

/// Picker rows: the effective default first, then the daemon model
/// list (`State.models`) when it ever arrives, else the settings
/// page's two known fallbacks. Deduped, trimmed.
fn model_picker_options(s: &State) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |m: &str, out: &mut Vec<String>| {
        let m = m.trim();
        if !m.is_empty() && !out.iter().any(|x| x == m) {
            out.push(m.to_string());
        }
    };
    push(&effective_default_model(s), &mut out);
    if s.models.is_empty() {
        for m in ["kimi-k3", "deepseek-v4.1-flash"] {
            push(m, &mut out);
        }
    } else {
        for m in &s.models {
            push(&m.id, &mut out);
        }
    }
    out
}

/// Models matching the panel query, in picker order: case-insensitive
/// substring of the id; an empty/whitespace query matches all (pure,
/// unit-testable).
fn filter_model_options(options: &[String], query: &str) -> Vec<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return options.to_vec();
    }
    options
        .iter()
        .filter(|m| m.to_lowercase().contains(&q))
        .cloned()
        .collect()
}

/// The filtered rows the `/models` panel renders (and its keyboard
/// navigation indexes).
fn filtered_model_options(s: &State) -> Vec<String> {
    filter_model_options(&model_picker_options(s), &s.model_query.text)
}

/// The model the picker is showing/selecting: the one-shot draft
/// model when picked, else the saved default.
fn picker_chosen_model(s: &State) -> String {
    s.draft_model
        .clone()
        .unwrap_or_else(|| effective_default_model(s))
}

/// Step-2 thinking options for `model` (Auto + its ladder from the
/// settings-page helpers), excluding any stale unsupported entry.
fn thinking_options_for(s: &State, model: &str) -> Vec<settings_page::EffortOption> {
    settings_page::effort_options(model, &s.models, s.draft_effort.as_deref())
        .into_iter()
        .filter(|o| !o.unsupported)
        .collect()
}

/// Step 1 → step 2 transition: set/clear the one-shot draft model
/// (the wire attach happens in `send_current`) and advance the panel
/// to that model's thinking options, replacing the model list. The
/// model is provisional from here on: Back/Esc return to the list
/// with it kept, × keeps it as-is (effort Auto unless one was
/// already carried over), and picking a thinking option closes the
/// panel (`select_draft_effort`). An effort the new model doesn't
/// offer resets to Auto (the settings ladder rule), a supported one
/// carries over. The search clears; the step-2 highlight starts on
/// the active thinking option.
fn select_draft_model(s: &mut State, model: Option<String>) {
    let target = model.clone().unwrap_or_else(|| effective_default_model(s));
    s.draft_effort =
        settings_page::effort_after_model_change(&target, &s.models, s.draft_effort.take());
    s.draft_model = model;
    s.model_step = ModelPickerStep::Thinking;
    s.model_query.clear();
    s.model_query.focused = false;
    let options = thinking_options_for(s, &target);
    s.model_sel = options.iter().position(|o| o.active);
}

/// Step 2 → step 1 transition (Back affordance / Esc): the model
/// stays the draft model and is highlighted in the full list; the
/// search field is empty again and regains focus.
fn back_to_models(s: &mut State) {
    s.model_step = ModelPickerStep::Models;
    s.model_query.clear();
    s.model_query.focused = true;
    let target = picker_chosen_model(s);
    let options = model_picker_options(s);
    s.model_sel = options.iter().position(|m| m == &target);
}

/// Thinking-option selection transition (step 2): set the one-shot draft effort
/// (wire string; `None` = Auto, which clears it — Auto is represented
/// by absence in `TurnOptions`, never an `"auto"` wire value), close
/// the panel and hand typing back to the composer.
fn select_draft_effort(s: &mut State, effort: Option<String>) {
    s.draft_effort = effort.filter(|w| w != "auto");
    close_panels(s);
    s.draft.focused = true;
}

/// `/models` panel footer line: the current one-shot selection
/// (chosen model + effort label, Auto when unset) and its scope.
fn draft_selection_summary(s: &State) -> String {
    let chosen = s
        .draft_model
        .clone()
        .unwrap_or_else(|| effective_default_model(s));
    match &s.draft_effort {
        Some(w) => format!(
            "{} \u{00b7} {} \u{00b7} Applies to your next message",
            chosen,
            settings_page::effort_wire_label(w)
        ),
        None => format!("{chosen} \u{00b7} Auto \u{00b7} Applies to your next message"),
    }
}

/// `TurnOptions` for the next send: `{models:[chosen]}` when an
/// explicit one-shot model is picked and/or `{effort:"<wire>"}` when
/// a one-shot effort is picked, else `{}` (saved defaults). Auto is
/// absence: no effort key is sent, matching the daemon's
/// `EffortChoice::Auto -> None` (saved default effort) mapping.
fn turn_options_json(s: &State) -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    if let Some(m) = &s.draft_model {
        obj.insert("models".to_string(), serde_json::json!([m]));
    }
    if let Some(w) = &s.draft_effort {
        if w != "auto" {
            obj.insert("effort".to_string(), serde_json::json!(w));
        }
    }
    serde_json::Value::Object(obj)
}

/// The `back`-th most recent user message text (0 = last), for
/// `/undo` recall. Relay items are user-role deliveries, not the
/// user's own sends, so they are not recallable.
fn recall_target(items: &[Item], back: usize) -> Option<String> {
    items
        .iter()
        .rev()
        .filter_map(|it| match it {
            Item::User { text, .. } => Some(text.clone()),
            _ => None,
        })
        .nth(back)
}

/// Recalled text into the composer: empty draft fills exactly,
/// otherwise appends as a new paragraph preserving the draft.
fn recall_merge(draft: &str, recalled: &str) -> String {
    if draft.trim().is_empty() {
        recalled.to_string()
    } else {
        format!("{draft}\n{recalled}")
    }
}

/// `/undo` semantics: LOCAL recall into the composer only — the
/// sent message stays in the transcript and on the daemon (the
/// event log is append-only; no fake unsend, `EditMessage` op is
/// deliberately not wired here). With `strip_trigger` the trailing
/// `/undo…` token is removed first and the recalled text appends;
/// without it (exact `/undo` send intercept) the draft becomes the
/// recalled text. No user message yet: honest status, draft kept.
fn recall_last_user(s: &mut State, strip_trigger: bool) {
    let Some(text) = s.cur().and_then(|x| recall_target(&x.items, 0)) else {
        set_error_note(s, "No message to recall yet");
        return;
    };
    let merged = if strip_trigger {
        let base = match composer_trigger(&s.draft.text) {
            Some((at, _, _)) => apply_trigger_insert(&s.draft.text, at, ""),
            None => s.draft.text.clone(),
        };
        recall_merge(&base, &text)
    } else {
        text.clone()
    };
    s.draft.replace_text(merged);
    let len = s.draft.text.len();
    s.draft.set_caret(len);
    s.draft.focused = true;
    s.recall_back = Some(0);
    s.popup_sel = None;
    s.popup_dismissed = None;
}

/// The daemon/core usage record for a session (protocol
/// `SessionUsage`), folded from snapshot `usage` and kept live by
/// deltas in `apply_delta`.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
struct SessionUsageData {
    context_tokens: Option<u64>,
    window: Option<u64>,
    window_source: Option<String>,
    compaction_threshold: Option<u64>,
    run_tokens: u64,
    guard_cap: Option<u64>,
    tool_calls: u64,
    skill_calls: u64,
    mcp_calls: u64,
    mcp_servers: Vec<String>,
    compaction_saved_total: Option<u64>,
    compaction_last_before: Option<u64>,
    compaction_last_after: Option<u64>,
}

/// One OpenCode Go window as folded from a `go_usage` reply: the
/// reported percent (rounded for display; the bar may still render
/// full for a rate-limited window), provider status, and the reset
/// label precomputed at fold time (`resets in …` / weekday / date).
#[derive(Default, Debug, Clone, PartialEq)]
struct GoWindowData {
    key: String,
    percent: u64,
    status: String,
    reset_text: String,
}

/// Parse a snapshot `usage` object; `None` when absent (older daemon).
fn parse_session_usage(v: &serde_json::Value) -> Option<SessionUsageData> {
    let obj = v.as_object()?;
    let num = |k: &str| obj.get(k).and_then(|x| x.as_u64());
    Some(SessionUsageData {
        context_tokens: num("context_tokens"),
        window: num("window"),
        window_source: obj
            .get("window_source")
            .and_then(|x| x.as_str())
            .map(str::to_string),
        compaction_threshold: num("compaction_threshold"),
        run_tokens: num("run_tokens").unwrap_or(0),
        guard_cap: num("guard_cap"),
        tool_calls: num("tool_calls").unwrap_or(0),
        skill_calls: num("skill_calls").unwrap_or(0),
        mcp_calls: num("mcp_calls").unwrap_or(0),
        mcp_servers: obj
            .get("mcp_servers")
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        compaction_saved_total: num("compaction_saved_total"),
        compaction_last_before: num("compaction_last_before"),
        compaction_last_after: num("compaction_last_after"),
    })
}

/// Usage figures for the panel: item-derived counts (tool calls by
/// first label token, message counts) as the base — replaced by the
/// daemon/core record's counters when one exists — plus session
/// spend and the record's context/compaction fields. Anything
/// unreported stays `None` and renders `—`, never an estimate.
#[derive(Default, Debug, PartialEq, Eq)]
struct UsageStats {
    tool_calls: usize,
    skill_calls: usize,
    mcp_calls: usize,
    mcp_servers: Vec<String>,
    user_msgs: usize,
    assistant_msgs: usize,
    context_tokens: Option<u64>,
    context_window: Option<u64>,
    context_threshold: Option<u64>,
    next_compaction: Option<u64>,
    session_in: Option<u64>,
    session_out: Option<u64>,
    /// Cached tokens: a subset of `session_in`, never added to it.
    session_cached: Option<u64>,
    compaction_last_before: Option<u64>,
    compaction_last_after: Option<u64>,
    compaction_total_saved: Option<u64>,
    guard_run: Option<u64>,
    guard_cap: Option<u64>,
}

fn mcp_server_of(tool: &str) -> Option<&str> {
    let srv = tool.strip_prefix("mcp__")?.split("__").next()?;
    if srv.is_empty() { None } else { Some(srv) }
}

fn usage_stats(items: &[Item]) -> UsageStats {
    let mut st = UsageStats::default();
    for it in items {
        match it {
            Item::User { .. } | Item::Relay { .. } => st.user_msgs += 1,
            Item::Assistant { .. } => st.assistant_msgs += 1,
            Item::Tool { label, .. } => {
                st.tool_calls += 1;
                let tool = label.split_whitespace().next().unwrap_or("");
                if tool == "skill" {
                    st.skill_calls += 1;
                }
                if let Some(srv) = mcp_server_of(tool) {
                    st.mcp_calls += 1;
                    if !st.mcp_servers.iter().any(|x| x == srv) {
                        st.mcp_servers.push(srv.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    st
}

/// Panel stats for one session: item-derived counts overlaid with
/// the reported spend and the daemon/core usage record when present
/// (its counters are authoritative over the item-derived ones —
/// they count the active log post-rewind, like the fold).
fn usage_stats_for(ses: &Session) -> UsageStats {
    let mut st = usage_stats(&ses.items);
    if ses.spend_seen {
        st.session_in = Some(ses.spend_in);
        st.session_out = Some(ses.spend_out);
        st.session_cached = Some(ses.spend_cached);
    }
    if let Some(u) = &ses.usage {
        st.tool_calls = u.tool_calls as usize;
        st.skill_calls = u.skill_calls as usize;
        st.mcp_calls = u.mcp_calls as usize;
        st.mcp_servers = u.mcp_servers.clone();
        st.context_tokens = u.context_tokens;
        st.context_window = u.window;
        st.context_threshold = u.compaction_threshold;
        st.guard_run = Some(u.run_tokens);
        st.guard_cap = u.guard_cap;
        st.compaction_last_before = u.compaction_last_before;
        st.compaction_last_after = u.compaction_last_after;
        st.compaction_total_saved = u.compaction_saved_total;
    }
    st
}

/// Comma-grouped token/count display (`184203` -> `184,203`).
fn usage_num(n: u64) -> String {
    settings_page::format_tokens(n)
}

fn usage_num_opt(n: Option<u64>) -> String {
    match n {
        Some(n) => usage_num(n),
        None => "\u{2014}".to_string(),
    }
}

/// Compaction threshold for a window: window − reserve, the daemon's
/// trigger (`CompactionConfig::threshold`); used only when the daemon
/// record carries no threshold.
fn compaction_threshold(window: u64) -> Option<u64> {
    if window == 0 {
        return None;
    }
    let reserve = (window * 15 / 100).max(16_384.min(window / 4));
    Some(window.saturating_sub(reserve))
}

/// Days from civil date (Howard Hinnant's algorithm); `m` is 1..12.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * i64::from(mp) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date from days since the epoch (inverse of `days_from_civil`).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Parse an RFC 3339 timestamp (`2026-12-09T10:00:00Z`, offsets and
/// fractional seconds tolerated) to epoch milliseconds (UTC).
fn parse_rfc3339_ms(s: &str) -> Option<i64> {
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let y: i64 = d.next()?.parse().ok()?;
    let mo: u32 = d.next()?.parse().ok()?;
    let day: u32 = d.next()?.parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&day) {
        return None;
    }
    // Time part: HH:MM[:SS[.frac]] followed by `Z` or an offset.
    let t = time.trim_end_matches('Z');
    let (hms, offset_ms) = if let Some(pos) = t.rfind(['+', '-']) {
        let (hms, off) = t.split_at(pos);
        let sign: i64 = if off.starts_with('-') { -1 } else { 1 };
        let mut o = off[1..].split(':');
        let oh: i64 = o.next()?.parse().ok()?;
        let om: i64 = o.next().unwrap_or("0").parse().ok()?;
        (hms, sign * (oh * 3_600_000 + om * 60_000))
    } else {
        (t, 0)
    };
    let mut hms = hms.split(':');
    let hh: i64 = hms.next()?.parse().ok()?;
    let mm: i64 = hms.next().unwrap_or("0").parse().ok()?;
    let ss: f64 = hms.next().unwrap_or("0").parse().ok()?;
    let secs = hh * 3_600 + mm * 60 + ss.floor() as i64;
    Some(days_from_civil(y, mo, day) * 86_400_000 + secs * 1_000 - offset_ms)
}

/// `HH:MM` (UTC) for an epoch-ms stamp — the Go panel's
/// `updated HH:MM` line.
fn hhmm_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1_000);
    let tod = secs.rem_euclid(86_400);
    format!("{:02}:{:02}", tod / 3_600, (tod % 3_600) / 60)
}

const WEEKDAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Human reset label for a Go window: relative `resets in …` inside
/// 48h, then `{Weekday} {HH:MM} UTC` inside a week, then `{Mon} {D}`.
/// Empty when the provider instant cannot be parsed (no fake text).
fn go_reset_text(resets_at: &str, now_ms: i64) -> String {
    let Some(at) = parse_rfc3339_ms(resets_at) else {
        return String::new();
    };
    let diff = at - now_ms;
    if diff <= 0 {
        return "resets now".to_string();
    }
    let mins = diff / 60_000;
    if mins < 1 {
        return "resets in <1m".to_string();
    }
    if mins < 60 {
        return format!("resets in {mins}m");
    }
    if mins < 48 * 60 {
        let (h, m) = (mins / 60, mins % 60);
        return if m == 0 {
            format!("resets in {h}h")
        } else {
            format!("resets in {h}h {m}m")
        };
    }
    let days = at.div_euclid(86_400_000);
    if diff < 7 * 86_400_000 {
        // 1970-01-01 was a Thursday.
        let weekday = WEEKDAY_NAMES[(days + 4).rem_euclid(7) as usize];
        return format!("{weekday} {} UTC", hhmm_utc(at));
    }
    let (_, month, day) = civil_from_days(days);
    format!("{} {day}", MONTH_NAMES[(month.clamp(1, 12) - 1) as usize])
}

fn usage_progress(used: u64, window: u64) -> Option<f32> {
    if window == 0 {
        None
    } else {
        Some((used as f32 / window as f32).clamp(0.0, 1.0))
    }
}

/// Parse a settings token-count text field (comma-grouped ok).
fn settings_token_value(text: &str) -> Option<u64> {
    let t: String = text.chars().filter(|c| *c != ',').collect();
    t.trim().parse::<u64>().ok().filter(|n| *n > 0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PopupItem {
    Bot(usize),
    Command(usize),
    Skill(usize),
}

#[derive(Clone)]
struct PopupOpen {
    query: String,
    kind: TriggerKind,
    items: Vec<PopupItem>,
    /// Slash-mode skills section results, computed with the popup model
    /// (once per poll) so the card never recomputes the section per view.
    skill_note: Option<String>,
    skill_matched: usize,
}

struct SkillSection {
    matched: Vec<usize>,
    note: Option<String>,
}

/// Slash-mode skills section for the display bot: filtered skill
/// indices (only once loaded for this bot) plus an honest note row
/// when nothing is loaded yet.
fn slash_skill_section(s: &State, query: &str) -> SkillSection {
    let skills = &s.library.skills.skills;
    let loaded = s.library.skills.loaded_bot == s.display_bot();
    let matched = if loaded {
        let forms: Vec<Vec<String>> = skills.iter().map(|k| vec![k.name.clone()]).collect();
        filter_by_query(&forms, query)
    } else {
        Vec::new()
    };
    let note = if matched.is_empty() && skills.is_empty() {
        if s.demo {
            Some("Skills appear after opening Skills".to_string())
        } else if !s.connected {
            Some("Skills unavailable offline".to_string())
        } else {
            Some("Loading skills\u{2026}".to_string())
        }
    } else {
        None
    };
    SkillSection { matched, note }
}

/// Fingerprint of everything the popup model reads: draft text,
/// Esc-dismissal, panel state, display bot, demo/connected (the slash
/// note), bot ids (mention forms) and loaded skill names. Cheap hash —
/// no form clones, no prettify — so checking the cache is far cheaper
/// than computing the model.
fn popup_cache_fingerprint(s: &State) -> u64 {
    let mut h: u64 = 0x8422_2325_cbf2_9ce4;
    h = fnv_str(h, &s.draft.text);
    match &s.popup_dismissed {
        Some(d) => h = fnv_str(h, d),
        None => h = fnv_mix(h, 0),
    }
    h = fnv_mix(h, panel_is_open(s) as u64);
    h = fnv_str(h, &s.display_bot());
    h = fnv_mix(h, s.demo as u64);
    h = fnv_mix(h, s.connected as u64);
    h = fnv_mix(h, s.bots.len() as u64);
    for b in &s.bots {
        h = fnv_str(h, &b.id);
    }
    h = fnv_str(h, &s.library.skills.loaded_bot);
    h = fnv_mix(h, s.library.skills.skills.len() as u64);
    for sk in &s.library.skills.skills {
        h = fnv_str(h, &sk.name);
        h = fnv_str(h, &sk.description);
    }
    h
}

/// Compute the popup model once per poll (called from
/// `ensure_popup_cache`); `popup_open` serves the cached clone.
fn ensure_popup_cache(s: &mut State) {
    let fp = popup_cache_fingerprint(s);
    if fp == s.popup_cache_key && s.popup_cache_key != 0 {
        return;
    }
    s.popup_cache = compute_popup_open(s);
    s.popup_cache_key = fp;
}

/// The composer popup currently derivable from `s.draft` (mode from
/// the trailing trigger token; Esc-dismissed query/dt stays closed).
/// Serves the poll-computed cache when its key still matches; computes
/// fresh (uncached) otherwise, e.g. direct calls in tests.
fn popup_open(s: &State) -> Option<PopupOpen> {
    if s.popup_cache_key != 0 && popup_cache_fingerprint(s) == s.popup_cache_key {
        return s.popup_cache.clone();
    }
    compute_popup_open(s)
}

fn compute_popup_open(s: &State) -> Option<PopupOpen> {
    if panel_is_open(s) {
        return None;
    }
    let (_at, query, kind) = composer_trigger(&s.draft.text)?;
    if s.popup_dismissed.as_deref() == Some(trigger_key(&query, kind).as_str()) {
        return None;
    }
    let mut skill_note: Option<String> = None;
    let mut skill_matched: usize = 0;
    let items = match kind {
        TriggerKind::Mention => {
            let forms: Vec<Vec<String>> = s
                .bots
                .iter()
                .map(|b| vec![b.id.clone(), prettify(&b.id)])
                .collect();
            filter_by_query(&forms, &query)
                .into_iter()
                .map(PopupItem::Bot)
                .collect()
        }
        TriggerKind::Command => {
            let forms: Vec<Vec<String>> = SLASH_COMMANDS
                .iter()
                .map(|c| vec![c.name.to_string()])
                .collect();
            let mut v: Vec<PopupItem> = filter_by_query(&forms, &query)
                .into_iter()
                .map(PopupItem::Command)
                .collect();
            let section = slash_skill_section(s, &query);
            skill_matched = section.matched.len();
            skill_note = section.note;
            v.extend(section.matched.iter().take(8).map(|&i| PopupItem::Skill(i)));
            v
        }
    };
    if items.is_empty() {
        // Slash mode still shows its loading note with no rows yet.
        let show_note = kind == TriggerKind::Command && skill_note.is_some();
        if !show_note {
            return None;
        }
    }
    Some(PopupOpen {
        query,
        kind,
        items,
        skill_note,
        skill_matched,
    })
}

/// Remove the trailing trigger token (`/mo`, `@ja`) from the draft,
/// caret to the new end; popup state reset.
fn clear_trigger_text(s: &mut State) {
    if let Some((at, _, _)) = composer_trigger(&s.draft.text) {
        let keep = draft_pills_before(&s.draft, at);
        let new = apply_trigger_insert(&s.draft.text, at, "");
        replace_draft_text_keep_pills(s, new, keep);
        let len = s.draft.text.len();
        s.draft.set_caret(len);
    }
    s.popup_sel = None;
    s.popup_dismissed = None;
}

/// Activate a slash command row by its real action: `/compact`
/// inserts text for the send-path parse; `/models`/`/usage` open
/// their panels (trigger token cleared); `/undo` recalls locally.
fn activate_slash_command(s: &mut State, ci: usize) {
    match SLASH_COMMANDS[ci].action {
        SlashAction::Insert => {
            let Some((at, _, _)) = composer_trigger(&s.draft.text) else {
                return;
            };
            let keep = draft_pills_before(&s.draft, at);
            let new =
                apply_trigger_insert(&s.draft.text, at, &format!("/{} ", SLASH_COMMANDS[ci].name));
            replace_draft_text_keep_pills(s, new, keep);
            let len = s.draft.text.len();
            s.draft.set_caret(len);
            s.popup_sel = None;
            s.popup_dismissed = None;
        }
        SlashAction::OpenModels => {
            clear_trigger_text(s);
            open_panel(s, MODELS_PANEL_KEY);
        }
        SlashAction::OpenUsage => {
            clear_trigger_text(s);
            open_panel(s, USAGE_PANEL_KEY);
        }
        SlashAction::Recall => recall_last_user(s, true),
    }
}

/// Insert a popup row's completion at the trigger span, caret to the
/// new end (same `TextEdit`, so composer focus survives), popup reset.
fn accept_popup_item(s: &mut State, item: PopupItem) {
    if let PopupItem::Command(ci) = item {
        activate_slash_command(s, ci);
        return;
    }
    let Some((at, _, _)) = composer_trigger(&s.draft.text) else {
        return;
    };
    if let PopupItem::Bot(bi) = item {
        // A mention becomes an atomic pill chip (avatar + bold
        // prettified name, no `@` — like chat `mention_chip`) plus a
        // plain trailing space, one undo step. The `@<id>` wire form
        // is restored at send by `serialize_draft_pills`.
        let id = s.bots[bi].id.clone();
        let label = prettify(&id);
        let range = at..s.draft.text.len();
        let focused = s.draft.focused;
        s.draft.undo_group(|e| {
            e.replace_with_pill(range, id.clone(), &label);
            e.insert(" ");
        });
        s.draft.focused = focused;
        s.popup_sel = None;
        s.popup_dismissed = None;
        return;
    }
    // No pre-existing in-chat skill syntax in desktop/web/AGENTS —
    // slash-command convention (`/name `) is the new lock (design §3).
    let PopupItem::Skill(si) = item else {
        unreachable!("command handled above, bot handled above")
    };
    let keep = draft_pills_before(&s.draft, at);
    let replacement = format!("/{} ", s.library.skills.skills[si].name);
    let new = apply_trigger_insert(&s.draft.text, at, &replacement);
    replace_draft_text_keep_pills(s, new, keep);
    let len = s.draft.text.len();
    s.draft.set_caret(len);
    s.popup_sel = None;
    s.popup_dismissed = None;
}

/// Tiny drawn undo arrow (shaft + head bars) for the `/undo` row.
fn undo_icon(key: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .child(ni_bar(
            &format!("{key}-shaft"),
            4.0,
            7.0,
            9.0,
            2.0,
            1.0,
            0.0,
            TEXT3,
        ))
        .child(ni_bar(
            &format!("{key}-head-a"),
            0.0,
            4.0,
            7.0,
            2.0,
            1.0,
            -0.785,
            TEXT3,
        ))
        .child(ni_bar(
            &format!("{key}-head-b"),
            0.0,
            9.0,
            7.0,
            2.0,
            1.0,
            0.785,
            TEXT3,
        ))
}

/// Slash mode needs this bot's skills: once per bot switch, point the
/// library cache at the display bot and fetch `list_skills` (the same
/// request `skills_on_open` makes; replies fold via `handle_skills`).
fn ensure_composer_skills(s: &mut State) {
    let Some((_, _, TriggerKind::Command)) = composer_trigger(&s.draft.text) else {
        return;
    };
    let bot = s.display_bot();
    if s.library.skills.loaded_bot != bot {
        s.library.skills.loaded_bot = bot;
        library::refresh_skills(s);
    }
}

/// Earliest element hook for composer-popup navigation: kit runs
/// `on_key_preview` on the focused element and its ancestors before
/// the keymap, `on_key`, the default button and `on_input_key`
/// (`runtime/input/keys.rs` `element_key_preview`), so an arrow-made
/// popup selection cannot be pre-empted by any of those layers in
/// the live window. Acts only while the popup is open: Down/Up move
/// the selection, Enter accepts ONLY an existing selection (plain
/// Enter with no selection falls through and still sends). Returning
/// false leaves typing, caret movement, Tab/Esc and the panel and
/// history handling in `composer_on_key` untouched.
fn composer_preview_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if panel_is_open(s) {
        return false;
    }
    let Some(open) = popup_open(s) else {
        return false;
    };
    let n = open.items.len();
    match &ev.key {
        Key::Down if n > 0 => {
            let next = match s.popup_sel.filter(|i| *i < n) {
                None => 0,
                Some(i) => (i + 1) % n,
            };
            s.popup_sel = Some(next);
            true
        }
        Key::Up if n > 0 => {
            let next = match s.popup_sel.filter(|i| *i < n) {
                None => n - 1,
                Some(i) => (i + n - 1) % n,
            };
            s.popup_sel = Some(next);
            true
        }
        Key::Enter => match s.popup_sel.filter(|i| *i < n) {
            Some(i) => {
                accept_popup_item(s, open.items[i]);
                true
            }
            None => false,
        },
        _ => false,
    }
}

/// App-root Esc fallback (kit `on_key_preview` on the root ancestor;
/// previews run outermost-first, so this handler sees Esc before the
/// innermost ones and must defer to them): while a more specific
/// popup is open on the Chat page (models/usage panel, centre-bot
/// menu, composer popup) it returns false and the innermost handler
/// keeps its scoped meaning (models step-2 Esc=Back, centre search
/// Esc closes, popup Esc dismisses). Otherwise it closes the topmost
/// open header-menu / settings dropdown — page-aware priority: the
/// visible page's popup first (settings dropdowns on Settings, the
/// header menu elsewhere). Returns true = consumed.
fn root_preview_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if !matches!(ev.key, Key::Escape) {
        return false;
    }
    if s.page == Page::Chat
        && (panel_is_open(s) || s.expanded.contains(CENTRE_BOT_MENU_KEY) || popup_open(s).is_some())
    {
        return false;
    }
    let settings_keys = [
        settings_page::MODEL_MENU_OPEN,
        settings_page::WOT_MENU_OPEN,
        settings_page::EFFORT_MENU_OPEN,
    ];
    if s.page == Page::Settings {
        if settings_keys.iter().any(|k| s.expanded.remove(*k)) {
            return true;
        }
        return s.expanded.remove(HEADER_MENU_KEY) || s.expanded.remove(PROFILE_MENU_KEY);
    }
    if s.expanded.remove(PROFILE_MENU_KEY) {
        return true;
    }
    if s.expanded.remove(HEADER_MENU_KEY) {
        return true;
    }
    settings_keys.iter().any(|k| s.expanded.remove(*k))
}

/// Composer key interceptor (kit `text_input.on_key`): with the popup
/// open, Up/Down move the selection, Enter accepts ONLY an
/// arrow-made selection (plain Enter still sends via `on_submit`),
/// Tab accepts selection-or-first, Esc dismisses for this query.
/// Everything else passes through untouched. Returns true = consumed.
fn composer_on_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    ensure_composer_skills(s);
    // Panels own Esc while open; other keys type through normally.
    if panel_is_open(s) {
        if matches!(ev.key, Key::Escape) {
            close_panels(s);
            return true;
        }
        return false;
    }
    // Shell history: Up on an empty composer (or mid-recall) walks
    // older user messages; Down is left to the caret. Typing resets.
    if matches!(ev.key, Key::Text(_)) {
        s.recall_back = None;
    }
    if matches!(ev.key, Key::Up)
        && (s.recall_back.is_some() || s.draft.text.is_empty() || s.draft.focus == 0)
    {
        if let Some(ses) = s.cur() {
            let back = s.recall_back.map(|b| b + 1).unwrap_or(0);
            if let Some(text) = recall_target(&ses.items, back) {
                s.recall_back = Some(back);
                s.draft.replace_text(text);
                let len = s.draft.text.len();
                s.draft.set_caret(len);
                return true;
            }
        }
    }
    // A space completing a typed `@known-bot` token pill-ifies it in
    // place (atomic chip, caret preserved after the space) instead of
    // leaving plain text. Partial/unknown/punctuated tokens type
    // through untouched; the space is consumed into the same undo
    // step as the pill (kit `replace_with_pill` + `insert`).
    if let Key::Text(t) = &ev.key {
        if t == " " && s.draft.anchor == s.draft.focus {
            let caret = s.draft.focus;
            let ranges: Vec<std::ops::Range<usize>> = s.draft.pills().map(|(r, _)| r).collect();
            if let Some((range, bi)) =
                typed_mention_at_caret(&s.bots, &s.draft.text, caret, &ranges)
            {
                let id = s.bots[bi].id.clone();
                let label = prettify(&id);
                let focused = s.draft.focused;
                s.draft.undo_group(|e| {
                    e.replace_with_pill(range, id.clone(), &label);
                    e.insert(" ");
                });
                s.draft.focused = focused;
                s.popup_sel = None;
                return true;
            }
        }
    }
    let Some(open) = popup_open(s) else {
        // Just-sent Escape: no panel (handled above) and no popup, an
        // empty draft, a running turn (the Stop-slot predicate,
        // `status == "running"`), and a last user message to recall.
        // Stop first so the cancel goes out before the recalled text
        // can be re-sent; recall is the local `/undo` semantics, so
        // any partial output already streamed stays in the transcript.
        if matches!(ev.key, Key::Escape) && s.draft.text.is_empty() {
            let sid = s.cur().and_then(|ses| {
                (ses.status == "running" && recall_target(&ses.items, 0).is_some())
                    .then(|| ses.id.clone())
            });
            if let Some(sid) = sid {
                stop_turn(s, &sid);
                recall_last_user(s, false);
                return true;
            }
        }
        return false;
    };
    let n = open.items.len();
    match &ev.key {
        Key::Down if n > 0 => {
            let next = match s.popup_sel.filter(|i| *i < n) {
                None => 0,
                Some(i) => (i + 1) % n,
            };
            s.popup_sel = Some(next);
            true
        }
        Key::Up if n > 0 => {
            let next = match s.popup_sel.filter(|i| *i < n) {
                None => n - 1,
                Some(i) => (i + n - 1) % n,
            };
            s.popup_sel = Some(next);
            true
        }
        Key::Enter => match s.popup_sel.filter(|i| *i < n) {
            Some(i) => {
                accept_popup_item(s, open.items[i]);
                true
            }
            None => false,
        },
        Key::Tab if n > 0 => {
            let i = s.popup_sel.filter(|i| *i < n).unwrap_or(0);
            accept_popup_item(s, open.items[i]);
            true
        }
        Key::Escape => {
            s.popup_dismissed = Some(trigger_key(&open.query, open.kind));
            s.popup_sel = None;
            true
        }
        Key::Text(_) => {
            s.popup_sel = None;
            false
        }
        _ => false,
    }
}

/// One @mention popup row: 20px own-accent face, semibold name,
/// muted status word right; arrow-selected row raised SURFACE2.
fn mention_popup_row(s: &State, bi: usize, selected: bool) -> El {
    let b = &s.bots[bi];
    let mut r = el()
        .key(format!("mention-item/{}", b.id))
        .role("button")
        .label(prettify(&b.id))
        .w_full()
        .h(36.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .preserve_focus_on_press(true)
        .on_press(move |st: &mut State| accept_popup_item(st, PopupItem::Bot(bi)))
        .child(avatar(b, 20.0, bi, b.status == "running"))
        .child(
            text(prettify(&b.id))
                .font(body(13.0, 600.0))
                .color(c(TEXT))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if !b.status.is_empty() {
        r = r.child(
            text(b.status.clone())
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
        );
    }
    if selected {
        r = r.fill(c(SURFACE2));
    }
    r
}

/// The composer popup card (max-w 320, POP/`enter_snap`), centred
/// over the composer bar. `@` mode lists matching bots; `/` mode
/// lists Commands then Skills sections with the same row anatomy.
fn composer_popup(s: &State) -> Option<El> {
    let open = popup_open(s)?;
    let sel = s.popup_sel.filter(|i| *i < open.items.len());
    let mut card = col()
        .key(if open.kind == TriggerKind::Mention {
            "mention-popup"
        } else {
            "slash-popup"
        })
        .w(320.0)
        .px(6.0)
        .py(6.0)
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .motion(motion::POP)
        .enter_in_instant();
    let mut flat = 0usize;
    match open.kind {
        TriggerKind::Mention => {
            for item in &open.items {
                let PopupItem::Bot(bi) = *item else { continue };
                card = card.child(mention_popup_row(s, bi, sel == Some(flat)));
                flat += 1;
            }
        }
        TriggerKind::Command => {
            let has_cmd = open
                .items
                .iter()
                .any(|i| matches!(i, PopupItem::Command(_)));
            if has_cmd {
                card = card.child(
                    text("Commands".to_string())
                        .ml(8.0)
                        .mt(2.0)
                        .mb(2.0)
                        .font(body(13.0, 600.0))
                        .color(c(TEXT3)),
                );
            }
            for item in &open.items {
                let PopupItem::Command(ci) = *item else {
                    continue;
                };
                let cmd = &SLASH_COMMANDS[ci];
                let mut r = el()
                    .key(format!("slash-cmd/{}", cmd.name))
                    .role("button")
                    .label(format!("/{}", cmd.name))
                    .w_full()
                    .h(36.0)
                    .px(8.0)
                    .center_y()
                    .radius(8.0)
                    .hover_fill(c(BUBBLE_BOT))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .preserve_focus_on_press(true)
                    .on_press(move |st: &mut State| accept_popup_item(st, PopupItem::Command(ci)));
                if cmd.action == SlashAction::Recall {
                    r = r.child(undo_icon(&format!("slash-undo-icon/{}", cmd.name)));
                }
                r = r
                    .child(
                        text(format!("/{}", cmd.name))
                            .font(body(13.0, 600.0))
                            .color(c(TEXT))
                            .shrink(),
                    )
                    .child(
                        text(cmd.desc.to_string())
                            .ml(8.0)
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    );
                if !cmd.args.is_empty() {
                    r = r.child(
                        text(cmd.args.to_string())
                            .ml(8.0)
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .shrink(),
                    );
                }
                if sel == Some(flat) {
                    r = r.fill(c(SURFACE2));
                }
                card = card.child(r);
                flat += 1;
            }
            let has_skill_rows = open.items.iter().any(|i| matches!(i, PopupItem::Skill(_)));
            if has_skill_rows || open.skill_note.is_some() {
                card = card.child(
                    text("Skills".to_string())
                        .ml(8.0)
                        .mt(6.0)
                        .mb(2.0)
                        .font(body(13.0, 600.0))
                        .color(c(TEXT3)),
                );
            }
            for item in &open.items {
                let PopupItem::Skill(si) = *item else {
                    continue;
                };
                let sk = &s.library.skills.skills[si];
                let mut r = el()
                    .key(format!("slash-skill/{}", sk.name))
                    .role("button")
                    .label(sk.name.clone())
                    .w_full()
                    .h(44.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(8.0)
                    .hover_fill(c(BUBBLE_BOT))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .preserve_focus_on_press(true)
                    .on_press(move |st: &mut State| accept_popup_item(st, PopupItem::Skill(si)))
                    .child(nav_icon(
                        NavIcon::Skills,
                        &format!("slash-skill-icon/{}", sk.name),
                        TEXT3,
                    ))
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .child(
                                text(sk.name.clone())
                                    .font(body(13.0, 600.0))
                                    .color(c(TEXT))
                                    .truncate(),
                            )
                            .child(
                                text(sk.description.clone())
                                    .font(body(13.0, 400.0))
                                    .color(c(TEXT3))
                                    .truncate(),
                            ),
                    )
                    .child(
                        text(sk.scope.clone())
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .shrink(),
                    );
                if sel == Some(flat) {
                    r = r.fill(c(SURFACE2));
                }
                card = card.child(r);
                flat += 1;
            }
            if open.skill_matched > 8 {
                card = card.child(
                    text(format!("+{} more", open.skill_matched - 8))
                        .key("slash-more")
                        .ml(8.0)
                        .mt(2.0)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3)),
                );
            }
            if let Some(note) = &open.skill_note {
                card = card.child(
                    text(note.clone())
                        .key("slash-skills-note")
                        .ml(8.0)
                        .mt(2.0)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3)),
                );
            }
        }
    }
    // Outside press dismisses for this query (the Esc semantics,
    // `popup_dismissed`), non-blocking. The composer field band below
    // the card (8px gap + bar) is exempt: clicking into the field to
    // place the caret keeps the popup, unlike a transcript press.
    let dismissed = trigger_key(&open.query, open.kind);
    let card = dismiss_outside(
        card,
        |p: PointerEvent| p.y > p.h && p.y <= p.h + 64.0 && p.x >= -200.0 && p.x <= p.w + 200.0,
        move |st: &mut State| {
            st.popup_dismissed = Some(dismissed.clone());
            st.popup_sel = None;
        },
    );
    Some(
        row()
            .key("composer-popup-row")
            .w_full()
            .center()
            .child(card),
    )
}

/// Panel close button (drawn × in a 28px hit slot).
fn panel_close_btn(key: &str, icon_key: &str, panel_key: &'static str) -> El {
    el().key(key.to_string())
        .role("button")
        .label("Close".to_string())
        .size(28.0, 28.0)
        .center()
        .radius(14.0)
        .hover_fill(c(SURFACE2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .preserve_focus_on_press(true)
        .on_press(move |st: &mut State| {
            st.expanded.remove(panel_key);
            reset_model_search(st);
        })
        .shrink()
        .child(delete_icon(icon_key, TEXT3))
}

/// `/models` panel keys, on `on_key_preview` (the earliest kit
/// hook, outermost capture) on the panel card, scoped by step:
/// Down/Up move the highlight among the current step's rows
/// (wrapping). Step 1 (Models): Enter picks the highlighted row
/// (else the first filtered row) and advances to step 2, edit keys
/// reset the highlight and type through to the search field, and
/// Esc first clears the query (and highlight) and stays open, then
/// closes the panel and returns focus to the composer. Step 2
/// (Thinking): Enter picks the highlighted option (else the active
/// one) and closes the panel (`select_draft_effort`), Esc is Back
/// to step 1, and text keys are swallowed (there is no field).
/// Returns true = consumed.
fn models_preview_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.expanded.contains(MODELS_PANEL_KEY) {
        return false;
    }
    let filtered = filtered_model_options(s);
    let chosen = picker_chosen_model(s);
    let thinking = thinking_options_for(s, &chosen);
    let n = match s.model_step {
        ModelPickerStep::Models => filtered.len(),
        ModelPickerStep::Thinking => thinking.len(),
    };
    match &ev.key {
        Key::Down => {
            if n > 0 {
                let next = match s.model_sel.filter(|i| *i < n) {
                    None => 0,
                    Some(i) => (i + 1) % n,
                };
                s.model_sel = Some(next);
            }
            true
        }
        Key::Up => {
            if n > 0 {
                let next = match s.model_sel.filter(|i| *i < n) {
                    None => n - 1,
                    Some(i) => (i + n - 1) % n,
                };
                s.model_sel = Some(next);
            }
            true
        }
        Key::Enter => match s.model_step {
            ModelPickerStep::Models => {
                if n == 0 {
                    return true;
                }
                let i = s.model_sel.filter(|&i| i < n).unwrap_or(0);
                let picked = filtered[i].clone();
                select_draft_model(s, Some(picked));
                // The search field unmounts in step 2; move kit focus
                // to the step container (autofocus alone loses to the
                // composer's focus fallback).
                tx.focus("models-thinking-step", false);
                true
            }
            ModelPickerStep::Thinking => {
                if n == 0 {
                    return true;
                }
                let i = s
                    .model_sel
                    .filter(|&i| i < n)
                    .or_else(|| thinking.iter().position(|o| o.active))
                    .unwrap_or(0);
                let wire = if thinking[i].value == "auto" {
                    None
                } else {
                    Some(thinking[i].value.clone())
                };
                select_draft_effort(s, wire);
                true
            }
        },
        Key::Escape => match s.model_step {
            ModelPickerStep::Thinking => {
                back_to_models(s);
                tx.focus("model-search", false);
                true
            }
            ModelPickerStep::Models => {
                if !s.model_query.text.is_empty() {
                    // Clear query+highlight+step, keep the field focused.
                    s.model_query.clear();
                    s.model_sel = None;
                    s.model_query.focused = true;
                    true
                } else {
                    close_panels(s);
                    s.draft.focused = true;
                    tx.focus("composer", false);
                    true
                }
            }
        },
        Key::Text(_) | Key::Backspace | Key::Delete => match s.model_step {
            ModelPickerStep::Models => {
                s.model_sel = None;
                false
            }
            ModelPickerStep::Thinking => true,
        },
        _ => false,
    }
}

/// `/models` picker panel (w360 above the composer), two steps:
/// step 1 (Models) is a focused search field (live substring filter)
/// plus model rows (selected = raised + check, settings default
/// carries a Default badge, keyboard highlight ringed; optional
/// "Use default" row); picking a model advances to step 2. Step 2
/// (Thinking) replaces the list with the chosen model's thinking
/// options as chips (Auto + ladder, active/keyboard-highlight
/// raised), its header showing the model name and a "← Models"
/// Back affordance. Both steps end with the footer summary of the
/// one-shot selection. Selection applies to the NEXT message only
/// via `TurnOptions` (see `turn_options_json`); picking a model
/// advances to step 2, picking a thinking option closes the panel.
/// Height cap for the composer-anchored panels (`/models`, `/usage`):
/// the window minus the composer zone (~88pt: bar + gaps + padding) and
/// the chat header (~52pt), with slack. At 600pt windows the cap leaves
/// ~436pt and the panel bodies scroll inside it; at 800pt the usage
/// panel fits uncapped-ish and the models list still scrolls.
fn panel_max_h(win_h: f32) -> f32 {
    (win_h - 164.0).max(220.0)
}

fn models_panel(s: &State, win_h: f32) -> Option<El> {
    if !s.expanded.contains(MODELS_PANEL_KEY) {
        return None;
    }
    let eff = effective_default_model(s);
    let chosen = picker_chosen_model(s);
    let mut header = row().key("models-header").w_full().px(8.0).center_y();
    header = match s.model_step {
        ModelPickerStep::Models => header.child(
            text("Model".to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT))
                .grow(1.0),
        ),
        ModelPickerStep::Thinking => header
            .child(
                el().key("model-back")
                    .role("button")
                    .label("Back to models".to_string())
                    .h(28.0)
                    .px(8.0)
                    .center()
                    .radius(8.0)
                    .hover_fill(c(BUBBLE_BOT))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .preserve_focus_on_press(true)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        back_to_models(st);
                        tx.focus("model-search", false);
                    })
                    .shrink()
                    .child(
                        text("\u{2190} Models".to_string())
                            .font(body(13.0, 600.0))
                            .color(c(TEXT)),
                    ),
            )
            .child(
                text(chosen.clone())
                    .key("model-thinking-model")
                    .ml(4.0)
                    .font(body(13.0, 600.0))
                    .color(c(TEXT))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            ),
    };
    header = header.child(panel_close_btn(
        "models-close",
        "models-close-icon",
        MODELS_PANEL_KEY,
    ));
    let mut card = col()
        .key("models-panel")
        .w(360.0)
        .max_h(panel_max_h(win_h))
        .px(6.0)
        .py(6.0)
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .motion(motion::POP)
        .on_key_preview(models_preview_key)
        .child(header);
    // Scrolling list body (step 1 rows / step 2 chips): capped by the
    // card's max height so a long model list scrolls instead of pushing
    // the footer summary below the window at short heights.
    let mut list = col().key("models-list").w_full();
    if s.model_step == ModelPickerStep::Models {
        // Search field at the top of the panel (focused on open, like the
        // centre-bot menu search): typing live-filters the rows below.
        // Its focus ring mirrors that pill: 1.5px brightest while
        // focused, 1px hairline otherwise.
        let (search_bw, search_bc) = if s.model_query.focused {
            (1.5, TEXT)
        } else {
            (1.0, BORDER2)
        };
        card = card.child(
            text_input(&s.model_query, body(13.0, 400.0))
                .key("model-search")
                .label("Search models")
                .placeholder("Search models\u{2026}", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                // Single-line field: a long query scrolls sideways under
                // the caret (Rune `single_line`) instead of wrapping and
                // painting past the panel; the caret stays in view.
                .single_line()
                .reveal_caret_on_focus(true)
                .shrink()
                .min_w(0.0)
                .w_full()
                .h(36.0)
                .px(10.0)
                .mb(6.0)
                .radius(8.0)
                .fill(c(SURFACE2))
                .border(search_bw, c(search_bc))
                .motion(motion::SNAP)
                .autofocus()
                .on_edit(|st: &mut State| &mut st.model_query),
        );
        let filtered = filtered_model_options(s);
        let kb_sel = s.model_sel.filter(|i| *i < filtered.len());
        if s.draft_model.is_some() && chosen != eff {
            list = list.child(
                el().key("model-use-default")
                    .role("button")
                    .label("Use default".to_string())
                    .w_full()
                    .h(36.0)
                    .px(8.0)
                    .center_y()
                    .radius(8.0)
                    .hover_fill(c(BUBBLE_BOT))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .preserve_focus_on_press(true)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        select_draft_model(st, None);
                        tx.focus("models-thinking-step", false);
                    })
                    .child(
                        text("Use default".to_string())
                            .font(body(13.0, 600.0))
                            .color(c(TEXT))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        text(eff.clone())
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .shrink(),
                    ),
            );
        }
        if filtered.is_empty() {
            list = list.child(
                text(format!("No models match \"{}\"", s.model_query.text))
                    .key("model-empty")
                    .h(36.0)
                    .px(8.0)
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3))
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            );
        }
        for (pos, m) in filtered.iter().enumerate() {
            let selected = *m == chosen;
            let kb_highlighted = kb_sel == Some(pos);
            let mc = m.clone();
            let mut r = el()
                .key(format!("model-item/{m}"))
                .role("button")
                .label(m.clone())
                .w_full()
                .h(36.0)
                .px(8.0)
                .center_y()
                .radius(8.0)
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .preserve_focus_on_press(true)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    select_draft_model(st, Some(mc.clone()));
                    tx.focus("models-thinking-step", false);
                })
                .child(
                    text(m.clone())
                        .font(body(13.0, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                );
            if *m == eff {
                r = r.child(
                    el().key(format!("model-default-badge/{m}"))
                        .h(20.0)
                        .px(6.0)
                        .center()
                        .radius(10.0)
                        .fill(c(SURFACE2))
                        .border(1.0, c(BORDER2))
                        .shrink()
                        .child(
                            text("Default".to_string())
                                .font(body(13.0, 400.0))
                                .color(c(TEXT2)),
                        ),
                );
            }
            // The chosen model stays raised SURFACE2 (its check below);
            // the keyboard-highlighted row gets the hover-step fill and a
            // BORDER3 ring, so the two never fight (centre-menu rows).
            if selected {
                r = r.fill(c(SURFACE2));
            } else if kb_highlighted {
                r = r.fill(c(BUBBLE_BOT));
            }
            if kb_highlighted {
                r = r.border(1.0, c(BORDER3));
            }
            if selected {
                r = r.child(
                    text("\u{2713}".to_string())
                        .ml(8.0)
                        .font(body(13.0, 700.0))
                        .color(c(TEXT))
                        .shrink(),
                );
            }
            list = list.child(r);
        }
    } else {
        // Step 2: the chosen model's thinking options replace the
        // model list — Auto plus its ladder from the daemon metadata
        // (settings fallback until it arrives), as neutral chips:
        // active or keyboard-highlighted = raised step, never a wot
        // colour. A stale unsupported stored effort offers no chip
        // (switching models already resets it to Auto). The step
        // container is focusable + autofocused on mount so panel
        // keys keep working after the search field unmounts (the
        // card's preview handler receives them as an ancestor).
        let thinking = thinking_options_for(s, &chosen);
        let kb_sel = s.model_sel.filter(|i| *i < thinking.len());
        let mut step_col = col()
            .key("models-thinking-step")
            .w_full()
            .focusable(true)
            .autofocus()
            .child(
                text("Thinking".to_string())
                    .key("model-effort-title")
                    .ml(8.0)
                    .mt(8.0)
                    .mb(4.0)
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3)),
            );
        let mut effort_row = row()
            .key("model-effort-row")
            .w_full()
            .px(8.0)
            .gap(4.0)
            .flex_wrap();
        for (pos, opt) in thinking.into_iter().enumerate() {
            let wire = if opt.value == "auto" {
                None
            } else {
                Some(opt.value.clone())
            };
            let raised = opt.active || kb_sel == Some(pos);
            effort_row = effort_row.child(
                el().key(format!("model-effort/{}", opt.value))
                    .role("button")
                    .label(opt.label.clone())
                    .h(28.0)
                    .px(10.0)
                    .center()
                    .radius(14.0)
                    .fill(c(if raised { BUBBLE_BOT } else { SURFACE2 }))
                    .border(1.0, c(if raised { BORDER3 } else { BORDER2 }))
                    .hover_fill(c(BUBBLE_BOT))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .preserve_focus_on_press(true)
                    .on_press(move |st: &mut State| select_draft_effort(st, wire.clone()))
                    .shrink()
                    .child(
                        text(opt.label.clone())
                            .font(body(13.0, if raised { 600.0 } else { 400.0 }))
                            .color(c(if raised { TEXT } else { TEXT2 })),
                    ),
            );
        }
        step_col = step_col.child(effort_row);
        list = list.child(step_col);
    }
    // The scroll viewport carries its own max height (the auto_grow
    // pattern): a `.grow()` viewport inside a merely max-capped card
    // collapses to 0pt in Rune. Reserve covers header + search +
    // footer summary + card padding so the whole card stays capped.
    let list_cap = (panel_max_h(win_h)
        - if s.model_step == ModelPickerStep::Models {
            112.0
        } else {
            72.0
        })
    .max(120.0);
    card = card.child(
        col()
            .key("models-list-scroll")
            .w_full()
            .max_h(list_cap)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(list),
    );
    card = card.child(
        text(draft_selection_summary(s))
            .key("models-selection-summary")
            .ml(8.0)
            .mt(8.0)
            .font(body(13.0, 400.0))
            .color(c(TEXT3))
            .shrink()
            .min_w(0.0)
            .truncate(),
    );
    // Outside press closes both panels (non-blocking). The composer
    // model label below the card is the trigger: the card is centred
    // over the 720px composer, and the label's band is the composer's
    // right portion (centre+60..centre+360, 8px gap + bar centre) —
    // exempt so the label's own toggle press closes (see its
    // `on_press`); presses on the field/left of the bar still close.
    let card = dismiss_outside(
        card,
        |p: PointerEvent| {
            p.y > p.h && p.y <= p.h + 56.0 && p.x >= p.w / 2.0 + 60.0 && p.x <= p.w / 2.0 + 360.0
        },
        close_panels,
    );
    Some(row().key("models-panel-row").w_full().center().child(card))
}

/// Fixed-column geometry for the U3 usage table (560px panel,
/// 20px horizontal padding, 520px content: label 168 + gap 16 +
/// bar 128 + gap 16 + value 192; every value's right edge lands
/// at panel x540. The panel is CENTRED over the composer
/// wrapper, like the /models panel — same centre as the composer).
const USAGE_LABEL_W: f32 = 168.0;
const USAGE_BAR_W: f32 = 128.0;
const USAGE_VALUE_W: f32 = 192.0;
const USAGE_COL_GAP: f32 = 16.0;

/// Semantic bar fill by proximity to the limit — designer
/// thresholds 60/85: green below 60%, amber 60–84%, red at/over
/// 85%, so the Context bar turns red exactly at its threshold
/// tick. Colour is never the only signal: the values/captions
/// always carry the numbers.
fn usage_bar_color(frac: f32) -> &'static str {
    if frac >= 0.85 {
        RED
    } else if frac >= 0.60 {
        AMBER
    } else {
        GREEN_OK
    }
}

/// Proportional TABULAR value style (13.5 medium, `tnum`) — sans,
/// never mono.
fn usage_value_font() -> TextStyle {
    body(13.5, 500.0).features("'tnum' 1")
}

/// Label cell (fixed 168): 13.5 medium label + optional 13px
/// muted sublabel underneath.
fn usage_label_cell(key: &str, label: &str, sublabel: Option<&str>) -> El {
    let mut cell = col()
        .key(key.to_string())
        .w(USAGE_LABEL_W)
        .shrink_by(0.0)
        .child(
            text(label.to_string())
                .key(format!("{key}-text"))
                .font(body(13.5, 500.0))
                .color(c(TEXT2))
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if let Some(sub) = sublabel {
        cell = cell.child(
            text(sub.to_string())
                .key(format!("{key}-sublabel"))
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }
    cell
}

/// Value cell (fixed 192, right-aligned at the panel edge):
/// primary lines are 13.5 tabular TEXT, muted lines 13px TEXT3.
fn usage_value_cell(key: &str, lines: &[(String, bool)]) -> El {
    let mut cell = col()
        .key(key.to_string())
        .w(USAGE_VALUE_W)
        .items_end()
        .shrink_by(0.0);
    for (i, (line, muted)) in lines.iter().enumerate() {
        let (font, colour) = if *muted {
            (body(13.0, 400.0), c(TEXT3))
        } else {
            (usage_value_font(), c(TEXT))
        };
        cell = cell.child(
            text(line.clone())
                .key(format!("{key}-line-{i}"))
                .font(font)
                .color(colour)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }
    cell
}

/// Bar cell (fixed 128): neutral dark track with a semantic fill;
/// `None` renders a BLANK cell — no empty track pretending to be
/// 0%. The Context tick is 2×10px brightest, centred at the
/// threshold fraction, extending 3px above/below the 4px track.
fn usage_bar_cell(key: &str, frac: Option<f32>, tick: Option<f32>) -> El {
    let Some(frac) = frac else {
        return el()
            .key(key.to_string())
            .w(USAGE_BAR_W)
            .h(4.0)
            .shrink_by(0.0);
    };
    let frac = frac.clamp(0.0, 1.0);
    let mut bar = el()
        .key(key.to_string())
        .w(USAGE_BAR_W)
        .h(4.0)
        .radius(2.0)
        .fill(c(SURFACE2))
        .shrink_by(0.0)
        .child(
            el().key(format!("{key}-fill"))
                .w(USAGE_BAR_W * frac)
                .h(4.0)
                .radius(2.0)
                .fill(c(usage_bar_color(frac))),
        );
    if let Some(t) = tick {
        bar = bar.child(
            el().key(format!("{key}-tick"))
                .absolute(USAGE_BAR_W * t.clamp(0.0, 1.0) - 1.0, -3.0)
                .w(2.0)
                .h(10.0)
                .fill(c(TEXT)),
        );
    }
    bar
}

/// Fixed-column row shell (label/bar/value, gaps 16, centred).
fn usage_row_shell(key: &str, py: f32) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .gap(USAGE_COL_GAP)
        .py(py)
        .center_y()
}

/// Simple fixed-column row with a blank bar cell (counts, next
/// compaction): no track where no denominator exists.
fn usage_simple_row(key: &str, label: &str, value: String) -> El {
    usage_row_shell(key, 6.0)
        .child(usage_label_cell(&format!("{key}-label"), label, None))
        .child(usage_bar_cell(&format!("{key}-bar"), None, None))
        .child(usage_value_cell(&format!("{key}-value"), &[(value, false)]))
}

/// Fixed-column row with a real bar (Guard).
fn usage_bar_row(key: &str, label: &str, value: String, frac: Option<f32>) -> El {
    usage_row_shell(key, 8.0)
        .child(usage_label_cell(&format!("{key}-label"), label, None))
        .child(usage_bar_cell(&format!("{key}-bar"), frac, None))
        .child(usage_value_cell(&format!("{key}-value"), &[(value, false)]))
}

/// Two-liner fixed-column row (session tokens, compaction saved)
/// with no bar: primary line over a muted 13px line, both
/// right-aligned on the value edge.
fn usage_two_line_row(key: &str, label: &str, line1: String, line2: Option<String>) -> El {
    let mut lines = vec![(line1, false)];
    if let Some(line2) = line2 {
        lines.push((line2, true));
    }
    usage_row_shell(key, 8.0)
        .child(usage_label_cell(&format!("{key}-label"), label, None))
        .child(usage_bar_cell(&format!("{key}-bar"), None, None))
        .child(usage_value_cell(&format!("{key}-value"), &lines))
}

/// One OpenCode Go window row: label, fixed-column bar, and a
/// split value zone — `%` in a fixed 40px right-aligned cell,
/// then the reset text in a fixed 144px muted cell, so resets
/// never move with the fill. A rate-limited window renders a
/// FULL bar (red by the ≥85% rule) with the word `rate-limited`
/// in the reset cell — but the percent shown stays the REPORTED
/// one (97% in the limited frame), never a fake 100%.
fn usage_go_row(
    key: &str,
    label: &str,
    pct: Option<u64>,
    reset: Option<&str>,
    status: Option<&str>,
) -> El {
    let rate_limited = status == Some("rate-limited");
    // The bar is full when rate-limited (the status encodes the
    // limit), but the number stays the reported percent.
    let frac = match (rate_limited, pct) {
        (true, Some(_)) => Some(1.0),
        (_, Some(p)) => Some(p as f32 / 100.0),
        _ => None,
    };
    let pct_text = pct
        .map(|p| format!("{p}%"))
        .unwrap_or_else(|| "\u{2014}".to_string());
    let reset_text = if rate_limited {
        "rate-limited".to_string()
    } else {
        reset.unwrap_or("").to_string()
    };
    usage_row_shell(key, 8.0)
        .child(usage_label_cell(&format!("{key}-label"), label, None))
        .child(usage_bar_cell(&format!("{key}-bar"), frac, None))
        .child(
            row()
                .key(format!("{key}-value"))
                .w(USAGE_VALUE_W)
                .gap(8.0)
                .center_y()
                .shrink_by(0.0)
                .child(
                    row()
                        .key(format!("{key}-pct"))
                        .w(40.0)
                        .justify_end()
                        .shrink_by(0.0)
                        .child(
                            text(pct_text)
                                .key(format!("{key}-pct-text"))
                                .font(usage_value_font())
                                .color(c(TEXT))
                                .shrink(),
                        ),
                )
                .child(
                    text(reset_text)
                        .key(format!("{key}-reset"))
                        .w(144.0)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .shrink_by(0.0)
                        .truncate(),
                ),
        )
}

/// Sentence-case section heading (`Session` / `OpenCode Go`):
/// 13px semibold muted, 8px above its block.
fn usage_section_header(key: &str, label: &str) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .h(20.0)
        .mb(8.0)
        .center_y()
        .child(
            text(label.to_string())
                .key(format!("{key}-label"))
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
}

/// `/usage` panel — U3 refined layout (560px fixed-column dense
/// table, centred over the composer) wired to real sources:
/// item-derived counts + snapshot spend/`usage` record (core fold +
/// daemon enrichment, settings as fallback for window/guard) and
/// the daemon's OpenCode Go windows (`Op::GetGoUsage`, fetched on
/// open via `open_panel`). Unreported fields render honest `—`
/// text with a blank bar column, never a fake 0% track or seeded
/// numbers.
fn usage_panel(s: &State, win_h: f32) -> Option<El> {
    if !s.expanded.contains(USAGE_PANEL_KEY) {
        return None;
    }
    let stats = s.cur().map(usage_stats_for).unwrap_or_default();
    let dash = "\u{2014}";
    let window = stats
        .context_window
        .or_else(|| settings_token_value(&s.settings.compaction_window.text));
    let threshold = stats
        .context_threshold
        .or_else(|| window.and_then(compaction_threshold));
    let guard_cap = stats
        .guard_cap
        .or_else(|| settings_token_value(&s.settings.guard_max_run_tokens.text));

    // Context: used/window, threshold tick on the bar.
    let (context_val, context_frac, context_tick) = match (stats.context_tokens, window) {
        (Some(u), Some(w)) => (
            format!("{} / {}", usage_num(u), usage_num(w)),
            usage_progress(u, w),
            threshold.map(|t| t as f32 / w as f32),
        ),
        (Some(u), None) => (usage_num(u), None, None),
        _ => (format!("{dash} unavailable"), None, None),
    };
    let context_row = usage_row_shell("usage-row-context", 8.0)
        .child(usage_label_cell("usage-row-context-label", "Context", None))
        .child(usage_bar_cell(
            "usage-context-bar",
            context_frac,
            context_tick,
        ))
        .child(usage_value_cell(
            "usage-row-context-value",
            &[(context_val, false)],
        ));

    // Next compaction: distance to the threshold, unit attached.
    let next_val = match (stats.context_tokens, threshold) {
        (Some(u), Some(t)) => format!("{} tokens", usage_num(t.saturating_sub(u))),
        _ => dash.to_string(),
    };

    // Guard: run/cap bar only when a cap is actually set.
    let (guard_val, guard_frac) = match (stats.guard_run, guard_cap) {
        (Some(run), Some(cap)) => (
            format!("{} / {} tokens", usage_num(run), usage_num(cap)),
            usage_progress(run, cap),
        ),
        (None, Some(cap)) => (format!("{dash} / {} tokens", usage_num(cap)), None),
        _ => ("no cap".to_string(), None),
    };

    // Session tokens: two-liner on the value edge. Cached is a
    // subset of in — stated in words, never summed into a total.
    let session_row = if stats.session_in.is_none()
        && stats.session_out.is_none()
        && stats.session_cached.is_none()
    {
        usage_two_line_row(
            "usage-row-session-tokens",
            "Session tokens",
            format!("{dash} not reported"),
            None,
        )
    } else {
        usage_two_line_row(
            "usage-row-session-tokens",
            "Session tokens",
            format!(
                "in {} \u{00b7} out {}",
                usage_num_opt(stats.session_in),
                usage_num_opt(stats.session_out)
            ),
            Some(format!(
                "{} cached \u{00b7} part of in",
                usage_num_opt(stats.session_cached)
            )),
        )
    };

    // Compaction saved: last before → after over the running total.
    let compaction_row = if stats.compaction_last_before.is_none()
        && stats.compaction_last_after.is_none()
        && stats.compaction_total_saved.is_none()
    {
        usage_two_line_row(
            "usage-row-compaction-saved",
            "Compaction saved",
            dash.to_string(),
            None,
        )
    } else {
        let line1 =
            if stats.compaction_last_before.is_some() || stats.compaction_last_after.is_some() {
                Some(format!(
                    "last {} \u{2192} {}",
                    usage_num_opt(stats.compaction_last_before),
                    usage_num_opt(stats.compaction_last_after)
                ))
            } else {
                None
            };
        let line2 = stats
            .compaction_total_saved
            .map(|t| format!("total saved {} tokens", usage_num(t)));
        match (line1, line2) {
            (Some(l1), l2) => {
                usage_two_line_row("usage-row-compaction-saved", "Compaction saved", l1, l2)
            }
            (None, Some(l2)) => {
                usage_two_line_row("usage-row-compaction-saved", "Compaction saved", l2, None)
            }
            (None, None) => unreachable!("guarded by the all-None branch above"),
        }
    };

    // Counts: bare counter values (daemon record when present,
    // otherwise the item-derived counts — both real folds).
    let skills_val = format!("{} calls", usage_num(stats.skill_calls as u64));
    let tools_val = usage_num(stats.tool_calls as u64);
    let mcp_val = if stats.mcp_calls == 0 {
        "0".to_string()
    } else if stats.mcp_servers.len() == 1 || stats.mcp_servers.len() == 2 {
        format!(
            "{} calls \u{00b7} {}",
            usage_num(stats.mcp_calls as u64),
            stats.mcp_servers.join(", ")
        )
    } else if stats.mcp_servers.len() > 2 {
        format!(
            "{} calls \u{00b7} {} servers",
            usage_num(stats.mcp_calls as u64),
            stats.mcp_servers.len()
        )
    } else {
        format!("{} calls", usage_num(stats.mcp_calls as u64))
    };

    let mut card = col()
        .key("usage-panel")
        .w(560.0)
        .max_h(panel_max_h(win_h))
        .shrink()
        .px(20.0)
        .py(16.0)
        .radius(16.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .motion(motion::POP)
        .child(
            row()
                .key("usage-header")
                .w_full()
                .mb(4.0)
                .center_y()
                .child(
                    text("Usage".to_string())
                        .key("usage-title")
                        .font(body(14.0, 600.0))
                        .color(c(TEXT))
                        .grow(1.0),
                )
                .child(panel_close_btn(
                    "usage-close",
                    "usage-close-icon",
                    USAGE_PANEL_KEY,
                )),
        );
    // Scrolling body under the pinned header: the card is capped at
    // `panel_max_h`, so at short windows the Weekly/Monthly Go rows stay
    // reachable by scrolling instead of falling below the fold.
    let mut body = col()
        .key("usage-body")
        .w_full()
        .child(usage_section_header("usage-section-session", "Session").mt(12.0))
        .child(context_row)
        .child(usage_simple_row(
            "usage-row-next-compaction",
            "Next compaction",
            next_val,
        ))
        .child(usage_bar_row(
            "usage-row-guard",
            "Guard",
            guard_val,
            guard_frac,
        ))
        .child(session_row)
        .child(compaction_row)
        .child(usage_simple_row(
            "usage-row-skills-used",
            "Skills used",
            skills_val,
        ))
        .child(usage_simple_row("usage-row-mcp-used", "MCP used", mcp_val))
        .child(usage_simple_row(
            "usage-row-tool-calls",
            "Tool calls",
            tools_val,
        ))
        .child(usage_simple_row(
            "usage-row-messages",
            "Messages",
            format!(
                "{} + {}",
                usage_num(stats.user_msgs as u64),
                usage_num(stats.assistant_msgs as u64)
            ),
        ))
        .child(hairline_el("usage-div-go", BORDER).mt(12.0).mb(12.0))
        .child(usage_section_header("usage-section-go", "OpenCode Go"));

    // Go: the daemon's windows in the fixed columns (stale value
    // kept while a refetch fails, with its `updated HH:MM` stamp),
    // the `Checking…` skeleton on the first fetch, or one honest
    // unavailable line — never empty tracks at 0%.
    if !s.go_windows.is_empty() {
        let rank = |key: &str| match key {
            "rolling" => 0,
            "weekly" => 1,
            "monthly" => 2,
            _ => 3,
        };
        let mut windows: Vec<&GoWindowData> = s.go_windows.iter().collect();
        windows.sort_by_key(|w| rank(&w.key));
        for w in windows {
            let label = match w.key.as_str() {
                "rolling" => "5-hour",
                "weekly" => "Weekly",
                "monthly" => "Monthly",
                other => other,
            };
            body = body.child(usage_go_row(
                &format!("usage-row-go-{}", w.key),
                label,
                Some(w.percent),
                Some(w.reset_text.as_str()),
                Some(w.status.as_str()),
            ));
        }
        if s.go_fetched_at_ms > 0 {
            let stamp = if s.go_error.is_some() {
                format!(
                    "updated {} \u{00b7} refresh failed",
                    hhmm_utc(s.go_fetched_at_ms)
                )
            } else {
                format!("updated {}", hhmm_utc(s.go_fetched_at_ms))
            };
            body = body.child(usage_go_unavailable_row(&stamp));
        }
    } else if s.go_loading {
        body = body.child(usage_go_unavailable_row("Checking\u{2026}"));
    } else if let Some(kind) = s.go_error.as_deref() {
        let line = match kind {
            "invalid_key" => {
                "Go usage unavailable \u{00b7} key rejected (run wot login)".to_string()
            }
            "no_subscription" => {
                "Go usage unavailable \u{00b7} no active Go subscription".to_string()
            }
            _ => match s.go_error_message.as_deref() {
                Some(m) if !m.is_empty() => format!("Go usage unavailable \u{00b7} {m}"),
                _ => "Go usage unavailable \u{00b7} could not reach OpenCode Go".to_string(),
            },
        };
        body = body.child(usage_go_unavailable_row(&line));
    } else {
        body = body.child(usage_go_unavailable_row("Go usage unavailable"));
    }
    card = card.child(
        col()
            .key("usage-body-scroll")
            .w_full()
            // Own max height (auto_grow pattern; a `.grow()` viewport
            // inside a merely max-capped card collapses to 0pt).
            // Reserve covers the pinned header + card padding.
            .max_h((panel_max_h(win_h) - 72.0).max(140.0))
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(body),
    );
    // Outside press closes both panels (non-blocking), same exempt
    // composer-model-label band below the card as `/models` (the card
    // is centred over the composer); a label press then opens `/models`
    // via its toggle, which closes this panel in `open_panel`.
    let card = dismiss_outside(
        card,
        |p: PointerEvent| {
            p.y > p.h && p.y <= p.h + 56.0 && p.x >= p.w / 2.0 + 60.0 && p.x <= p.w / 2.0 + 360.0
        },
        close_panels,
    );
    Some(
        row().key("usage-panel-row").w_full().center().child(
            row()
                .key("usage-panel-align")
                .w_full()
                .max_w(720.0)
                .justify_center()
                .child(card),
        ),
    )
}

/// The single muted Go line when no window is resolved (or the
/// `updated HH:MM` stamp under stale windows).
fn usage_go_unavailable_row(line: &str) -> El {
    row()
        .key("usage-row-go-unavailable")
        .w_full()
        .py(8.0)
        .center_y()
        .child(
            text(line.to_string())
                .key("usage-go-unavailable-text")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

/// Floating centre pill (the only bot identity in active chat): the
/// display bot's own 20px face and name 13/600 in a SURFACE2 hairline
/// pill (radius full, px10, subtle shadow). Only a draft is
/// interactive — the bot a new chat starts with can still be picked,
/// so there the pill carries a drawn chevron and a press toggles a
/// 240px menu under it: a focused search field on top (typing filters
/// at once; Enter opens the selection, arrows move it —
/// `centre_menu_on_key`), then the matching bots (24px own-accent
/// face, name, muted status; current row raised SURFACE2,
/// keyboard-selected row ringed), via `select_centre_bot`. In a
/// started session the bot is fixed, so the same pill is static:
/// no chevron, no button role, no press — avatar and name only,
/// whatever the session kind (persistent, chat, sub/job all alike,
/// keyed off `Sel`, not `kind`).
/// Returns None when there are no bots to pick.
fn centre_bot_pill(s: &State) -> Option<El> {
    let cur_id = s.display_bot();
    let (cur_idx, cur) = s
        .bots
        .iter()
        .enumerate()
        .find(|(_, b)| b.id == cur_id)
        .or_else(|| s.bots.iter().enumerate().next())?;
    let interactive = matches!(s.sel, Sel::Draft);
    let open = interactive && s.expanded.contains(CENTRE_BOT_MENU_KEY);
    // F11: prettified once (pill label + name text share it).
    let cur_pretty = prettify(&cur.id);
    let mut pill = el()
        .key("centre-bot-pill")
        .label(cur_pretty.clone())
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(16.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .shadow(2.0, 8.0, c("#00000055"))
        .motion(motion::SNAP)
        .child(avatar(cur, 20.0, cur_idx, cur.status == "running"))
        .child(
            text(cur_pretty)
                .font(body(13.0, 600.0))
                .color(c(TEXT))
                .shrink(),
        );
    if interactive {
        pill = pill
            .role("button")
            .hover_fill(c(BUBBLE_BOT))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .preserve_focus_on_press(true)
            .on_press(move |st: &mut State| toggle_centre_menu(st))
            .child(centre_chevron("centre-bot-chevron", open));
    }
    // The pill hugs its content and the menu card sits under it in-flow.
    let mut wrap = col().key("centre-bot-switcher").center().child(pill);
    if open {
        let filtered = centre_bot_matches(&s.bots, &s.centre_query.text);
        let kb_sel = s.centre_sel.filter(|i| *i < filtered.len());
        // Search field focus ring mirrors the library memory-search
        // pill: 1.5px brightest while focused, 1px hairline otherwise.
        let (search_bw, search_bc) = if s.centre_query.focused {
            (1.5, TEXT)
        } else {
            (1.0, BORDER2)
        };
        let mut menu = col()
            .key("centre-bot-menu")
            .w(240.0)
            .mt(6.0)
            .px(6.0)
            .py(6.0)
            .radius(12.0)
            .fill(c(SURFACE))
            .border(1.0, c(BORDER2))
            .shadow(2.0, 8.0, c("#00000055"))
            .transition(enter_snap())
            .motion(motion::POP)
            .enter_in_instant();
        // Quick search, already focused on open: type a name, Enter
        // jumps straight into that bot's chat. Radius 8 matches rows.
        menu = menu.child(
            text_input(&s.centre_query, body(13.0, 400.0))
                .key("centre-bot-search")
                .label("Search bots")
                .placeholder("Search bots\u{2026}", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(36.0)
                .px(10.0)
                .mb(6.0)
                .radius(8.0)
                .fill(c(SURFACE2))
                .border(search_bw, c(search_bc))
                .motion(motion::SNAP)
                .autofocus()
                .on_edit(|st: &mut State| &mut st.centre_query)
                .on_input_key(centre_menu_on_key),
        );
        if filtered.is_empty() {
            menu = menu.child(
                text(format!("No bots match \"{}\"", s.centre_query.text))
                    .key("centre-bot-empty")
                    .h(40.0)
                    .px(8.0)
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3))
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            );
        }
        for (pos, &idx) in filtered.iter().enumerate() {
            let b = &s.bots[idx];
            let bid = b.id.clone();
            let selected = cur_id == b.id;
            let kb_selected = kb_sel == Some(pos);
            let b_pretty = prettify(&b.id);
            let mut row_el = el()
                .key(format!("centre-bot-item/{}", b.id))
                .role("button")
                .label(b_pretty.clone())
                .w_full()
                .h(40.0)
                .px(8.0)
                .radius(8.0)
                .center_y()
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .preserve_focus_on_press(true)
                .on_press(move |st: &mut State| select_centre_bot(st, &bid))
                .child(avatar(b, 24.0, idx, b.status == "running"))
                .child(
                    text(b_pretty)
                        .ml(8.0)
                        .font(body(13.0, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                );
            if !b.status.is_empty() {
                row_el = row_el.child(
                    text(b.status.clone())
                        .ml(8.0)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .shrink(),
                );
            }
            // Current bot stays raised SURFACE2; the keyboard-selected
            // row gets a BORDER3 ring (and the hover-step fill when it
            // is not also the current bot) so the two never fight.
            if selected {
                row_el = row_el.fill(c(SURFACE2));
            } else if kb_selected {
                row_el = row_el.fill(c(BUBBLE_BOT));
            }
            if kb_selected {
                row_el = row_el.border(1.0, c(BORDER3));
            }
            menu = menu.child(row_el);
        }
        // Outside press closes (non-blocking). The pill trigger sits
        // 6px above the card (32px pill + 6px margin): exempt the
        // y<0 band so the pill's own toggle closes instead of the
        // observer close-then-reopening.
        wrap = wrap.child(dismiss_outside(
            menu,
            |p: PointerEvent| p.y < 0.0 && p.y >= -38.0,
            |st: &mut State| {
                close_centre_menu(st);
                st.draft.focused = true;
            },
        ));
    }
    Some(wrap)
}

fn page_view(s: &State, win_w: f32) -> El {
    match s.page {
        Page::Memory => library::memory_view(s),
        Page::Skills => library::skills_view(s),
        Page::Mcp => mcp_page::view(s),
        Page::Jobs => jobs_page::view(s, win_w),
        Page::Secrets => secrets_page::view(s),
        Page::Settings => settings_page::view(s),
        Page::Chat => el().key("page-chat-empty"),
    }
}

/// One sidebar Chats row, built by the `virtual_rows` list in `view`
/// for index `i` of `State::chat_order` (kept current by
/// `refresh_chat_order` in poll). Handlers key by session id, never
/// by index, so a row kept across a reorder still acts on its own
/// chat. The pending-deferred-delete branch renders the Undo strip
/// in the row's place (same 34pt height).
fn chat_sidebar_row(s: &State, i: usize) -> El {
    let Some(chat_id) = s.chat_order.get(i) else {
        return el().w_full().h(34.0);
    };
    let Some(chat) = s.session(chat_id) else {
        return el().key(format!("chat/{chat_id}")).w_full().h(34.0);
    };
    // Pending deferred delete (SB-C2): the row is hidden and an
    // Undo strip stands in its place until the poll tick flushes
    // the real delete. Undo drops the pending entry locally —
    // no daemon op was sent, so the row simply comes back.
    if s.pending_delete_chats.contains_key(&chat.id) {
        let sid_undo = chat.id.clone();
        return row()
            .key(format!("chat-undo/{}", chat.id))
            .w_full()
            .h(34.0)
            .px(10.0)
            .radius(10.0)
            .center_y()
            .fill(c(SURFACE))
            .transition(enter_snap())
            .motion(motion::SNAP)
            .child(
                text("Chat deleted".to_string())
                    .ml(8.0)
                    .font(body(13.0, 400.0))
                    .color(c(TEXT2))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                el().key(format!("chat-undo-btn/{}", chat.id))
                    .role("button")
                    .label("Undo chat delete".to_string())
                    .h(24.0)
                    .px(10.0)
                    .center()
                    .radius(12.0)
                    .fill(c(SURFACE2))
                    .border(1.0, c(BORDER2))
                    .hover_fill(c(BUBBLE_BOT))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(move |st: &mut State| {
                        undo_chat_delete(st, &sid_undo);
                    })
                    .shrink()
                    .child(
                        text("Undo".to_string())
                            .font(body(13.0, 500.0))
                            .color(c(TEXT)),
                    ),
            );
    }
    let cid = chat.id.clone();
    let title = chat.title.clone().unwrap_or_else(|| "New chat".into());
    let tag = format!("@{}", chat.bot);
    let selected = matches!(&s.sel, Sel::Session(id) if id == &chat.id);
    // Lead with the chat wot's blob face at the 20px sender-cluster
    // size (plain Idle face via `avatar`, roster index for the
    // breathe/blink stagger); with no such wot in the roster, an
    // 8px neutral dot centred in a 20px slot keeps the title x
    // identical across known/unknown rows.
    let leading = match s.bot(&chat.bot) {
        Some(bot) => {
            let roster_idx = s.bot_idx(&bot.id);
            avatar(bot, 20.0, roster_idx, bot.status == "running")
        }
        None => el().size(20.0, 20.0).center().shrink().child(
            el().key("chat-dot")
                .size(8.0, 8.0)
                .radius(4.0)
                .fill(c(BORDER3))
                .shrink(),
        ),
    };
    let mut r = el()
        .key(format!("chat/{}", chat.id))
        .role("button")
        .label(title.clone())
        .w_full()
        .h(34.0)
        .px(10.0)
        .radius(10.0)
        .center_y()
        .hover_fill(c(SURFACE))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .on_press(move |st: &mut State| {
            // Selecting a different chat disarms any delete confirm.
            if st.confirm_delete.as_deref() != Some(cid.as_str()) {
                st.confirm_delete = None;
            }
            st.sel = Sel::Session(cid.clone());
            st.page = Page::Chat;
            st.selected_bot = st.session(&cid).map(|x| x.bot.clone()).unwrap_or_default();
            // Evicted history (MED 8): reopening refetches the
            // full snapshot; badges already kept working.
            refetch_evicted_session(st, &cid);
        });
    // Delete-confirm arm for this row (SB-B2), read before `r`
    // captures anything: the armed slot widens to "Sure?".
    let armed = s.confirm_delete.as_deref() == Some(chat.id.as_str());
    if selected {
        // Delete sits out of flow at the row's right edge; the
        // row's right padding grows to absorb it (28px for the
        // x slot, 60px for the armed "Sure?" pill) so the tag
        // pins before it and the title truncates last.
        r = r.fill(c(SURFACE2)).pr(if armed { 60.0 } else { 28.0 });
    }
    // Inner gap is 8px on selected rows too (SB-B4): the delete
    // slot is absorbed by right padding only, never by the
    // icon-to-label gap.
    let inner_gap = 8.0;
    r = r
        .child(leading)
        .child(
            text(title)
                .ml(inner_gap)
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(if selected { c(TEXT) } else { c(TEXT2) })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(tag)
                .ml(inner_gap)
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
        );
    if selected {
        // Two-step delete (SB-B2), deferred (SB-C2): first press
        // arms this slot ("Sure?" pill, destructive red); only a
        // second press while armed hides the row as a pending
        // delete with Undo — the daemon op waits for the window.
        let sid_del = chat.id.clone();
        let mut del = el()
            .key(format!("chat-del/{}", chat.id))
            .role("button")
            .label(if armed {
                "Delete chat — press again to confirm".to_string()
            } else {
                "Delete chat".to_string()
            })
            .absolute(if armed { 172.0 } else { 204.0 }, 5.0)
            .size(if armed { 56.0 } else { 24.0 }, 24.0)
            .center()
            .radius(12.0)
            .hover_fill(if armed { c(RED) } else { c(BUBBLE_BOT) })
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(move |st: &mut State| press_chat_delete(st, &sid_del))
            .shrink();
        del = if armed {
            del.fill(c(RED)).child(
                text("Sure?".to_string())
                    .font(body(13.0, 600.0))
                    .color(c(APP_BG)),
            )
        } else {
            del.child(delete_icon(&format!("chat-del-icon/{}", chat.id), TEXT3))
        };
        r = r.child(del);
    }
    r
}

fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let (win_w, win_h) = _cx.window_size();
    // F11: lowered query from the poll cache (recomputed only on edit);
    // bot rows iterate the roster directly below — no `Vec<&Bot>`
    // collect per view.
    let q = sidebar_query(s);
    // Sidebar Chats order (search-filtered, most-recently-active first)
    // is `s.chat_order`, refreshed by poll — the virtual rows below index
    // it through `&State`, so the view never sorts or filters here.

    // ---- sidebar: three hard zones (Sidebar winner). Fixed top, the
    // sole scrolling middle (`min_h(0)`, no edge fade — a hard clip on a
    // row boundary), and a pinned footer painted after the scroller with
    // a solid fill so nothing bleeds behind its hairline.
    let mut side = col()
        .key("sidebar")
        .w(260.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .pt(8.0)
        .px(16.0)
        .pb(0.0)
        .gap(0.0);
    // Draggable traffic strip (SB-C1): 32px tall from y=8, empty except
    // for the native macOS traffic lights parked at (18,16) over it, so
    // the sidebar's top-left quadrant drags the window like the header
    // row does. Controls sit below the zone, aligned to the 16px edge.
    side = side.child(el().key("traffic-space").h(32.0).w_full().window_drag());
    // Fixed top: the shell's one `+`, drawn inside the neutral
    // raised-inverse "New chat" pill (TEXT fill, dark label), beside the
    // search circle with its drawn magnifier.
    side = side.child(
        row()
            .key("sidebar-top")
            .w_full()
            .mt(8.0)
            .gap(8.0)
            .center_y()
            .child(
                el().key("new-chat-btn")
                    .role("button")
                    .label("New chat".to_string())
                    .grow(1.0)
                    .h(36.0)
                    .center()
                    .radius(18.0)
                    .fill(c(TEXT))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(|st: &mut State| new_chat(st))
                    .child(nav_icon(NavIcon::Plus, "new-chat-plus", APP_BG))
                    .child(
                        text("New chat".to_string())
                            .ml(8.0)
                            .font(body(13.5, 600.0))
                            .color(c(APP_BG)),
                    ),
            )
            .child(
                el().key("search-btn")
                    .role("button")
                    .label("Search bots and chats".to_string())
                    .size(36.0, 36.0)
                    .center()
                    .radius(18.0)
                    .fill(c(SURFACE2))
                    .border(1.0, c(BORDER2))
                    .hover_fill(c(BUBBLE_BOT))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(|st: &mut State| {
                        st.search_open = !st.search_open;
                        if !st.search_open {
                            st.search.clear();
                        }
                    })
                    .shrink()
                    .child(nav_icon(NavIcon::Search, "search-icon", TEXT2)),
            ),
    );
    if s.search_open {
        let field = text_input(&s.search, body(13.0, 400.0))
            .key("search-input")
            .label("Search")
            .placeholder("Search bots / chats", c(TEXT3))
            .color(c(TEXT))
            .align_y(Align::Center)
            .grow(1.0)
            .h(36.0)
            .px(12.0)
            .radius(18.0)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER2))
            .motion(motion::SNAP)
            .on_edit(|st: &mut State| &mut st.search);
        side = side.child(
            row()
                .key("search-row")
                .mt(8.0)
                .transition(enter_snap())
                .motion(motion::SNAP)
                .enter_in_instant()
                .child(field),
        );
    }
    // Scrolling middle: Wots + Chats only — the one grow child.
    let mut middle = col().key("sidebar-scroll-inner").w_full().pb(16.0).gap(2.0);
    middle = middle.child(
        row()
            .key("wots-head")
            .w_full()
            .mt(16.0)
            .mb(6.0)
            .center_y()
            .child(
                text("Wots".to_string())
                    .key("wots-label")
                    .font(body(13.0, 600.0))
                    .color(c(TEXT3))
                    .ml(10.0),
            )
            .child(el().key("wots-head-grow").grow(1.0))
            .child(
                el().key("new-wot-btn")
                    .role("button")
                    .label("New wot".to_string())
                    .h(28.0)
                    .px(8.0)
                    .center()
                    .radius(8.0)
                    .hover_fill(c(SURFACE))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(|st: &mut State| wot_admin::open_new(st))
                    .child(
                        text("New wot".to_string())
                            .font(body(13.0, 500.0))
                            .color(c(TEXT2)),
                    ),
            ),
    );
    let mut bot_list = col().key("bot-list").w_full().gap(2.0);
    // F11 deferred bot virtualization: rosters are wot counts (a
    // handful in practice), so all-rows materialization is bounded by
    // the number of wots a user creates; virtualize this list if a
    // realistic roster exceeds ~100 wots (each row is ~30 elements).
    // Until then the Chats list below carries the virtualization.
    for (i, b) in s
        .bots
        .iter()
        .filter(|b| q.is_empty() || b.id.contains(&q))
        .enumerate()
    {
        bot_list = bot_list.child(bot_row(s, b, i));
    }
    middle = middle.child(bot_list);
    // The "Chats" label always renders (SB-B3); with no chats a
    // one-line guide keeps first-run users off a bare void.
    middle = middle.child(section_label("chats-label", "Chats"));
    if s.chat_order.is_empty() {
        middle = middle.child(
            text("No chats yet".to_string())
                .key("chats-empty")
                .ml(10.0)
                .mt(2.0)
                .font(body(13.0, 400.0))
                .color(c(TEXT3)),
        );
    } else {
        // Virtualized Chats: only the viewport (plus overscan) rows
        // are built, so thousands of chats cost what the visible
        // screenful costs. `chat_order_gen` bumps only when poll's
        // recompute changes the order/search result, letting layout
        // skip the per-row key scan on steady frames. Recency bumps
        // rekey in place — Rune anchoring keeps the reader's row
        // put — and only a selection change reveals (below).
        let selected_key = match &s.sel {
            Sel::Session(id) if s.chat_order.contains(id) => Some(format!("chat/{id}")),
            _ => None,
        };
        let chat_list = col()
            .key("chat-list")
            .w_full()
            .gap(2.0)
            .growth(GrowthSpec::default())
            .virtual_rows(
                s.chat_order.len(),
                // Row height; the list's 2pt gap is added by the extent
                // index on top of the estimate for unmounted rows.
                34.0,
                |s: &State, i| match s.chat_order.get(i) {
                    Some(id) => Cow::Owned(format!("chat/{id}")),
                    None => Cow::Owned(format!("chat/missing-{i}")),
                },
                chat_sidebar_row,
            )
            .virtual_rows_version(s.chat_order_gen)
            .virtual_overscan(1.0, 0.5)
            .reveal_selected(true)
            .virtual_selected_row(selected_key.as_deref());
        middle = middle.child(chat_list);
    }
    side = side.child(
        col()
            .key("sidebar-scroll")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .fill(c(SIDEBAR_BG))
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            // Hold the first visible row in place when content above it
            // changes (a chat bump reordering the virtual list, bot rows
            // filtering): the virtual list anchors inserts/removals on
            // its own, and this covers the reorders it deliberately
            // slides instead. Inert at the very top, so a bumped chat
            // still lands visibly at the top there.
            .scroll_anchor()
            .child(middle),
    );
    // Pinned footer (solid fill, painted after the scroller): hairline,
    // Library icon row, then the user/profile row. Daemon status lives
    // only as the profile row's sublabel (dot + word, with a tiny
    // Retry only while disconnected) — there is no banner box.
    // It can never scroll away.
    let mut footer = col()
        .key("sidebar-footer")
        .w_full()
        .fill(c(SIDEBAR_BG))
        .shrink()
        .pb(6.0)
        .child(hairline_el("footer-hairline", BORDER2))
        .child(library_icon_row(s));
    // User/profile row (identity from the environment; the demo seed
    // keeps the screenshot's). Alignment law: sidebar px16 + row px10
    // puts the avatar's left edge on the wot reference x26, and
    // + 28 avatar + 10 gap lands the name column on x64.
    let (user_name, initial_str) = if s.demo {
        ("Armand Segall".to_string(), "AS".to_string())
    } else {
        cached_user_identity()
    };
    let daemon_line = daemon_status_line(s.connected, &s.daemon_version, &s.conn_label);
    let daemon_dot = if s.connected { GREEN_OK } else { AMBER };
    let profile_open = s.expanded.contains(PROFILE_MENU_KEY);
    let user_name_label = user_name.clone();
    // Name line carries the tiny Retry at its right end (only while
    // disconnected): keeping it off the status line lets the full
    // "Daemon not reachable" word fit under the name at this width.
    let mut user_name_row = row()
        .key("user-name-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(user_name)
                .key("user-name")
                .font(body(13.5, 500.0))
                .color(c(TEXT))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if !s.connected {
        // h24 outline pill, same reconnect-flag press the old banner
        // wired (no duplicated logic).
        user_name_row = user_name_row.child(
            el().key("daemon-retry")
                .role("button")
                .label("Retry daemon connection".to_string())
                .h(24.0)
                .px(10.0)
                .center()
                .radius(12.0)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER3))
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|st: &mut State| request_reconnect(st))
                .shrink()
                .child(
                    text("Retry".to_string())
                        .font(body(12.0, 500.0))
                        .color(c(TEXT2)),
                ),
        );
    }
    // Whole profile row is the button: toggling its popup. Opening
    // removes the overflow menu's key (the two menus are mutually
    // exclusive). The nested daemon Retry keeps its own press — a
    // nested button inside a row button wins, as chat-delete does.
    let mut user_row = row()
        .key("user-row")
        .role("button")
        .label(user_name_label)
        .w_full()
        .mt(6.0)
        .px(10.0)
        .center_y()
        .on_press(move |st: &mut State| {
            if toggle_expanded_key(st, PROFILE_MENU_KEY) {
                st.expanded.remove(HEADER_MENU_KEY);
            }
        })
        .child(
            el().key("user-avatar")
                .size(28.0, 28.0)
                .radius(14.0)
                .fill(c(SURFACE2))
                .center()
                .shrink()
                .child(text(initial_str).font(body(13.0, 700.0)).color(c(TEXT2))),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .ml(10.0)
                .child(user_name_row)
                .child(
                    row()
                        .key("daemon-status")
                        .mt(2.0)
                        .gap(6.0)
                        .center_y()
                        .shrink()
                        .min_w(0.0)
                        .child(
                            el().key("daemon-status-dot")
                                .size(6.0, 6.0)
                                .radius(3.0)
                                .fill(c(daemon_dot))
                                .shrink(),
                        )
                        .child(
                            text(daemon_line)
                                .key("daemon-status-line")
                                .font(body(12.0, 400.0))
                                .color(c(TEXT3))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                ),
        );
    if profile_open {
        // Out-of-flow above the profile row: the popup never pushes
        // footer (or any other) layout.
        user_row = user_row.child(profile_menu().absolute(0.0, -50.0));
    }
    footer = footer.child(user_row);
    side = side.child(footer);

    // ---- main
    let bot_id = s.display_bot();
    let bot = s.bot(&bot_id);
    let bot_name = bot
        .map(|b| prettify(&b.id))
        .unwrap_or_else(|| prettify(&bot_id));
    let accent_hex = bot
        .map(|b| ACCENTS[b.accent % ACCENTS.len()].0)
        // No bot in context: neutral muted, never the global teal ACCENTS[0].
        .unwrap_or(TEXT3);
    let ses = s.cur();

    // Chat header (Sidebar/Messages winners, centre-only identity):
    // NO avatar blob and NO bot name/status at the left edge in any
    // chat view — header-left is intentionally empty on Chat; bot
    // identity lives only in the floating centre pill over the
    // transcript. The single trailing `…` button at right opens the
    // overflow menu (Memory / Skills / MCP / Persona / Settings). The old
    // permanent header pills are gone. On other pages the header
    // just carries the page title.
    let header_left: El = if matches!(s.page, Page::Chat | Page::Settings | Page::Memory) {
        // One title per page (S-B1/B-B7): Settings and Memory render
        // their own 24px pane titles, so the shell header carries no
        // second title; on Chat the floating centre pill is the only
        // identity. The 56px header bar (and its window drag) stays;
        // no back/breadcrumb lived here to preserve.
        row()
            .key("header-left")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .center_y()
    } else {
        row()
            .key("header-left")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .center_y()
            .child(
                text(s.page.title().to_string())
                    .font(body(14.0, 600.0))
                    .color(c(TEXT)),
            )
    };

    let mut right_head = row().key("head-right").gap(8.0).center_y();
    let menu_open = s.expanded.contains(HEADER_MENU_KEY);
    let mut menu_slot = el().key("header-menu-slot").w_full().h(0.0);
    // Docked routines rail toggle: the monitor icon at the chat header's
    // right (reference "{Bot}'s computer"), also present on the Jobs page.
    // Same 32px slot/size in both states, left of the overflow button
    // (which stays pinned at the right edge), so opening never shifts it.
    if matches!(s.page, Page::Chat | Page::Jobs) {
        let rail_open = s.jobs.rail_open;
        right_head = right_head.child(
            el().key("jobs-rail-toggle")
                .role("button")
                .label(if rail_open {
                    "Close routines".to_string()
                } else {
                    "Routines".to_string()
                })
                .size(32.0, 32.0)
                .center()
                .radius(16.0)
                .fill(if rail_open { c(SURFACE2) } else { c(SURFACE) })
                .border(1.0, if rail_open { c(BORDER3) } else { c(BORDER2) })
                .hover_fill(c(SURFACE2))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|st: &mut State| jobs_page::toggle_rail(st))
                .shrink()
                .child(nav_icon(
                    NavIcon::Monitor,
                    "jobs-rail-toggle-icon",
                    if rail_open { TEXT } else { TEXT2 },
                )),
        );
    }
    if s.page == Page::Chat {
        if let Some(x) = ses {
            if x.status == "paused" {
                let sid = x.id.clone();
                right_head = right_head.child(pill_button(
                    "resume-btn".into(),
                    "Resume".into(),
                    true,
                    move |st: &mut State| {
                        if st.demo {
                            if let Some(ss) = st.session_mut(&sid) {
                                ss.status = "running".into();
                                ss.paused_reason = None;
                            }
                        } else {
                            let _ = send_op(
                                st,
                                serde_json::json!({ "type": "resume", "session": sid }),
                            );
                        }
                    },
                ));
            }
            let menu_toggle = HEADER_MENU_KEY.to_string();
            right_head = right_head.child(
                el().key("overflow-btn")
                    .role("button")
                    .label("More actions for this wot".to_string())
                    .size(32.0, 32.0)
                    .center()
                    .radius(16.0)
                    .fill(if menu_open { c(SURFACE2) } else { c(SURFACE) })
                    .border(1.0, if menu_open { c(BORDER3) } else { c(BORDER2) })
                    .hover_fill(c(SURFACE2))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(move |st: &mut State| {
                        if !st.expanded.remove(&menu_toggle) {
                            // Opening the ⋯ menu closes the profile popup.
                            st.expanded.remove(PROFILE_MENU_KEY);
                            st.expanded.insert(menu_toggle.clone());
                        }
                    })
                    .shrink()
                    .child(nav_icon(
                        NavIcon::Overflow,
                        "overflow-icon",
                        if menu_open { TEXT } else { TEXT2 },
                    )),
            );
            if menu_open {
                // Out-of-flow overlay under the `…` button, not an in-flow
                // row: top 64 = 56 header + 8 gap, right 24 = the header's
                // right padding (the 220 px card's right edge aligns with
                // the button's). In flow this grew the layout by the menu
                // height and pushed the transcript down on every toggle.
                menu_slot = row()
                    .key("header-menu-row")
                    .pin(None, Some(64.0), Some(24.0), None)
                    .child(overflow_menu(&x.bot));
            }
        }
    }

    let header = row()
        .key("header")
        .w_full()
        .h(56.0)
        .px(24.0)
        .gap(10.0)
        .center_y()
        .window_drag()
        .child(header_left)
        .child(right_head);

    let mut main = col()
        .key("main")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(c(APP_BG));

    // ---- stream
    // Bottom spacer height this frame: full height, or 0 once deflated
    // by a tail-gap crossing (the element stays mounted at height 0 so
    // `BOTTOM_SPACER_KEY` and its landings still resolve). A pending
    // send anchor always keeps it inflated.
    let spacer_h = if s.spacer_deflated && s.send_anchor.is_none() {
        0.0
    } else {
        bottom_spacer_height(s.messages_viewport_h)
    };
    let mut stream_inner = col()
        .key("stream-inner")
        .w_full()
        .px(24.0)
        .pt(4.0)
        .pb(16.0)
        .gap(10.0);
    // F4: no REFLOW container animation while a turn streams (it
    // re-lays-out the whole window per token); settled frames keep it.
    if stream_reflow_on(ses) {
        stream_inner = stream_inner.motion(motion::REFLOW);
    }
    if let Some(x) = ses {
        // Consecutive tool calls render as one activity group; an
        // approval-pending tool is excluded here and shows only as its
        // approval card below (existing order), never duplicated.
        // F5: ranges / approval set / latest run / face expr come from
        // the poll-precomputed cache when built; the derivations are
        // the identical fallback for direct builder calls.
        // Transcript window: only `items[visible_from..]` builds rows.
        let vis = window_from(x);
        let window = &x.items[vis..];
        let fallback_by_start: HashMap<usize, (usize, usize)>;
        let fallback_approvals: HashSet<String>;
        let (range_by_start, approval_calls): (&HashMap<usize, (usize, usize)>, &HashSet<String>) =
            match &x.tool_cache {
                Some(c) => (&c.ranges_by_start, &c.approval_calls),
                None => {
                    fallback_approvals = x
                        .approvals
                        .iter()
                        .map(|approval| approval.call.clone())
                        .filter(|call| !call.is_empty())
                        .collect();
                    fallback_by_start = tool_activity_ranges(window, &fallback_approvals)
                        .into_iter()
                        .map(|(a, b)| (vis + a, (vis + a, vis + b)))
                        .collect();
                    (&fallback_by_start, &fallback_approvals)
                }
            };
        // Latest working avatar (design §3): the wot's face once, before
        // the latest run (or before the thinking row while nothing has
        // answered yet). Older runs carry no face.
        let run_start = match &x.tool_cache {
            Some(c) => c.latest_run_abs.map(|a| a - vis),
            None => latest_run_start(window),
        };
        let working = x.status == "running";
        // The face acts out the session's real activity (Expr).
        let face_expr = match &x.tool_cache {
            Some(c) => c.expr,
            None => session_expr(x),
        };
        let chat_bot = s.bot(&x.bot);
        if vis > 0 {
            stream_inner = stream_inner.child(load_earlier_view(&x.id));
        }
        let mut rel = 0usize;
        while rel < window.len() {
            let idx = vis + rel;
            if Some(rel) == run_start {
                stream_inner = stream_inner.child(memo_latest_avatar(
                    s,
                    x,
                    chat_bot,
                    working,
                    face_expr,
                    x.settle_gen,
                    accent_hex,
                ));
            }
            if let Some(&(start, end)) = range_by_start.get(&idx) {
                stream_inner = stream_inner.child(memo_tool_group(s, x, start, end, accent_hex));
                rel = end - vis;
                continue;
            }
            let pending_approval = matches!(
                &x.items[idx],
                Item::Tool { call, .. } if approval_calls.contains(call)
            );
            if !pending_approval {
                // F1: settled rows are memoized; the streaming row
                // rebuilds per token inside `memo_transcript_row`.
                stream_inner = stream_inner.child(memo_transcript_row(s, x, idx, rel));
            }
            rel += 1;
        }
        // Quiet action row under the latest finished run only.
        if run_start.is_some() && !working && x.status != "paused" {
            if let Some(actions) = message_actions_view(s, x) {
                stream_inner = stream_inner.child(actions);
            }
        }
        for (i, a) in x.approvals.iter().enumerate() {
            stream_inner = stream_inner.child(approval_view(x, a, i));
        }
        for (i, sec) in x.secrets.iter().enumerate() {
            let didx = s
                .secret_drafts
                .iter()
                .position(|(k, _)| k == &sec.id)
                .unwrap_or(usize::MAX);
            if didx != usize::MAX {
                stream_inner = stream_inner.child(secret_view(s, x, sec, didx));
            }
            let _ = i;
        }
        if x.status == "running" {
            let running_tool = running_tool_label(x);
            let verb: String = if ses.map(|y| y.streaming_turn.is_some()).unwrap_or(false) {
                "Writing".into()
            } else if let Some(label) = running_tool {
                format!(
                    "Running {}",
                    label.split_whitespace().next().unwrap_or("tool")
                )
            } else {
                // Honest fallback (M-B3): never claim "Exploring" while
                // the run may simply be writing; "Working" always holds.
                "Working".into()
            };
            let verb = thinking_label(&verb, x.run_started_t, s.clock_t);
            if run_start.is_none() {
                stream_inner = stream_inner.child(memo_latest_avatar(
                    s,
                    x,
                    chat_bot,
                    working,
                    face_expr,
                    x.settle_gen,
                    accent_hex,
                ));
            }
            stream_inner = stream_inner.child(thinking_row(&verb));
        }
        if x.status == "paused" {
            let reason = x.paused_reason.clone().unwrap_or_else(|| "paused".into());
            let sid = x.id.clone();
            stream_inner = stream_inner.child(
                row().key("paused-banner").w_full().justify_start().child(
                    row()
                        .key("paused-card")
                        .radius(14.0)
                        .fill(c("#241a08"))
                        .border(1.0, c(AMBER))
                        .px(12.0)
                        .py(8.0)
                        .gap(10.0)
                        .center_y()
                        .transition(
                            Transition::offset(0.0, -6.0)
                                .combined(Transition::opacity())
                                .springs(motion::pair::SETTLE),
                        )
                        .enter_in_instant()
                        .child(
                            text(format!("Paused · {reason}"))
                                .font(body(13.0, 500.0))
                                .color(c(TEXT2)),
                        )
                        .child(pill_button(
                            "paused-resume".into(),
                            "Resume".into(),
                            true,
                            move |st: &mut State| {
                                if st.demo {
                                    if let Some(ss) = st.session_mut(&sid) {
                                        ss.status = "running".into();
                                        ss.paused_reason = None;
                                    }
                                } else {
                                    let _ = send_op(
                                        st,
                                        serde_json::json!({ "type": "resume", "session": sid }),
                                    );
                                }
                            },
                        )),
                ),
            );
        }
        // M-E1 trailing bottom spacer: transparent, viewport − gap tall,
        // so the send anchor can land the newest user row 56 px below
        // the transcript top even on a transcript shorter than one
        // viewport (a first send in a new chat). The scroller's
        // stick-bottom stop guard (below) keeps pinned loads ending at
        // the real content bottom above it, not at the spacer's end.
        stream_inner = stream_inner.child(el().key(BOTTOM_SPACER_KEY).w_full().h(spacer_h));
    }
    // Empty transcript (draft or a session with nothing in it): no
    // scroller and no hero — the floating centre pill sits vertically
    // centred between header and composer.
    let show_empty = s.page == Page::Chat
        && ses.is_none_or(|x| {
            x.items.is_empty()
                && x.approvals.is_empty()
                && x.secrets.is_empty()
                && x.status != "running"
                && x.status != "paused"
        });
    let stream = if show_empty {
        col()
            .key("messages")
            .w_full()
            .grow(1.0)
            .shrink()
            .px(24.0)
            // Measure the pane here too, so the height is already known
            // on the first scrolled frame (a first send leaves draft).
            .on_layout_tx(messages_viewport_layout)
            .child(el().key("empty-top-space").w_full().grow(1.0))
            .child(empty_bot_view(s))
            .child(el().key("empty-bottom-space").w_full().grow(1.0))
    } else {
        // Keyed per session (`messages/{id}`): Rune preserves scroll
        // offset per element key, so a shared `"messages"` scroller kept
        // the previous session's mid-transcript offset across switches.
        // A fresh key mounts fresh, and `stick_bottom` plus the stop
        // guard below pin the load at the real content bottom.
        let mut scroller = col()
            .key(
                ses.map(|x| messages_scroller_key(&x.id))
                    .unwrap_or_else(|| "messages".to_string()),
            )
            .w_full()
            .grow(1.0)
            .shrink()
            .scroll(ScrollSpec { stick_bottom: true })
            // Top fade (a real alpha mask, no overlay, never blocks the
            // pointer): rows sliding up under the header and floating pill
            // dissolve over 72 pt instead of hard-clipping, so the previous
            // reply barely shows during the send scroll. Strength follows
            // the hidden extent, so a transcript at its top stays hard.
            // The bottom edge keeps its 16 pt fade above the composer.
            .scroll_fade(
                ScrollFade::strength(TRANSCRIPT_TOP_FADE)
                    .full_at(32.0)
                    .with_end(ScrollFade::strength(16.0)),
            )
            .on_layout_tx(messages_viewport_layout)
            // Record each frame's scroll position for the deflate
            // triggers (see `scroll_was_programmatic`) and the
            // jump-to-latest button's visibility (see the overlay
            // assembly below).
            .on_scroll_offset({
                let cell = s.scroll_pos.clone();
                move |pos| {
                    if let Ok(mut g) = cell.lock() {
                        *g = pos;
                    }
                }
            })
            // Deflation trigger (see `on_messages_tail_gap`): margin is
            // the full spacer height for the current measured viewport,
            // recomputed per view; `far` flips false exactly when the
            // reader crosses the real content bottom downward.
            .on_scroll_tail_gap_if(
                bottom_spacer_height(s.messages_viewport_h),
                on_messages_tail_gap,
            )
            .on_at_bottom_if(on_messages_at_bottom)
            .child(stream_inner);
        // M-E1 stop guard: pinned, the viewport would end at the bottom
        // spacer (a blank viewport). Instead detach in the same frame
        // where the spacer's top — the real content's bottom — sits at
        // the viewport's bottom edge. Before the first measure it arms
        // at the fallback height; the first layout report then lands
        // the exact measured position (see `messages_viewport_layout`).
        // Omitted while the spacer is deflated (height 0): stick-bottom
        // then pins at the real content end itself, and the guard —
        // whose target, the spacer's top, sits a padding-height above
        // the viewport bottom there — would detach the follow instead.
        if spacer_h > 0.0 {
            let guard_vh = measured_viewport_h(s.messages_viewport_h)
                .unwrap_or(BOTTOM_SPACER_FALLBACK_VIEWPORT_H);
            scroller = scroller.stick_bottom_stop_at(BOTTOM_SPACER_KEY, guard_vh);
        }
        scroller
    };
    // Active transcript: the centre pill floats over the top of the
    // messages (pinned out of flow inside the stream wrap, centred
    // horizontally) — the chat's only bot identity besides the header
    // name/status text. Empty transcripts centre the same pill in-flow.
    // The jump-to-latest button pins to the stream wrap's bottom-right
    // corner under the same gate.
    let stream = if s.page == Page::Chat && !show_empty {
        let mut wrap = col()
            .key("stream-wrap")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(stream);
        if let Some(pill) = centre_bot_pill(s) {
            wrap = wrap.child(
                row()
                    .key("centre-pill-overlay")
                    .w_full()
                    .center()
                    // Top −6 relative to the stream wrap (56px header
                    // +10px was pin 10, centre-y 82): puts the 32px
                    // pill's centre at 66, the same line as the
                    // sidebar "+ New chat" row (top 48 + height 36).
                    .pin(Some(0.0), Some(-6.0), Some(0.0), None)
                    .child(pill),
            );
        }
        // Jump-to-latest visibility is computed in `poll` (stored in
        // `jump_latest_visible`) so a flip rebuilds this view.
        let jump_visible = s.jump_latest_visible;
        let mut jump_btn = el()
            .key("jump-latest-btn")
            .role("button")
            .label("Jump to latest")
            .size(36.0, 36.0)
            .center()
            .radius(18.0)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER2))
            .shadow(2.0, 8.0, c("#00000055"))
            .opacity(if jump_visible { 1.0 } else { 0.0 })
            .scale(if jump_visible { 1.0 } else { 0.8 })
            .motion(motion::SNAP)
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .preserve_focus_on_press(true)
            .on_press(|st: &mut State| st.jump_latest_pending = true)
            .child(centre_chevron("jump-latest-chevron", false));
        if !jump_visible {
            // Hidden must not take presses: opacity 0 alone still hits
            // (the kit's primary-target test ignores authored opacity),
            // while `inert` removes the subtree from hit testing
            // entirely — presses pass through to the transcript below.
            // `disabled` also drops it from focus/a11y while hidden.
            jump_btn = jump_btn.inert().disabled(true);
        }
        wrap = wrap.child(
            row()
                .key("jump-latest-overlay")
                .pin(None, None, Some(24.0), Some(16.0))
                .child(jump_btn),
        );
        wrap
    } else {
        stream
    };
    if s.page == Page::Chat {
        // Header first (SB-C1): the draggable h56 header tops the main
        // column in every mode; bot identity floats in the centre of
        // the transcript below, never in the header. The menu slot is
        // last (after the stream) so the pinned card paints and hits
        // above the transcript, like the centre-pill overlay; closed it
        // is the zero-height slot, so ordering changes no layout.
        main = main.child(header).child(stream).child(menu_slot);
    } else if s.page == Page::Settings {
        // Settings owns its shell (200px rail + internally scrolling pane +
        // pinned footer save bar), so it gets the full remaining height
        // under the header instead of the outer page scroll — inside
        // `page-scroll` its `h_full` rail would be unbounded and the
        // footer would scroll away. Other pages keep the scroll below.
        let page_col = col()
            .key("page-settings")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(page_view(s, win_w));
        main = main.child(header).child(page_col);
    } else {
        let page_col = col()
            .key("page-scroll")
            .w_full()
            .grow(1.0)
            .shrink()
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .scroll_edge_fade(16.0)
            // Cap the measure so long page texts wrap instead of measuring at
            // intrinsic single-line width (same reason chat bubbles wrap).
            .child(
                col()
                    .key("page-width")
                    .w_full()
                    .max_w(980.0)
                    .child(page_view(s, win_w)),
            );
        main = main.child(header).child(page_col);
    }

    // ---- queue + error (above composer)
    if s.page == Page::Chat {
        if let Some(x) = ses {
            if !x.queue.is_empty() {
                // Composer-anchored queue rows: one compact 36px row per
                // queued message in the same centred 720px column as the
                // composer bar below (same px24 gutter, same SURFACE /
                // BORDER2 pill tokens), stacked at a 6px gap in the
                // bottom-anchored slot above the bar — the stream above
                // absorbs the height, so the bar's own rect never moves
                // when the queue mounts/unmounts. Row anatomy: drawn
                // clock glyph (the Jobs nav icon) + one-line ellipsised
                // muted text + two icon-only 28px actions (paper-plane
                // send-now, × remove; `.label` + `.help` tooltips carry
                // the verbs — no pill text).
                let mut qcol = col().key("queue").w_full().px(24.0).gap(6.0).pb(6.0);
                for (i, q) in x.queue.iter().enumerate() {
                    let (qid, sid) = (q.id.clone(), x.id.clone());
                    let (qid2, sid2) = (q.id.clone(), x.id.clone());
                    qcol = qcol.child(
                        row()
                            .key(format!("queue-centre/{}", q.id))
                            .w_full()
                            .center()
                            .child(
                                row()
                                    .key(format!("queue/{}", q.id))
                                    .w_full()
                                    .max_w(720.0)
                                    .h(36.0)
                                    .px(8.0)
                                    .gap(8.0)
                                    .center_y()
                                    .radius(18.0)
                                    .fill(c(SURFACE))
                                    .border(1.0, c(BORDER2))
                                    .transition(enter_snap())
                                    .enter_delay(i as f32 * 0.05)
                                    .enter_in_instant()
                                    .child(nav_icon(
                                        NavIcon::Jobs,
                                        &format!("queue-clock/{}", q.id),
                                        TEXT3,
                                    ))
                                    .child(
                                        text(q.text.clone())
                                            .key(format!("queue-text/{}", q.id))
                                            .font(body(13.0, 400.0))
                                            .color(c(TEXT3))
                                            .grow(1.0)
                                            .shrink()
                                            .min_w(0.0)
                                            .truncate(),
                                    )
                                    .child(queue_icon_button(
                                        format!("queue-now/{}", q.id),
                                        "Send now",
                                        queue_send_icon(
                                            &format!("queue-send-icon/{}", q.id),
                                            TEXT2,
                                        ),
                                        move |st: &mut State| {
                                            if !st.demo {
                                                let _ = send_op(st, serde_json::json!({ "type": "send_queued_now", "session": sid, "id": qid }));
                                            }
                                        },
                                    ))
                                    .child(queue_icon_button(
                                        format!("queue-del/{}", q.id),
                                        "Remove",
                                        queue_remove_icon(
                                            &format!("queue-remove-icon/{}", q.id),
                                            TEXT2,
                                        ),
                                        move |st: &mut State| {
                                            if st.demo {
                                                if let Some(ss) = st.session_mut(&sid2) {
                                                    ss.queue.retain(|y| y.id != qid2);
                                                }
                                            } else {
                                                let _ = send_op(st, serde_json::json!({ "type": "remove_queued", "session": sid2, "id": qid2 }));
                                            }
                                        },
                                    )),
                            ),
                    );
                }
                main = main.child(qcol);
            }
        }
    }
    if s.page == Page::Chat && !s.error_note.is_empty() {
        main = main.child(
            row().key("error-note").w_full().px(24.0).pb(4.0).child(
                text(format!("wotd: {}", s.error_note))
                    .font(body(13.0, 400.0))
                    .color(c(RED))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            ),
        );
    }

    // ---- composer: one pill, one trailing slot. The slot state is
    // derived from the real draft/running state (M13): Stop while
    // running, else Send — armed (the chat wot's light colour with a
    // near-black glyph) only when the draft is non-empty. An empty
    // draft shows the same arrow dimmed and truly disabled: no role,
    // no press scale/motion, no hover, no handler (M-C1 — the old Mic
    // no-op button is gone; there is no voice path to wire). Focus
    // (M-B4/M-C2): the bar rests at 0.98 paint scale unfocused and
    // expands to 1.0 on field focus while a pinned neutral TEXT ring
    // fades in on SNAP (below; replaces the instant `focus_within_ring`
    // outline) — and the same `focus_ring` on the 36px slot itself
    // when it is armed.
    let has_text = !s.draft.text.trim().is_empty();
    let running_now = ses.is_some_and(|x| x.status == "running");
    let slot_kind = slot_state(has_text, running_now);
    let slot_armed = running_now || has_text;
    let (slot_key, slot_label, slot_glyph_kind) = match slot_kind {
        SlotKind::Send => ("composer-slot-send", "Send", "send"),
        SlotKind::Stop => ("composer-slot-stop", "Stop", "stop"),
    };
    let slot_glyph_color = match slot_kind {
        SlotKind::Send if has_text => c(APP_BG),
        SlotKind::Stop => c(TEXT),
        SlotKind::Send => c(TEXT3), // dimmed arrow on the disabled Send
    };
    let mut slot = el()
        .key(slot_key.to_string())
        .size(36.0, 36.0)
        .center()
        .radius(18.0)
        .shrink()
        .motion(motion::MORPH)
        .transition(
            Transition::scale(0.92)
                .combined(Transition::opacity())
                .springs(motion::pair::MORPH),
        );
    if slot_armed {
        slot = slot
            .role("button")
            .label(slot_label.to_string())
            .press_scale(0.97)
            .focus_ring(1.5, 2.0, c(TEXT))
            .token_press_motion(motion::INSTANT, motion::MORPH);
    }
    // Send colour (M-B4): the display wot's light accent inside its own
    // chat/draft; neutral TEXT when no wot is in context.
    let send_fill = bot
        .map(|b| c(ACCENTS[b.accent % ACCENTS.len()].0))
        .unwrap_or(c(TEXT));
    slot = match slot_kind {
        SlotKind::Send if has_text => slot
            .fill(send_fill)
            .hover_fill(send_fill)
            .on_press(|st: &mut State, tx: &mut Tx| send_current(st, tx)),
        SlotKind::Stop => {
            let sid = ses.map(|x| x.id.clone()).unwrap_or_default();
            slot.fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .hover_fill(c(BUBBLE_BOT))
                .on_press(move |st: &mut State| stop_turn(st, &sid))
        }
        // Disabled Send (empty draft, M-C1): raised fill + hairline with
        // the dimmed arrow from `slot_glyph_color` — visibly present,
        // responding to nothing.
        SlotKind::Send => slot.fill(c(SURFACE2)).border(1.0, c(BORDER2)),
    };
    let slot = slot.child(slot_glyph(
        &format!("{slot_key}-glyph"),
        slot_glyph_kind,
        slot_glyph_color,
    ));
    let placeholder = format!("Message {bot_name}");
    // The placeholder is drawn by the multi-line field, so an over-long
    // one wraps onto several lines when the bar is squeezed (long model
    // label slot at a narrow window). Cap the drawn hint to one line's
    // worth of characters; the accessible name keeps the full text.
    let placeholder_drawn = if placeholder.chars().count() > 28 {
        let head: String = placeholder.chars().take(27).collect();
        format!("{head}\u{2026}")
    } else {
        placeholder.clone()
    };
    // Mention pills in the draft: SURFACE2 capsule + BORDER3 ring +
    // the bot's raster face + a bold prettified-name label (no `@`;
    // weight via a per-frame span over each pill range; the marks
    // themselves live in `draft`, so caret/editing stay kit-native).
    // Same treatment as chat `mention_chip`, sized by kit pill metrics.
    let pill_bold: Vec<Span> = s
        .draft
        .pills()
        .map(|(r, _)| Span::new(r.start, r.end).weight(700.0))
        .collect();
    let pill_faces: HashMap<String, Pixels> = s
        .bots
        .iter()
        .map(|b| (b.id.clone(), bot_avatar_pixels(b)))
        .collect();
    let field = text_input(&s.draft, body(15.0, 400.0))
        .key("composer")
        .label(placeholder.clone())
        .placeholder(placeholder_drawn, c(MUTED))
        .color(c(TEXT))
        .align_y(Align::Center)
        .w_full()
        .shrink()
        .min_w(0.0)
        // `text_input` wraps only at spaces by default (its
        // `wrap_anywhere` is set for secure fields only), so a long
        // unbroken word's min-content is the whole word: the glyphs
        // paint past the field, over the Send slot and out of the
        // window. `El::wrap_anywhere` breaks inside a word only when
        // the word alone would overflow the line and lowers the
        // min-content width (rune `el/text/wrap.rs`); with the
        // shrink/min_w(0) above the row can then keep the field
        // inside the bar. Spaced text wraps exactly as before.
        .wrap_anywhere()
        .px(8.0)
        .pill_style(|_id| {
            PillStyle::new()
                .bg(c(SURFACE2))
                .fg(c(TEXT))
                .ring(c(BORDER3), 1.0)
                .radius(999.0)
                .pad_x(8.0)
                .margin_x(4.0)
        })
        .pill_image(move |id| pill_faces.get(id).cloned())
        .decorations(pill_bold)
        .on_edit(|st: &mut State| &mut st.draft)
        // `on_input_key`, not `on_key`: generic `on_key` is skipped
        // while a text field has focus (kit `element_key` bails when a
        // field is focused), so the popup/typed-mention interception
        // in `composer_on_key` must hang off the input itself. Popup
        // arrow/Enter navigation also hangs off `on_key_preview`,
        // the earliest element hook (it runs before the keymap, the
        // default button and `on_input_key`), and only while the
        // popup is open with a selection to move/accept.
        .on_key_preview(composer_preview_key)
        .on_input_key(composer_on_key)
        .on_submit(send_current);
    // Growth: the kit `auto_grow` viewport fits the field to its wrapped
    // lines (1..`COMPOSER_MAX_LINES`), then scrolls inside with the caret
    // kept in view, so the bar grows in height instead of the text
    // overflowing horizontally or painting over the Send slot. The
    // viewport takes the row's flexible width; the field keeps its key
    // and handlers (attached above, per `auto_grow`'s contract).
    let field = auto_grow(field, 1, COMPOSER_MAX_LINES)
        .key("composer-scroll")
        .grow(1.0)
        .shrink()
        .min_w(0.0);
    // Focus expansion: unfocused the bar rests at 0.98 paint scale
    // (layout box unchanged; kit scale pivots about the centre) and
    // expands to 1.0 on field focus while a pinned TEXT ring fades
    // in — paint-only, no reflow. Both ride mechanisms that play on
    // a landing commit (the field-press commit lands, so authored
    // scale/opacity property tracks snap — Runtime samples prove
    // it): the scale is a finite sequence swapped by focus state (a
    // changed spec restarts its track; the played-out pose holds),
    // and the ring mounts/unmounts with a SNAP presence fade, like
    // the composer popup. The ring is a plain border element (no
    // handler, hit flag, role or focus), so it never takes presses
    // meant for the field or bar buttons. Under Reduce Motion: no
    // sequence (scale stays 1.0) and the ring mounts/unmounts with
    // no transition. Focus source is the field itself
    // (`draft.focused`): the model label preserves field focus on
    // press, so pointer focus anywhere in the bar reads the same;
    // Tabbing off the field to a bar button blurs it and bar + ring
    // rest.
    let composer_focused = s.draft.focused;
    let reduced_motion = _cx.is_reduced_motion();
    let mut composer = row()
        .key("composer-bar")
        .w_full()
        .max_w(720.0)
        // Height follows the auto-grown field (plus this 6px vertical
        // padding): 56px at one line, capped at `COMPOSER_BAR_MAX_H`
        // once the field scrolls internally.
        .min_h(COMPOSER_BAR_MIN_H)
        .max_h(COMPOSER_BAR_MAX_H)
        .py(6.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(28.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .child(field);
    if !reduced_motion {
        static COMPOSER_FOCUS_BEATS: [Beat; 2] =
            [Beat::new(0.0).scale(0.98), Beat::new(0.25).scale(1.0)];
        static COMPOSER_REST_BEATS: [Beat; 2] =
            [Beat::new(0.0).scale(1.0), Beat::new(0.25).scale(0.98)];
        composer = composer.sequence(Sequence::new(if composer_focused {
            &COMPOSER_FOCUS_BEATS
        } else {
            &COMPOSER_REST_BEATS
        }));
    }
    // Visible whenever a one-shot model OR effort is armed (effort
    // alone rides the saved default model), showing `model` plus
    // `\u{00b7} <effort label>` when an effort is armed; pressing it
    // reopens the picker on the same selection.
    let label_model = s
        .draft_model
        .clone()
        .or_else(|| s.draft_effort.as_ref().map(|_| effective_default_model(s)));
    if let Some(m) = &label_model {
        let label_text = match &s.draft_effort {
            Some(w) => format!("{m} \u{00b7} {}", settings_page::effort_wire_label(w)),
            None => m.clone(),
        };
        composer = composer.child(
            el().key("composer-model-label")
                .role("button")
                .label(label_text.clone())
                .h(28.0)
                .px(8.0)
                .center()
                .radius(14.0)
                .hover_fill(c(SURFACE2))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .preserve_focus_on_press(true)
                .min_w(0.0)
                .max_w(220.0)
                // Toggle (not open-only): the panel's outside-press
                // observer exempts this label band, so pressing the
                // label while `/models` is open closes it here instead
                // of close-then-reopen; while `/usage` is open this
                // opens `/models` (`open_panel` closes usage).
                .on_press(|st: &mut State| {
                    if st.expanded.contains(MODELS_PANEL_KEY) {
                        close_panels(st);
                    } else {
                        open_panel(st, MODELS_PANEL_KEY);
                    }
                })
                .shrink()
                .child(
                    text(label_text)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        );
    }
    let mut composer = composer.child(slot);
    if composer_focused {
        let mut ring = el()
            .key("composer-ring")
            .pin(Some(-2.0), Some(-2.0), Some(-2.0), Some(-2.0))
            .radius(30.0)
            .border(1.5, c(TEXT));
        if !reduced_motion {
            ring = ring
                .transition(Transition::opacity().springs(motion::pair::SNAP))
                .enter_in_instant();
        }
        composer = composer.child(ring);
    }
    if s.page == Page::Chat {
        let mut zone = col()
            .key("composer-zone")
            .w_full()
            .px(24.0)
            .pb(16.0)
            .pt(8.0);
        if let Some(panel) = models_panel(s, win_h).or_else(|| usage_panel(s, win_h)) {
            zone = zone
                .child(panel)
                .child(el().key("composer-popup-gap").h(8.0));
        } else if let Some(pop) = composer_popup(s) {
            zone = zone.child(pop).child(el().key("composer-popup-gap").h(8.0));
        }
        zone = zone.child(
            row()
                .key("composer-centre")
                .w_full()
                .center()
                .child(composer),
        );
        main = main.child(zone);
    }

    // Root: sidebar | divider | main | divider | docked rail (when open).
    // The rail is an in-flow third column (300px), never an overlay: Chat
    // transcript/composer narrow into the middle column and stay usable,
    // the centre pill re-centres within that column, and the Jobs table
    // squeezes beside it — its Actions are narrowed to, never covered.
    // Closed, the row is exactly sidebar | divider | main as before.
    let mut root = row()
        .key("root")
        .w_full()
        .h_full()
        .on_key_preview(root_preview_key)
        .fill(c(APP_BG))
        .child(side)
        .child(el().key("divider").w(1.0).h_full().fill(c(BORDER)))
        .child(main);
    if s.jobs.rail_open && matches!(s.page, Page::Chat | Page::Jobs) {
        root = root
            .child(
                el().key("jobs-rail-divider")
                    .w(1.0)
                    .h_full()
                    .fill(c(BORDER))
                    .shrink(),
            )
            .child(jobs_page::rail_panel(s));
    }
    if s.wot_admin.open {
        root = root.child(
            el().key("modal-overlay")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .w_full()
                .h_full()
                .fill(c("#000000b3"))
                .center()
                .child(wot_admin::modal_view(s)),
        );
    }
    root
}

/// UI-overflow proof frames (docs/built-ui-wave-a/): a finished message
/// with a fenced long line, nested/ordered list and a quote — plus, for
/// the stream scene, a still-streaming reply carrying a 300-char token.
/// `stream` leaves that last item as the active streaming turn.
fn overflow_md_scene(s: &mut State, stream: bool) {
    s.sel = Sel::Session("demo-launch".into());
    let Some(ses) = s.session_mut("demo-launch") else {
        return;
    };
    ses.approvals.clear();
    ses.secrets.clear();
    ses.queue.clear();
    let code_line = format!(
        "DEPLOY_PATH=/very/long/{} ./deploy.sh --region eu-west-1 --confirm-production",
        "segment/".repeat(30)
    );
    let finished = format!(
        "Run this exactly:\n\n```sh\n    {code_line}\n./ok.sh\n```\n\n- top level item with enough words to wrap onto a second line please\n  - second level item also wrapping for a while here now\n1. first ordered item\n2. second ordered item\n\n> Quoted wisdom with enough words to wrap onto a second line in the quote please"
    );
    ses.items = vec![Item::Assistant {
        scan: scan_of(&finished),
        key: "msg/overflow-finished".into(),
        turn: "overflow-finished".into(),
        text: finished,
        worked_s: Some(9),
    }];
    if stream {
        let txt = format!(
            "Live plain text https://example.com/{} and {} tail words here",
            "a".repeat(300),
            "word ".repeat(40)
        );
        ses.items.push(Item::Assistant {
            scan: scan_of(&txt),
            key: "msg/overflow-stream".into(),
            turn: "overflow-stream".into(),
            text: txt,
            worked_s: None,
        });
        ses.streaming_turn = Some("overflow-stream".into());
        ses.status = "running".into();
    } else {
        ses.streaming_turn = None;
        ses.status = "idle".into();
    }
    ses.rebuild_item_index();
}

fn main() {
    rune::set_app_id("dev.sheys.wot.desktop");
    rune::App::new(AppSpec::<State> {
        scenes: &[
            ("launch", |_s: &mut State| {}),
            ("thinking", |s: &mut State| {
                if let Some(x) = s.cur_mut() {
                    x.approvals.clear();
                    x.status = "running".into();
                }
            }),
            ("editing", |s: &mut State| {
                begin_edit(s, "msg/t2");
            }),
            ("approval", |_s: &mut State| {}),
            // Expressive blob proofs (docs/built8/expr-*.png): one wot per
            // activity in the sidebar; the chat's latest face acts too.
            ("expressions", |s: &mut State| expressions_scene(s, None)),
            ("expressions-writing", |s: &mut State| {
                expressions_scene(s, None);
                if let Some(x) = s.cur_mut() {
                    x.streaming_turn = Some("t5".into());
                }
            }),
            ("expressions-memory", |s: &mut State| {
                expressions_scene(
                    s,
                    Some("memory {\"action\":\"recall\",\"query\":\"launch\"}"),
                )
            }),
            // Per-activity blob proofs (docs/built-anim/blob-*.png): the
            // chat's latest face runs one tool kind; the sidebar shows the
            // other kinds side by side (set 0 or set 1).
            ("blob-thinking", |s: &mut State| {
                expressions_scene_set(s, None, 1)
            }),
            ("blob-replying", |s: &mut State| {
                expressions_scene_set(s, None, 1);
                if let Some(x) = s.cur_mut() {
                    x.streaming_turn = Some("t5".into());
                }
            }),
            ("blob-bash", |s: &mut State| {
                expressions_scene_set(s, Some("bash {\"command\":\"make test\"}"), 1)
            }),
            ("blob-memory", |s: &mut State| {
                expressions_scene_set(
                    s,
                    Some("memory {\"action\":\"recall\",\"query\":\"launch\"}"),
                    0,
                )
            }),
            ("blob-edit", |s: &mut State| {
                expressions_scene_set(s, Some("edit {\"path\":\"launch.md\"}"), 1)
            }),
            ("blob-read", |s: &mut State| {
                expressions_scene_set(s, Some("grep {\"pattern\":\"launch\"}"), 1)
            }),
            ("blob-skill", |s: &mut State| {
                expressions_scene_set(s, Some("skill {\"action\":\"load\"}"), 1)
            }),
            ("blob-http", |s: &mut State| {
                expressions_scene_set(s, Some("http {\"url\":\"https://x.dev\"}"), 0)
            }),
            // Web search vs http (docs/built-blob-websearch/): the
            // chat face runs `websearch`; sidebar set 1 keeps data-bot
            // on http's globe for contrast.
            ("blob-websearch", |s: &mut State| {
                expressions_scene_set(s, Some("websearch {\"query\":\"rust gui\"}"), 1)
            }),
            ("blob-mcp", |s: &mut State| {
                expressions_scene_set(s, Some("mcp__github__list_issues {}"), 0)
            }),
            ("blob-delegate", |s: &mut State| {
                expressions_scene_set(s, Some("delegate {\"task\":\"draft\"}"), 0)
            }),
            ("blob-secret", |s: &mut State| {
                expressions_scene_set(s, Some("secret {\"name\":\"MAIL_KEY\"}"), 0)
            }),
            ("blob-idle", |s: &mut State| {
                if let Some(x) = s.cur_mut() {
                    x.approvals.clear();
                    x.status = "idle".into();
                }
            }),
            // Long transcript stuck to the bottom: proves the top fade
            // under the header/pill (docs/built8/top-fade.png).
            ("long", |s: &mut State| {
                s.sel = Sel::Session("demo-chat-1".into());
                if let Some(x) = s.cur_mut() {
                    for i in 0..20 {
                        x.items.push(Item::Assistant {
                            scan: AssistantScan::default(),
                            key: format!("msg/long-{i}"),
                            turn: format!("long-{i}"),
                            text: "Here is a longer update so the transcript runs past the \
                                   viewport and older replies scroll up under the header."
                                .into(),
                            worked_s: None,
                        });
                    }
                }
            }),
            // Overflow proofs (docs/built-ui-wave-a/): fenced long line,
            // nested/ordered list, quote; the stream scene adds a live
            // reply carrying a 300-char token.
            ("overflow-code", |s: &mut State| overflow_md_scene(s, false)),
            ("overflow-stream", |s: &mut State| {
                overflow_md_scene(s, true)
            }),
            // Finished latest run: latest face + quiet action row.
            ("actions", |s: &mut State| {
                s.sel = Sel::Session("demo-chat-1".into());
            }),
            // Composer with a mention pill prefilled (avatar chip proof).
            ("composer-chip", |s: &mut State| {
                s.draft.replace_text("");
                s.draft.undo_group(|e| {
                    e.replace_with_pill(0..0, "data-bot", &prettify("data-bot"));
                    e.insert(" hello");
                });
                s.draft.focused = true;
            }),
            ("paused", |s: &mut State| {
                if let Some(x) = s.cur_mut() {
                    x.approvals.clear();
                    x.status = "paused".into();
                    x.paused_reason = Some("stuck detector: 4 identical tool calls".into());
                }
            }),
            // Queued messages mid-turn (docs/built-queue/queue.png): two
            // compact icon rows above the composer, the second long
            // enough to ellipsise inside its row.
            ("queue-ui", |s: &mut State| {
                s.sel = Sel::Session("demo-launch".into());
                if let Some(x) = s.cur_mut() {
                    x.approvals.clear();
                    x.status = "running".into();
                    x.queue = vec![
                        QueuedMsg {
                            id: "q1".into(),
                            text: "thank you".into(),
                        },
                        QueuedMsg {
                            id: "q2".into(),
                            text: "also ping @Social Bot when the replies slow down, \
                                   and add the exact counts from the thread to the \
                                   launch note so the morning summary has the real \
                                   numbers in it"
                                .into(),
                        },
                    ];
                }
            }),
            ("settings", |s: &mut State| s.page = Page::Settings),
            // Danger-zone proof frame (docs/built-wipe/settings-danger.png):
            // General tab, confirm panel open with the word typed (armed).
            // last_page bookkeeping stops poll's on-open reset from closing it.
            ("settings-danger", |s: &mut State| {
                s.page = Page::Settings;
                s.settings.wipe_open = true;
                s.settings.wipe_text = TextEdit::new("DELETE");
                s.last_page = Page::Settings;
                s.last_page_bot = s.display_bot();
            }),
            ("memory", |s: &mut State| s.page = Page::Memory),
            // Memory variant M3 (master-detail) proof frames
            // (docs/built-memory/m3-*.png): main = first fact selected,
            // selected = Preference fact #11 selected with detail actions.
            ("memory-v3-main", |s: &mut State| memory_v3_scene(s, None)),
            ("memory-v3-selected", |s: &mut State| {
                memory_v3_scene(s, Some(11))
            }),
            ("skills", |s: &mut State| s.page = Page::Skills),
            ("mcp", |s: &mut State| s.page = Page::Mcp),
            ("jobs", |s: &mut State| s.page = Page::Jobs),
            // Jobs winner (docked rail): rail preset open at each drill
            // level over the demo Chat column / Jobs table.
            ("jobs-win-chat", |s: &mut State| {
                s.page = Page::Chat;
                jobs_page::show_rail_scene(s, 1, None, None);
            }),
            ("jobs-win-runs", |s: &mut State| {
                s.page = Page::Chat;
                jobs_page::show_rail_scene(s, 2, Some("j1"), None);
            }),
            ("jobs-win-agent", |s: &mut State| {
                s.page = Page::Chat;
                jobs_page::show_rail_scene(s, 3, Some("j1"), Some("r3"));
            }),
            ("jobs-win-script", |s: &mut State| {
                s.page = Page::Chat;
                jobs_page::show_rail_scene(s, 3, Some("j2"), Some("r2"));
            }),
            ("jobs-win-jobs", |s: &mut State| {
                s.page = Page::Jobs;
                jobs_page::show_rail_scene(s, 1, None, None);
            }),
            ("secrets", |s: &mut State| s.page = Page::Secrets),
            ("persona", |s: &mut State| {
                wot_admin::open_edit(s, "launch-bot")
            }),
            // Header overflow menu open over the launch transcript
            // (docs/built8/overflow-popup.png): pinned popup proof.
            ("overflow-popup", |s: &mut State| {
                s.sel = Sel::Session("demo-launch".into());
                s.expanded.insert(HEADER_MENU_KEY.into());
            }),
            // Profile popup open above the footer profile row
            // (docs/built-settings-relocation/): Settings inside it.
            ("profile-menu", |s: &mut State| {
                s.expanded.insert(PROFILE_MENU_KEY.into());
            }),
        ],
        setup: Some(setup),
        poll: Some(poll),
        min_size: Some((900.0, 600.0)),
        ..AppSpec::new("wot", (1280.0, 800.0), init, view)
    })
    .chrome(rune::Chrome {
        full_size_content: true,
        traffic_lights: Some((18.0, 16.0)),
        drag_regions: true,
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn rt() -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(demo_state(), view, (1280.0, 800.0), env);
        r.poll = Some(poll);
        r
    }

    #[test]
    fn switching_bots_selects_their_conversation() {
        let mut r = rt();
        r.frame(0.0);
        let (x, y) = r.find("botrow/data-bot").expect("data bot row");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        // Data Bot has no main session in the seed: draft mode, picked for next chat.
        assert_eq!(r.state.draft_bot, "data-bot");
        assert!(matches!(r.state.sel, Sel::Draft));
    }

    #[test]
    fn demo_send_appends_and_replies() {
        let mut r = rt();
        r.frame(0.0);
        r.state.draft = TextEdit::new("what did reviewers say?");
        // Drive the same path the composer submit takes.
        let mut st = std::mem::replace(&mut r.state, demo_state());
        let mut tx = Tx::default();
        send_current(&mut st, &mut tx);
        r.state = st;
        assert!(r.state.draft.text.is_empty());
        let ses = r.state.cur().expect("session");
        assert!(matches!(ses.items.last(), Some(Item::User { .. })));
        assert_eq!(ses.status, "running");
        // Poll past the demo deadline: an assistant reply lands, status idles.
        let deadline = r
            .state
            .demo_reply
            .as_ref()
            .map(|(at, _)| *at)
            .expect("reply scheduled");
        let changed = poll(&mut r.state, deadline + 0.1, &mut tx);
        assert!(changed);
        let ses = r.state.cur().expect("session");
        assert!(matches!(ses.items.last(), Some(Item::Assistant { .. })));
        assert_eq!(ses.status, "idle");
    }

    #[test]
    fn pill_non_primary_hover_is_not_white() {
        // Regression ("Dream now" bug): a dark non-primary pill hovered
        // to #ffffff while its near-white TEXT label stayed — invisible.
        // Primary keeps the white hover (near-black label); non-primary
        // hovers one surface step up on SURFACE2 with the TEXT label.
        assert_eq!(pill_hover_fill(true), "#ffffff");
        assert_eq!(pill_hover_fill(false), SURFACE2);
        assert_ne!(pill_hover_fill(false), "#ffffff");
    }

    #[test]
    fn folds_models_reply_into_state() {
        use serde_json::json;
        let mut s = demo_state();
        assert!(s.models.is_empty());
        assert!(apply_message(
            &mut s,
            &json!({ "type": "models", "models": [
                "kimi-k3",
                { "id": "glm-5.4", "efforts": ["low", "high", "max"], "reasoning": true, "context": 200000 },
                { "name": "deepseek-v4.1-flash" },
                { "id": "deepseek-v4-pro", "efforts": ["high", "max"], "reasoning": true, "context": 1000000 },
                42, {}
            ] }),
        ));
        let ids: Vec<&str> = s.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "kimi-k3",
                "glm-5.4",
                "deepseek-v4.1-flash",
                "deepseek-v4-pro"
            ]
        );
        // Efforts/context captured from objects; strings tolerated bare.
        let glm = s.models.iter().find(|m| m.id == "glm-5.4").unwrap();
        assert_eq!(glm.efforts, ["low", "high", "max"]);
        assert!(glm.reasoning);
        assert_eq!(glm.context, Some(200_000));
        let kimi = s.models.iter().find(|m| m.id == "kimi-k3").unwrap();
        assert!(kimi.efforts.is_empty() && !kimi.reasoning && kimi.context.is_none());
        let pro = s.models.iter().find(|m| m.id == "deepseek-v4-pro").unwrap();
        assert_eq!(pro.efforts, ["high", "max"]);
        assert_eq!(pro.context, Some(1_000_000));
        // A non-empty reply counts as requested (no re-ask); an empty one
        // clears the flag so the next open retries.
        assert!(s.models_requested);
        assert!(apply_message(
            &mut s,
            &json!({ "type": "models", "models": [] })
        ));
        assert!(s.models.is_empty());
        assert!(!s.models_requested);
    }

    #[test]
    fn request_models_is_lazy_and_once_per_run() {
        let mut s = demo_state();
        // Offline/demo: no writer, send fails, flag clears for a next retry.
        request_models(&mut s);
        assert!(!s.models_requested);
        // With a list in hand it never re-asks.
        s.models.push(ModelEntry {
            id: "kimi-k3".into(),
            ..Default::default()
        });
        request_models(&mut s);
        assert!(!s.models_requested);
        let seq_after_first = s.req_seq;
        assert_eq!(seq_after_first, 1, "one failed send attempt happened");
        request_models(&mut s);
        assert_eq!(
            s.req_seq, seq_after_first,
            "no re-ask while the list is in hand"
        );
    }

    #[test]
    fn confirm_wipe_sends_once_and_its_ack_resets_local_state() {
        use std::io::{BufRead, BufReader};
        use std::os::unix::net::UnixStream;
        let mut s = demo_state();
        assert!(!s.sessions.is_empty(), "demo seed has sessions to clear");
        let (mine, peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        *s.writer.lock().unwrap() = Some(mine);
        s.settings.wipe_open = true;
        s.settings.wipe_text = TextEdit::new("DELETE");
        s.page = Page::Settings;
        settings_page::confirm_wipe(&mut s);
        assert!(s.settings.wipe_busy, "confirm marks the wipe in flight");
        assert_eq!(s.pending.len(), 1);
        let req_id = s.pending.keys().next().unwrap().clone();
        assert_eq!(s.pending[&req_id].0, "wipe_all");

        // Exactly one wire line, carrying the wipe op under our req_id.
        let mut reader = BufReader::new(peer);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let sent: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(sent["op"]["type"], "wipe_all_data", "{sent}");
        assert_eq!(sent["req_id"], req_id, "{sent}");

        // A second press while busy sends nothing more.
        let seq = s.req_seq;
        settings_page::confirm_wipe(&mut s);
        assert_eq!(s.req_seq, seq, "busy confirm must not resend");
        reader
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(150)))
            .unwrap();
        let mut extra = String::new();
        assert!(
            matches!(reader.read_line(&mut extra), Ok(0) | Err(_)),
            "no second send: {extra:?}"
        );

        // The ack folds into a fresh default-wot chat home.
        assert!(apply_message(
            &mut s,
            &serde_json::json!({ "type": "ack", "req_id": req_id })
        ));
        assert!(s.sessions.is_empty(), "sessions cleared");
        assert!(matches!(s.sel, Sel::Draft));
        assert_eq!(s.page, Page::Chat);
        assert_eq!(s.bots.len(), 1);
        assert_eq!(s.bots[0].id, "default");
        assert!(s.bots[0].is_default);
        assert_eq!(s.selected_bot, "default");
        assert_eq!(s.draft_bot, "default");
        assert!(!s.settings.wipe_busy && !s.settings.wipe_open);
        assert_eq!(s.settings.wipe_text.text, "");
        assert!(
            s.error_note.contains("Everything deleted. Fresh start."),
            "{}",
            s.error_note
        );
        assert!(s.pending.is_empty(), "wipe tracking consumed");
    }

    #[test]
    fn wipe_error_reply_unbusies_the_danger_zone() {
        let mut s = demo_state();
        s.pending
            .insert("rq1".into(), ("wipe_all".to_string(), String::new()));
        s.settings.wipe_busy = true;
        s.settings.wipe_open = true;
        assert!(apply_message(
            &mut s,
            &serde_json::json!({ "type": "error", "req_id": "rq1", "code": "internal", "message": "disk error" })
        ));
        assert!(!s.settings.wipe_busy, "a failed wipe must not stick busy");
        assert!(
            s.settings.status.contains("disk error"),
            "footer status: {}",
            s.settings.status
        );
        assert!(s.settings.status_error);
        assert!(s.pending.is_empty());
    }

    #[test]
    fn settings_general_renders_the_danger_zone_with_its_scope_copy() {
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            s.page = Page::Settings;
            s.expanded.retain(|k| !k.starts_with("settings-rail/sel/"));
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.find("settings-danger-zone").is_some(),
            "danger card renders on General"
        );
        let title = element_text(&r, "settings-danger-title").unwrap_or_default();
        assert!(title.contains("Debug: delete everything"), "title: {title}");
        // The scope copy renders as wrapping rich text (no plain `.text`
        // for the harness to read); its wording is pinned by the pure
        // `wipe_copy_states_the_full_scope_and_what_is_kept` test, so here
        // presence of both lines is the render assertion.
        assert!(
            r.find("settings-danger-deleted").is_some(),
            "deleted-scope copy renders"
        );
        assert!(
            r.find("settings-danger-kept").is_some(),
            "kept-scope copy renders"
        );
        assert!(
            settings_page::WIPE_DELETED_COPY.contains("vault secret")
                && settings_page::WIPE_KEPT_COPY.contains("sign-in"),
            "scope constants wired into the card"
        );
        assert!(
            r.find("settings-wipe-open").is_some(),
            "opener button present while the panel is closed"
        );
        assert!(
            r.find("settings-wipe-confirm").is_none(),
            "no confirm button before the panel opens"
        );

        // Opening the panel reveals the typed-confirm field and both
        // actions (the confirm enable gate itself is unit-tested via
        // `wipe_confirm_ready` / `confirm_wipe`).
        r.update(|s, _| {
            s.settings.wipe_open = true;
        });
        for _ in 0..5 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("settings-wipe-text").is_some(), "confirm field");
        assert!(r.find("settings-wipe-confirm").is_some(), "confirm button");
        assert!(r.find("settings-wipe-cancel").is_some(), "cancel button");
        assert!(
            r.find("settings-wipe-explain").is_some(),
            "destructive explanation renders"
        );
    }

    #[test]
    fn longest_effort_ladder_fits_basics_card() {
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        fn entry(id: &str, efforts: &[&str]) -> ModelEntry {
            ModelEntry {
                id: id.to_string(),
                efforts: efforts.iter().map(|s| s.to_string()).collect(),
                reasoning: true,
                context: Some(1_000_000),
                has_metadata: true,
            }
        }
        let mut r = rt();
        r.frame(0.0);
        // Longest ladder (gpt-6-luna shape: Auto + 6 levels) on Basics:
        // the control must render as the dropdown pill and fit the card.
        // Enter Settings first and let its on-open load settle, then set
        // the fields (the load would otherwise overwrite them from disk).
        r.update(|s, _| {
            s.page = Page::Settings;
            s.expanded.retain(|k| !k.starts_with("settings-rail/sel/"));
            s.expanded.insert("settings-rail/sel/Basics".to_string());
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        r.update(|s, _| {
            s.models = vec![entry(
                "gpt-6-luna",
                &["none", "low", "medium", "high", "xhigh", "max"],
            )];
            s.settings.default_model.text = "gpt-6-luna".to_string();
            s.settings.default_effort = Some("max".to_string());
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.find("settings-val-effort").is_some(),
            "long ladder uses the dropdown pill"
        );
        let card = rect_of(&r, "settings-basics-block");
        let pill = rect_of(&r, "settings-val-effort");
        assert!(
            pill[0] >= card[0] - 0.5 && pill[0] + pill[2] <= card[0] + card[2] + 0.5,
            "effort pill {pill:?} fits basics card {card:?}"
        );
        // Short ladder (DeepSeek Flash: Auto + low/high/max) renders as
        // segments and also fits inside the card.
        r.update(|s, _| {
            s.models = vec![entry("deepseek-v4.1-flash", &["low", "high", "max"])];
            s.settings.default_model.text = "deepseek-v4.1-flash".to_string();
            s.settings.default_effort = Some("high".to_string());
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.find("settings-val-effort").is_none(),
            "short ladder is segments"
        );
        let card = rect_of(&r, "settings-basics-block");
        let track = rect_of(&r, "settings/effort");
        assert!(
            track[0] >= card[0] - 0.5 && track[0] + track[2] <= card[0] + card[2] + 0.5,
            "effort segments {track:?} fit basics card {card:?}"
        );
    }

    #[test]
    fn general_section_renders_editable_default_model_and_wot() {
        // Regression ("Settings > General: I cannot change the default
        // model or the default wot"): General used to render plain-text
        // values only. It must render the same enabled dropdown pills
        // as Basics — model pick is Save-gated and resets an effort the
        // new model doesn't offer; wot pill opens its menu.
        fn entry(id: &str, efforts: &[&str]) -> ModelEntry {
            ModelEntry {
                id: id.to_string(),
                efforts: efforts.iter().map(|s| s.to_string()).collect(),
                reasoning: true,
                context: Some(1_000_000),
                has_metadata: true,
            }
        }
        fn settle(r: &mut Runtime<State>) {
            for _ in 0..30 {
                r.frame(1.0 / 60.0);
            }
        }
        fn tap(r: &mut Runtime<State>, key: &str) {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} present"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
            r.frame(1.0 / 60.0);
        }
        let mut r = rt();
        r.frame(0.0);
        // Enter Settings on Basics first, let the on-open load settle,
        // then set the fields (the load would overwrite them from disk).
        r.update(|s, _| {
            s.page = Page::Settings;
            s.expanded.retain(|k| !k.starts_with("settings-rail/sel/"));
            s.expanded.insert("settings-rail/sel/Basics".to_string());
        });
        settle(&mut r);
        r.update(|s, _| {
            s.models = vec![
                entry("deepseek-v4.1-flash", &["low", "high", "max"]),
                entry("kimi-k3", &[]),
            ];
            s.settings.default_model.text = "kimi-k3".to_string();
            s.settings.default_effort = Some("medium".to_string());
        });
        settle(&mut r);
        // Switch rail to General (also fires request_models there).
        tap(&mut r, "settings-rail-general");
        settle(&mut r);
        assert!(
            r.find("settings-val-model").is_some(),
            "General renders the model pill"
        );
        assert!(
            r.find("settings-val-wot").is_some(),
            "General renders the wot pill"
        );
        // Enabled model pill: tapping opens its menu (current model
        // first, Flash second).
        tap(&mut r, "settings-val-model");
        settle(&mut r);
        assert!(
            r.find("settings-model-menu/opt-1").is_some(),
            "model menu opens on General"
        );
        tap(&mut r, "settings-model-menu/opt-1");
        settle(&mut r);
        assert_eq!(
            r.state.settings.default_model.text, "deepseek-v4.1-flash",
            "picking on General sets the (unsaved) default model"
        );
        assert_eq!(
            r.state.settings.default_effort, None,
            "medium resets to Auto for DeepSeek Flash"
        );
        // Enabled wot pill: tapping opens its menu.
        tap(&mut r, "settings-val-wot");
        settle(&mut r);
        assert!(
            r.find("settings-wot-menu/opt-0").is_some(),
            "wot menu opens on General"
        );
    }

    #[test]
    fn open_settings_dropdown_pushes_following_fields_down_no_overlap() {
        // Regression (screenshot reports on the Web-search and
        // Default-wot dropdowns): the open menu floated absolutely
        // over the fields below it and later siblings painted over
        // the menu, so labels/inputs showed through the options.
        // The menu is in-flow now: it sits 4px under the pill and
        // the next field (Search secret input) starts below it.
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        fn settle(r: &mut Runtime<State>) {
            for _ in 0..30 {
                r.frame(1.0 / 60.0);
            }
        }
        fn tap(r: &mut Runtime<State>, key: &str) {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} present"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
            r.frame(1.0 / 60.0);
        }
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            s.page = Page::Settings;
            s.expanded.retain(|k| !k.starts_with("settings-rail/sel/"));
            s.expanded.insert("settings-rail/sel/Basics".to_string());
        });
        settle(&mut r);
        tap(&mut r, "settings-val-web-search");
        settle(&mut r);
        let pill = rect_of(&r, "settings-val-web-search");
        let menu = rect_of(&r, "settings-web-search-menu");
        let secret = rect_of(&r, "settings-web-search-secret-input");
        assert!(
            (menu[1] - (pill[1] + pill[3]) - 4.0).abs() < 2.0,
            "menu 4px under the pill: pill {pill:?} menu {menu:?}"
        );
        assert!(
            secret[1] >= menu[1] + menu[3] - 1.0,
            "following field starts below the open menu (no overlap): \
             secret {secret:?} menu {menu:?}"
        );
        // Closing the dropdown returns the field to its place under
        // the pill (menu height released).
        tap(&mut r, "settings-val-web-search");
        settle(&mut r);
        assert!(r.find("settings-web-search-menu").is_none(), "menu closed");
        let secret_closed = rect_of(&r, "settings-web-search-secret-input");
        assert!(
            secret_closed[1] < secret[1] - 20.0,
            "closed menu releases its height: {secret_closed:?} vs open {secret:?}"
        );
    }

    #[test]
    fn rail_selection_pill_flies_behind_basics_label() {
        // Regression ("Basic text disappears"): the rail sel-pill's matched
        // flight lifted above the whole window, painting over the Basics
        // icon+label for ~1s. `matched_in_place` keeps the flight in the
        // destination's paint order, behind the label row painted after it.
        use rune::render::{KIND_GLYPH, KIND_RECT};
        fn basics_label_rect(r: &Runtime<State>) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| {
                    !e.exiting
                        && e.text.as_deref() == Some("Basics")
                        && e.path.contains("settings-rail-basics")
                })
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("Basics rail label present"))
        }
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        let mut r = rt();
        r.frame(0.0);
        // Open Settings on General (no rail/sel entry -> General default)
        // and let the on-open load settle.
        r.update(|s, _| {
            s.page = Page::Settings;
            s.expanded.retain(|k| !k.starts_with("settings-rail/sel/"));
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        // (a) The Basics label is in the tree before the click.
        let _ = basics_label_rect(&r);
        let basics_item = rect_of(&r, "settings-rail-basics");
        let (x, y) = r
            .find("settings-rail-basics")
            .expect("basics rail pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        // One step into the flight.
        r.frame(1.0 / 60.0);
        // (a) ... and still present mid-flight.
        let label = basics_label_rect(&r);
        // The destination pill's presented rect is still en route (not
        // landed on Basics), so the instance below is the flying pill,
        // not the static hover rect already sitting at the destination.
        let pill = r
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("sel-pill")
                    && e.path.ends_with("settings-rail-basics/sel-pill")
            })
            .unwrap_or_else(|| panic!("rail sel-pill present mid-flight"))
            .rect;
        assert!(
            pill[1] < basics_item[1] - 1.0,
            "pill still flying toward Basics: pill {pill:?} basics item {basics_item:?}"
        );
        // (b) Instance render order: the flying BUBBLE_BOT rect emits
        // before the first Basics glyph. Instances are device px.
        let scale = r.env.scale;
        let want = 0x2a as f32 / 255.0; // BUBBLE_BOT #2a2a2a
        let pill_idx = r
            .instances
            .iter()
            .position(|q| {
                if q.params[1] != KIND_RECT {
                    return false;
                }
                let a = q.fill[3].max(1e-4);
                (q.fill[0] / a - want).abs() < 0.05
                    && (q.fill[1] / a - want).abs() < 0.05
                    && (q.fill[2] / a - want).abs() < 0.05
                    && (q.rect[0] - pill[0] * scale).abs() < 2.0
                    && (q.rect[1] - pill[1] * scale).abs() < 2.0
                    && (q.rect[2] - pill[2] * scale).abs() < 2.0
                    && (q.rect[3] - pill[3] * scale).abs() < 2.0
            })
            .unwrap_or_else(|| panic!("flying pill rect emitted at presented {pill:?}"));
        let glyph_idx = r
            .instances
            .iter()
            .position(|q| {
                q.params[1] == KIND_GLYPH
                    && q.rect[0] < (label[0] + label[2]) * scale
                    && q.rect[0] + q.rect[2] > label[0] * scale
                    && q.rect[1] < (label[1] + label[3]) * scale
                    && q.rect[1] + q.rect[3] > label[1] * scale
            })
            .expect("Basics glyphs emitted mid-flight");
        assert!(
            pill_idx < glyph_idx,
            "in-place pill ({pill_idx}) must emit before Basics glyphs ({glyph_idx})"
        );
    }

    #[test]
    fn folds_real_protocol_snapshot_and_deltas() {
        use serde_json::json;
        let mut s = demo_state();
        let inbox = s.inbox.clone();
        let msgs = vec![
            json!({ "type": "_daemon", "state": "connected", "version": "test" }),
            json!({ "type": "bots", "req_id": "r1", "bots": [
                { "id": "default", "model_role_default": "main", "agents_md": "", "skill_count": 0, "is_default": true }
            ]}),
            json!({ "type": "sessions", "req_id": "r2", "sessions": [
                { "id": "s1", "bot": "default", "status": "idle", "workspace": null, "updated_at_ms": 1 }
            ]}),
            json!({ "type": "snapshot", "seq": 5, "session": {
                "id": "s1", "bot": "default", "status": "running",
                "messages": [
                    { "turn": "t1", "role": "user", "text": "hi" },
                    { "turn": "t1", "role": "assistant", "text": "hel" }
                ],
                "pending_approvals": [
                    { "id": "a1", "turn": "t1", "call": "c1", "tool": "bash", "summary": "rm -rf /tmp/x" }
                ],
                "spend": { "input_tokens": 0, "output_tokens": 0, "cached_tokens": 0, "cost_micro_usd": 0 },
                "notices": [], "pending_secrets": [], "queue": []
            }}),
            json!({ "type": "delta", "seq": 6, "session": "s1",
                     "event": { "type": "assistant_text_delta", "turn": "t1", "text": "lo" } }),
            json!({ "type": "delta", "seq": 7, "session": "s1",
                     "event": { "type": "approval_resolved", "approval": "a1", "approved": true } }),
        ];
        {
            let mut q = inbox.lock().unwrap();
            for m in msgs {
                q.push_back(m);
            }
        }
        let mut tx = Tx::default();
        assert!(poll(&mut s, 2.0, &mut tx));
        assert!(!s.demo && s.connected);
        assert_eq!(s.bots.len(), 1);
        assert_eq!(s.bots[0].id, "default");
        let ses = s.session("s1").expect("session s1");
        assert!(ses.approvals.is_empty(), "approval resolved by delta");
        assert!(matches!(&ses.items[0], Item::User { text, .. } if text == "hi"));
        assert!(
            matches!(&ses.items[1], Item::Assistant { text, .. } if text == "hello"),
            "streaming delta appended: {:?}",
            ses.items
        );

        // session_created carries a bare id string on the wire.
        s.pending
            .insert("rx".into(), ("start_chat".into(), "default".into()));
        {
            let mut q = s.inbox.lock().unwrap();
            q.push_back(json!({ "type": "session_created", "req_id": "rx", "session": "s2" }));
        }
        assert!(poll(&mut s, 2.5, &mut tx));
        assert_eq!(s.sel, Sel::Session("s2".into()));
        assert!(
            s.subscribed.contains("s2"),
            "subscribes to the created session"
        );
        assert!(
            s.session("").is_none(),
            "no bogus empty-id session from the id string"
        );
    }

    #[test]
    fn relay_prefix_parses_only_anchored_valid_names() {
        assert_eq!(
            parse_relay("From @bob: hello there"),
            Some(("bob".into(), "hello there".into()))
        );
        assert_eq!(
            parse_relay("From @data-bot_2: x"),
            Some(("data-bot_2".into(), "x".into()))
        );
        // Not relays: no prefix, mid-text prefix, bad charset, no space
        // after the colon, empty body, over-long name.
        assert_eq!(parse_relay("hello"), None);
        assert_eq!(parse_relay("hey, From @bob: hi"), None);
        assert_eq!(parse_relay("From @Bob: hi"), None);
        assert_eq!(parse_relay("From @bob:hi"), None);
        assert_eq!(parse_relay("From @bob: "), None);
        assert_eq!(parse_relay(&format!("From @{}: hi", "a".repeat(33))), None);
        // A relay from the session's own bot stays a plain user item.
        assert!(matches!(
            user_item(
                "bob",
                "k".into(),
                "t".into(),
                "From @bob: hi".into(),
                0,
                Vec::new()
            ),
            Item::User { .. }
        ));
        assert!(matches!(
            user_item(
                "default",
                "k".into(),
                "t".into(),
                "From @bob: hi".into(),
                42,
                Vec::new(),
            ),
            Item::Relay { sender, text, ts_ms, .. }
                if sender == "bob" && text == "hi" && ts_ms == 42
        ));
    }

    #[test]
    fn relay_fold_lands_as_relay_item_not_user_bubble() {
        use serde_json::json;
        let mut s = demo_state();
        s.demo = false;
        let inbox = s.inbox.clone();
        {
            let mut q = inbox.lock().unwrap();
            q.push_back(json!({ "type": "delta", "seq": 6, "session": "demo-launch",
                     "event": { "type": "user_message", "turn": "t9", "text": "From @data-bot: numbers are in" } }));
        }
        let mut tx = Tx::default();
        assert!(poll(&mut s, 2.0, &mut tx));
        let ses = s.session("demo-launch").expect("session");
        assert!(matches!(
            ses.items.last(),
            Some(Item::Relay { sender, text, .. }) if sender == "data-bot" && text == "numbers are in"
        ));
    }

    #[test]
    fn message_reacted_delta_badges_the_user_bubble() {
        use serde_json::json;
        let mut r = rt();
        r.frame(0.0);
        // The demo seed's t2 user message carries its ❤️ reaction badge.
        assert!(has_key(&r, "reactions/msg/t2"), "reactions row mounted");
        assert!(has_key(&r, "reaction/msg/t2/0"), "demo ❤️ badge mounted");
        let heart_text = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("reaction/msg/t2/0/text"))
            .and_then(|e| e.text);
        assert_eq!(heart_text.as_deref(), Some("❤️"));
        // A live `message_reacted` delta appends a second badge; a repeat
        // of the same emoji does not.
        let delta = |seq: u64, emoji: &str| {
            json!({ "type": "delta", "seq": seq, "session": "demo-launch",
                     "event": { "type": "message_reacted", "turn": "t2", "emoji": emoji } })
        };
        r.update(|s, _| {
            apply_delta(s, &delta(41, "👍"));
        });
        r.frame(1.0 / 60.0);
        assert!(has_key(&r, "reaction/msg/t2/1"), "👍 badge mounted");
        r.update(|s, _| {
            apply_delta(s, &delta(42, "👍"));
        });
        r.frame(1.0 / 60.0);
        assert!(
            !has_key(&r, "reaction/msg/t2/2"),
            "duplicate 👍 adds no badge"
        );
        r.update(|s, _| {
            apply_delta(s, &delta(43, "🔥"));
        });
        r.frame(1.0 / 60.0);
        assert!(
            has_key(&r, "reaction/msg/t2/2"),
            "distinct 🔥 badge mounted"
        );
    }

    /// Memo identity/version of the element with `key` (F1 harness
    /// proof: same version across frames = subtree reused untouched).
    fn memo_of(r: &Runtime<State>, key: &str) -> Option<(String, u64)> {
        r.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .and_then(|e| e.memo)
    }

    #[test]
    fn transcript_rows_memoized_reuse_across_frames_and_invalidate() {
        use serde_json::json;
        let mut r = rt();
        r.frame(0.0);
        r.frame(1.0 / 60.0);
        let user_key = "urow/msg/t2";
        let v0 = memo_of(&r, user_key).expect("settled user row is memoized");
        assert_eq!(v0.0, user_key, "memo id is the row's root key");
        let arow = memo_of(&r, "arow/msg/t3").expect("settled assistant row is memoized");
        let n0 = r.elements().len();
        // Unchanged state: same versions, same element count.
        r.frame(1.0 / 60.0);
        assert_eq!(memo_of(&r, user_key), Some(v0.clone()), "user row reused");
        assert_eq!(
            memo_of(&r, "arow/msg/t3"),
            Some(arow),
            "assistant row reused"
        );
        assert_eq!(r.elements().len(), n0, "no element churn on a quiet frame");

        // Reaction delta: rev bump invalidates exactly that row.
        r.update(|s, _| {
            assert!(apply_delta(
                s,
                &json!({"type": "delta", "seq": 9101, "session": "demo-launch",
                    "event": {"type": "message_reacted", "turn": "t2", "emoji": "🔥"}})
            ));
        });
        r.frame(1.0 / 60.0);
        let v1 = memo_of(&r, user_key).expect("user row still memoized");
        assert_ne!(v1, v0.clone(), "reaction rebuilds the row");
        assert!(
            has_key(&r, "reaction/msg/t2/1"),
            "new reaction badge mounted"
        );

        // Local text edit: save_edit bumps the row revision.
        let before_edit = memo_of(&r, user_key).expect("user row memoized");
        r.update(|s, _| {
            s.edit_draft = TextEdit::new("edited words here");
            s.editing = Some("msg/t2".into());
            save_edit(s, "demo-launch", "msg/t2");
        });
        r.frame(1.0 / 60.0);
        let after_edit = memo_of(&r, user_key).expect("user row memoized");
        assert_ne!(before_edit, after_edit, "text edit rebuilds the row");
        assert!(
            r.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("edited ")),
            "edited text rendered"
        );

        // Expand toggle: a notice row rebuilds when its detail opens.
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.items.push(Item::Notice {
                    key: "notice/test-expand".into(),
                    kind: "compacted".into(),
                    title: "Context compacted".into(),
                    detail: "hidden detail body".into(),
                });
            }
        });
        r.frame(1.0 / 60.0);
        let nkey = "nrow/notice/test-expand";
        let nv0 = memo_of(&r, nkey).expect("notice row memoized");
        r.update(|s, _| {
            s.expanded.insert("notice/test-expand".into());
        });
        r.frame(1.0 / 60.0);
        let nv1 = memo_of(&r, nkey).expect("notice row memoized");
        assert_ne!(nv0, nv1, "expand toggle rebuilds the row");
        assert!(
            r.elements()
                .iter()
                .any(|e| e.text.as_deref().is_some_and(|t| t.contains("hidden"))),
            "expanded detail rendered"
        );
    }

    #[test]
    fn streaming_row_excluded_from_memo_and_updates_per_token() {
        use serde_json::json;
        let mut r = rt();
        start_running(&mut r);
        r.frame(0.0);
        let delta = |seq: u64, text: &str| {
            json!({"type": "delta", "seq": seq, "session": "demo-launch",
                "event": {"type": "assistant_text_delta", "turn": "live", "text": text}})
        };
        r.update(|s, _| assert!(apply_delta(s, &delta(9201, "hel"))));
        r.frame(1.0 / 60.0);
        assert_eq!(
            memo_of(&r, "arow/msg/live"),
            None,
            "streaming row is not memoized"
        );
        assert!(
            r.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("hel")),
            "first token rendered"
        );
        r.update(|s, _| assert!(apply_delta(s, &delta(9202, "lo"))));
        r.frame(1.0 / 60.0);
        assert_eq!(
            memo_of(&r, "arow/msg/live"),
            None,
            "still streaming, still unmemoized"
        );
        assert!(
            r.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("hello")),
            "second token appended in place"
        );
        r.update(|s, _| {
            assert!(apply_delta(
                s,
                &json!({"type": "delta", "seq": 9203, "session": "demo-launch",
                    "event": {"type": "assistant_message_done", "turn": "live"}})
            ));
        });
        r.frame(1.0 / 60.0);
        assert!(
            memo_of(&r, "arow/msg/live").is_some(),
            "finished row memoizes"
        );
    }

    #[test]
    fn latest_face_wrapper_has_no_loop_avatar_breathes() {
        let r = chat_running(Some("bash {\"command\":\"ls\"}"), false);
        let wrap = r
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("latest-face"))
            .expect("latest-face wrapper mounted");
        assert_eq!(wrap.loop_phase, None, "no duplicate wrapper scale loop");
        assert!(
            r.elements().iter().any(|e| {
                !e.exiting && e.path.contains("latest-face") && e.loop_phase.is_some()
            }),
            "avatar breathe loop covers the face"
        );
        // F4 gate: REFLOW only when nothing is streaming.
        let mut ses = Session::default();
        assert!(stream_reflow_on(Some(&ses)));
        assert!(stream_reflow_on(None));
        ses.streaming_turn = Some("t".into());
        assert!(!stream_reflow_on(Some(&ses)));
    }

    #[test]
    fn tool_phrases_cached_at_fold_equal_derivation() {
        use serde_json::json;
        let mut s = demo_state();
        let cases: Vec<(serde_json::Value, &str, &str)> = vec![
            (
                json!({"path": "/repo/src/main.rs"}),
                "Reading main.rs",
                "Reading main.rs",
            ),
            (json!({"path": "a/b.rs"}), "Updating b.rs", "Editing b.rs"),
        ];
        let mut seq = 9300u64;
        for (i, (args, want_phrase, want_intent)) in cases.iter().enumerate() {
            seq += 1;
            let tool = if i == 0 { "read" } else { "edit" };
            assert!(apply_delta(
                &mut s,
                &json!({"type": "delta", "seq": seq, "session": "demo-launch",
                    "event": {"type": "tool_call_started", "call": format!("cx{i}"),
                        "tool": tool, "args": args}})
            ));
            let ses = s.session("demo-launch").unwrap();
            let item = ses
                .items
                .iter()
                .rev()
                .find_map(|it| match it {
                    Item::Tool {
                        phrase,
                        intent,
                        label,
                        ..
                    } => Some((phrase.clone(), intent.clone(), label.clone())),
                    _ => None,
                })
                .unwrap();
            assert_eq!(
                item.0,
                tool_step_phrase(&item.2),
                "phrase equals derivation"
            );
            assert_eq!(
                item.1,
                tool_intent_phrase(&item.2),
                "intent equals derivation"
            );
            assert_eq!(item.0, *want_phrase);
            assert_eq!(item.1, *want_intent);
        }
        // Bare-string args, command, name and namespaced variants.
        let fold = |s: &mut State, seq: u64, call: &str, tool: &str, args: serde_json::Value| {
            assert!(apply_delta(
                s,
                &json!({"type": "delta", "seq": seq, "session": "demo-launch",
                    "event": {"type": "tool_call_started", "call": call,
                        "tool": tool, "args": args}})
            ));
            let ses = s.session("demo-launch").unwrap();
            ses.items
                .iter()
                .rev()
                .find_map(|it| match it {
                    Item::Tool {
                        phrase,
                        intent,
                        label,
                        ..
                    } if it.key() == format!("tool/{call}") => {
                        Some((phrase.clone(), intent.clone(), label.clone()))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let bare = fold(&mut s, 9310, "cb1", "bash", json!("ls -la"));
        assert_eq!(bare.2, "bash ls -la");
        assert_eq!(bare.0, "Running ls -la");
        let cmd = fold(
            &mut s,
            9311,
            "cb2",
            "bash",
            json!({"command": "git status --porcelain=v2 --branch extra-long-suffix-here"}),
        );
        assert_eq!(cmd.0, tool_step_phrase(&cmd.2));
        assert_eq!(cmd.1, "Checking Git status");
        let named = fold(
            &mut s,
            9312,
            "cb3",
            "delegate",
            json!({"bot": "launch-bot"}),
        );
        assert_eq!(named.0, "Handing off to Launch Bot");
        assert_eq!(named.1, "Handing work to a sub-agent");
        let host = fold(
            &mut s,
            9313,
            "cb4",
            "http",
            json!({"url": "https://example.com/some/path"}),
        );
        assert_eq!(host.0, "Using example.com");
        let mem = fold(
            &mut s,
            9314,
            "cb5",
            "memory",
            json!({"action": "remember", "text": "x"}),
        );
        assert_eq!(mem.0, "Checking memory");
        assert_eq!(mem.1, "Saving to memory");
        let mcp = fold(&mut s, 9315, "cb6", "mcp__github__search_code", json!({}));
        assert_eq!(mcp.0, "Using Github search code");
        let long = fold(
            &mut s,
            9316,
            "cb7",
            "read",
            json!({"path": "/repo/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.rs"}),
        );
        assert_eq!(
            long.0,
            tool_step_phrase(&long.2),
            "truncated filename matches"
        );
        assert!(
            long.0.contains('…'),
            "long filename middle-truncated: {}",
            long.0
        );
    }

    #[test]
    fn tool_cache_precompute_matches_legacy_scans() {
        use serde_json::json;
        let mut s = demo_state();
        {
            let ses = s.session_mut("demo-launch").unwrap();
            ses.items = vec![
                t_user("msg/u1"),
                t_tool("tool/c1", "read {}", Some(true)),
                t_tool("tool/c2", "bash {}", None),
                t_asst("msg/a1", "working"),
                t_tool("tool/c3", "edit {}", None),
                t_tool("tool/c4", "grep {}", Some(false)),
                t_user("msg/u2"),
                t_tool("tool/c5", "websearch {}", None),
            ];
            ses.approvals = vec![Approval {
                id: "ap1".into(),
                call: "tool/c3".into(),
                tool: "edit".into(),
                summary: "Edit a file".into(),
                session_approvable: true,
                session_pattern: None,
                primary: None,
                secondary: None,
            }];
            ses.status = "running".into();
            ses.streaming_turn = None;
        }
        let (want_ranges, want_exec, want_run, want_expr) = {
            let ses = s.session("demo-launch").unwrap();
            let set: HashSet<String> = ses
                .approvals
                .iter()
                .map(|a| a.call.clone())
                .filter(|c| !c.is_empty())
                .collect();
            (
                tool_activity_ranges(window_items(ses), &set),
                executing_tool_index(ses),
                latest_run_start(window_items(ses)).map(|r| window_from(ses) + r),
                session_expr(ses),
            )
        };
        assert_eq!(want_ranges, vec![(1, 3), (5, 6), (7, 8)]);
        assert_eq!(want_exec, Some(7), "oldest unfinished of the latest run");
        ensure_transcript_tool_cache(&mut s);
        let ses = s.session("demo-launch").unwrap();
        let cache = ses.tool_cache.as_ref().expect("cache built");
        let mut got_ranges: Vec<(usize, usize)> = cache.ranges_by_start.values().copied().collect();
        got_ranges.sort();
        assert_eq!(got_ranges, want_ranges, "ranges match legacy derivation");
        assert!(cache.approval_calls.contains("tool/c3"));
        assert_eq!(cache.executing, want_exec);
        assert_eq!(cache.latest_run_abs, want_run);
        assert_eq!(cache.expr, want_expr);
        assert_eq!(
            running_tool_label(ses),
            Some("websearch {}"),
            "cache-aware running label matches scan"
        );
        let gen0 = ses.tool_cache_gen;
        assert!(gen0 > 0, "first build bumps the generation");
        // Fingerprint-gated: an unchanged session is free.
        ensure_transcript_tool_cache(&mut s);
        assert_eq!(
            s.session("demo-launch").unwrap().tool_cache_gen,
            gen0,
            "unchanged fingerprint does not recompute"
        );
        // Finishing the executing tool moves the fingerprint (rev+ok).
        assert!(apply_delta(
            &mut s,
            &json!({"type": "delta", "seq": 9401, "session": "demo-launch",
                "event": {"type": "tool_call_finished", "call": "tool/c5", "ok": true, "output": "done"}})
        ));
        ensure_transcript_tool_cache(&mut s);
        let ses = s.session("demo-launch").unwrap();
        assert_eq!(ses.tool_cache_gen, gen0 + 1, "finish recomputes once");
        assert_eq!(
            ses.tool_cache.as_ref().unwrap().executing,
            executing_tool_index(ses),
            "recomputed executing matches legacy scan"
        );
        assert_eq!(ses.tool_cache.as_ref().unwrap().executing, None);
    }

    #[test]
    fn deduped_and_noop_deltas_report_unchanged() {
        use serde_json::json;
        let mut s = demo_state();
        let d = |seq: u64, ev: serde_json::Value| json!({ "type": "delta", "seq": seq, "session": "demo-launch", "event": ev });
        assert!(apply_delta(
            &mut s,
            &d(
                5,
                json!({"type": "assistant_text_delta", "turn": "live", "text": "hi "})
            )
        ));
        // Replayed seq: deduped, no rebuild.
        assert!(!apply_delta(
            &mut s,
            &d(
                5,
                json!({"type": "assistant_text_delta", "turn": "live", "text": "hi "})
            )
        ));
        // Empty delta for the streaming turn: no-op.
        assert!(!apply_delta(
            &mut s,
            &d(
                6,
                json!({"type": "assistant_text_delta", "turn": "live", "text": ""})
            )
        ));
        assert!(apply_delta(
            &mut s,
            &d(
                7,
                json!({"type": "assistant_text_delta", "turn": "live", "text": "there"})
            )
        ));
        // The appended item's incremental scan stayed in step.
        let ses = s.session("demo-launch").unwrap();
        let (txt, scan) = ses
            .items
            .iter()
            .rev()
            .find_map(|it| match it {
                Item::Assistant { text, scan, .. } => Some((text.clone(), scan.clone())),
                _ => None,
            })
            .unwrap();
        assert_eq!(txt, "hi there");
        assert_eq!(assistant_flags(&txt, &scan), (false, false));
        // `assistant_message_done` flips plain -> markdown exactly once.
        assert!(apply_delta(
            &mut s,
            &d(8, json!({"type": "assistant_message_done", "turn": "live"}))
        ));
        assert!(!apply_delta(
            &mut s,
            &d(9, json!({"type": "assistant_message_done", "turn": "live"}))
        ));
        // Unmatched reaction / tool finish / duplicate reaction: no-ops.
        assert!(!apply_delta(
            &mut s,
            &d(
                10,
                json!({"type": "message_reacted", "turn": "nope", "emoji": "x"})
            )
        ));
        assert!(!apply_delta(
            &mut s,
            &d(
                11,
                json!({"type": "tool_call_finished", "call": "nope", "ok": true, "output": "o"})
            )
        ));
        assert!(!apply_delta(
            &mut s,
            &d(
                12,
                json!({"type": "message_reacted", "turn": "t2", "emoji": "❤️"})
            )
        ));
        assert!(apply_delta(
            &mut s,
            &d(
                13,
                json!({"type": "message_reacted", "turn": "t2", "emoji": "👍"})
            )
        ));
        // Unknown session: no-op.
        let ghost = json!({ "type": "delta", "seq": 1, "session": "ghost",
            "event": {"type": "assistant_text_delta", "turn": "x", "text": "y"} });
        assert!(!apply_delta(&mut s, &ghost));
    }

    #[test]
    fn unchanged_relists_report_unchanged() {
        use serde_json::json;
        let mut s = demo_state();
        let bots: Vec<serde_json::Value> = s
            .bots
            .iter()
            .map(|b| json!({ "id": b.id, "is_default": b.is_default, "agents_md": b.agents_md }))
            .collect();
        let msg = json!({ "type": "bots", "bots": bots });
        assert!(apply_message(&mut s, &msg), "demo seed swaps out once");
        assert!(!apply_message(&mut s, &msg), "identical relist: no rebuild");

        s.sessions.clear();
        let mut ses = Session::default();
        ses.id = "s1".into();
        ses.bot = "launch-bot".into();
        s.sessions.push(ses);
        let smsg = json!({ "type": "sessions", "sessions": [
            { "id": "s1", "bot": "launch-bot", "kind": "chat",
              "title": "T", "status": "idle", "updated_at_ms": 5 }
        ] });
        assert!(
            apply_message(&mut s, &smsg),
            "first fold lands title/status"
        );
        assert!(
            !apply_message(&mut s, &smsg),
            "identical relist: no rebuild"
        );
    }

    #[test]
    fn assistant_scan_incremental_matches_full_scan() {
        // Feed in 3-char chunks: boundaries split tokens/`@mentions`.
        let feed_chunked = |text: &str| {
            let mut scan = AssistantScan::default();
            let mut start = 0usize;
            let mut n = 0usize;
            for (i, _) in text.char_indices() {
                if i > start && n == 3 {
                    scan.feed(&text[start..i]);
                    start = i;
                    n = 0;
                }
                n += 1;
            }
            scan.feed(&text[start..]);
            scan
        };
        let long29 = "a".repeat(29);
        let long28 = "a".repeat(28);
        for text in [
            "ordinary words only here".to_string(),
            "ping @data-bot please".into(),
            "@@ double at".into(),
            "@!!? still not a name".into(),
            "@!!!x now a name".into(),
            format!("short {long28} exactly28"),
            format!("short {long29} over"),
            format!("{} tail @{}", "w".repeat(40), "x".repeat(40)),
            "multi\nline\t@tabbed words".into(),
        ] {
            let scan = feed_chunked(&text);
            assert_eq!(scan.len, text.len(), "{text:?}");
            assert_eq!(
                assistant_flags(&text, &scan),
                (has_long_token(&text), has_mention_token(&text)),
                "{text:?}"
            );
        }
        // Boundary-spanning, fed explicitly in two appends.
        let mut scan = AssistantScan::default();
        scan.feed("@data-bo");
        assert_eq!(scan.flags(), (false, true)); // "@data-bo" already a mention
        scan.feed("t please");
        assert_eq!(scan.flags(), (false, true));
        let mut scan = AssistantScan::default();
        scan.feed(&"a".repeat(20));
        assert_eq!(scan.flags(), (false, false));
        scan.feed(&"b".repeat(10)); // 30-char token across the boundary
        assert_eq!(scan.flags(), (true, false));
        let mut scan = AssistantScan::default();
        scan.feed("@");
        scan.feed(&"!".repeat(40));
        // 41-char token: long, but the name is still all punctuation.
        assert_eq!(scan.flags(), (true, false));
        scan.feed("x");
        assert_eq!(scan.flags(), (true, true)); // long token, and the name lands
    }

    #[test]
    fn markdown_cache_hits_same_key_and_misses_on_mutation() {
        let s = demo_state();
        let a = s.md_parsed("msg/x", "**hi** there @data-bot");
        let b = s.md_parsed("msg/x", "**hi** there @data-bot");
        assert!(Arc::ptr_eq(&a, &b), "same key+len+hash reuses the parse");
        let c = s.md_parsed("msg/x", "**hi** there @data-bot!");
        assert!(!Arc::ptr_eq(&a, &c), "mutated text reparses");
        let other = s.md_parsed("msg/y", "**hi** there @data-bot");
        assert!(!Arc::ptr_eq(&a, &other), "different item key parses afresh");
    }

    #[test]
    fn streaming_assistant_renders_plain_fewer_elements() {
        let mut r = rt();
        r.frame(0.0);
        let count_t1 = |r: &Runtime<State>| {
            r.elements()
                .into_iter()
                .filter(|e| !e.exiting && e.path.contains("msg%2Ft1"))
                .count()
        };
        let done_count = count_t1(&r);
        assert!(has_key(&r, "md"), "finished message renders markdown tree");
        r.update(|s, _| {
            if let Some(x) = s.cur_mut() {
                x.streaming_turn = Some("t1".into());
            }
        });
        r.frame(1.0 / 30.0);
        r.frame(1.0 / 30.0);
        let stream_count = count_t1(&r);
        assert!(
            has_key(&r, "md-plain/msg/t1"),
            "streaming renders the plain-text path"
        );
        assert!(
            stream_count < done_count,
            "plain streaming path builds fewer elements ({stream_count} < {done_count})"
        );
    }

    #[test]
    fn code_block_long_line_chunks_inside_box_at_900px() {
        // Probe regression: a 315-char fenced line shaped to 2434pt in a
        // 616pt box (1280) / 567pt box (900) and painted past the window.
        // At the minimum 900px window every chunk row must now fit its
        // box: chunk count, exact concatenation, and no chunk's shaped
        // text (`text_size`, the probe's TEXTWIDE measure) wider than
        // its rect or past the code box / window edge.
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(demo_state(), view, (900.0, 600.0), env);
        r.poll = Some(poll);
        let long_line = format!(
            "DEPLOY_PATH=/very/long/{} ./deploy.sh --region eu-west-1 --confirm-production",
            "segment/".repeat(30)
        );
        assert_eq!(long_line.chars().count(), 315);
        let text = format!("Run:\n\n```sh\n{long_line}\n./ok.sh\n```");
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.approvals.clear();
                ses.secrets.clear();
                ses.queue.clear();
                ses.streaming_turn = None;
                ses.status = "idle".into();
                ses.items = vec![Item::Assistant {
                    scan: scan_of(&text),
                    key: "msg/code-long".into(),
                    turn: "code-long".into(),
                    text: text.clone(),
                    worked_s: Some(9),
                }];
                ses.rebuild_item_index();
            }
        });
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        // Blocks: Para(0), Code(1) — the prompt line is block 0.
        let code_box = keyed_rect(&r, "md-code1").expect("code box mounted");
        assert!(
            code_box[0] + code_box[2] <= 900.5,
            "code box inside the 900px window: {code_box:?}"
        );
        let els = r.elements();
        let chunks: Vec<_> = els
            .iter()
            .filter(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("md-code1-chunk"))
            })
            .collect();
        // 315 chars at 72/row = 5 rows, plus the short second line = 6.
        assert_eq!(chunks.len(), 6, "chunk rows: {chunks:?}");
        let joined: String = chunks.iter().filter_map(|e| e.text.clone()).collect();
        assert_eq!(
            joined,
            format!("{long_line}./ok.sh"),
            "chunk rows concatenate losslessly (newline is the row break)"
        );
        for e in &chunks {
            let t = e.text.as_deref().expect("chunk text");
            assert!(
                t.chars().count() <= markdown::CODE_CHUNK_CHARS,
                "chunk within char budget: {t:?}"
            );
            assert!(
                e.rect[0] >= code_box[0] - 0.5
                    && e.rect[0] + e.rect[2] <= code_box[0] + code_box[2] - 12.0 + 0.5,
                "chunk rect inside code box padding: chunk {:?} box {code_box:?}",
                e.rect
            );
            assert!(
                e.rect[0] + e.rect[2] <= 900.5,
                "chunk inside window: {:?}",
                e.rect
            );
            if let Some(ts) = e.text_size {
                assert!(
                    ts[0] <= e.rect[2] + 1.0,
                    "shaped chunk text no wider than its rect (probe TEXTWIDE): \
                     text_size {ts:?} rect {:?} text {t:?}",
                    e.rect
                );
            }
        }
    }

    #[test]
    fn streaming_long_token_switches_to_chunked_plain_path() {
        use serde_json::json;
        let mut r = rt();
        start_running(&mut r);
        r.frame(0.0);
        let delta = |seq: u64, text: &str| {
            json!({"type": "delta", "seq": seq, "session": "demo-launch",
                "event": {"type": "assistant_text_delta", "turn": "live", "text": text}})
        };
        // Short-token stream: the Perf-UI1 single-text fast path.
        r.update(|s, _| assert!(apply_delta(s, &delta(9501, "Live plain text "))));
        r.frame(1.0 / 60.0);
        assert!(
            has_key(&r, "md-plain/msg/live"),
            "short streaming keeps the single-text path"
        );
        assert!(has_key(&r, "stream-caret"), "caret present while streaming");
        // A token growing across delta boundaries flips the scan's long
        // flag incrementally (20 chars: still short; +280: 300-char token).
        r.update(|s, _| {
            assert!(apply_delta(s, &delta(9502, &"a".repeat(20))));
        });
        r.frame(1.0 / 60.0);
        assert!(
            has_key(&r, "md-plain/msg/live"),
            "20-char token still on the fast path"
        );
        let tail = " and tail words here";
        r.update(|s, _| {
            assert!(apply_delta(s, &delta(9503, &"a".repeat(280))));
            assert!(apply_delta(s, &delta(9504, tail)));
        });
        r.frame(1.0 / 60.0);
        let full = format!("Live plain text {} and tail words here", "a".repeat(300));
        assert!(
            !has_key(&r, "md-plain/msg/live"),
            "long-token stream leaves the single-text path"
        );
        assert!(
            has_key(&r, "stream-caret"),
            "caret preserved after chunked body"
        );
        let els = r.elements();
        let row_texts: Vec<&str> = els
            .iter()
            .filter(|e| !e.exiting && e.path.contains("msg%2Flive"))
            .filter_map(|e| e.text.as_deref())
            .collect();
        assert!(!row_texts.is_empty(), "chunked stream renders text");
        assert!(
            row_texts.iter().all(|t| t.chars().count() <= 29),
            "no single text element wider than a 28-char chunk (+space): {row_texts:?}"
        );
        assert_eq!(
            row_texts.concat(),
            full,
            "chunked plain path concatenates losslessly"
        );
        for e in els
            .iter()
            .filter(|e| !e.exiting && e.path.contains("msg%2Flive"))
        {
            if let (Some(ts), Some(t)) = (e.text_size, e.text.as_deref()) {
                assert!(
                    ts[0] <= e.rect[2] + 1.0,
                    "streamed chunk shaped text fits its rect: text_size {ts:?} \
                     rect {:?} text {t:?}",
                    e.rect
                );
                assert!(
                    e.rect[0] + e.rect[2] <= 1280.5,
                    "streamed chunk inside window: {:?} {t:?}",
                    e.rect
                );
            }
        }
    }

    #[test]
    fn md_list_quote_inline_rows_stay_inside_item_and_para_stretches() {
        // Probe regression: list/quote inline rows carried width=parent
        // from x=parent+13 (dot+gap), painting ~13pt past the item's
        // right edge. They must now fit the row the row allots them,
        // while a paragraph block still stretches/wraps full width.
        let mut r = rt();
        let list_text = "- top level item with enough words to wrap onto a second line in the transcript column please\n  - second level item also wrapping for a while here\n1. first ordered item\n2. second ordered item with more words to wrap onto a second line in the column here";
        let quote_text = format!(
            "> Quoted wisdom {} and then a long token {} to finish.",
            "word ".repeat(40),
            "q".repeat(200)
        );
        let para_text = "A plain paragraph with enough ordinary words to wrap over several lines in the transcript column for sure and then some more words follow here now.";
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.approvals.clear();
                ses.secrets.clear();
                ses.queue.clear();
                ses.streaming_turn = None;
                ses.status = "idle".into();
                ses.items = vec![
                    Item::Assistant {
                        scan: scan_of(list_text),
                        key: "msg/lists".into(),
                        turn: "lists".into(),
                        text: list_text.to_string(),
                        worked_s: None,
                    },
                    Item::Assistant {
                        scan: scan_of(&quote_text),
                        key: "msg/quote".into(),
                        turn: "quote".into(),
                        text: quote_text.clone(),
                        worked_s: None,
                    },
                    Item::Assistant {
                        scan: scan_of(para_text),
                        key: "msg/para".into(),
                        turn: "para".into(),
                        text: para_text.to_string(),
                        worked_s: Some(9),
                    },
                ];
                ses.rebuild_item_index();
            }
        });
        r.frame(0.0);
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        let els = r.elements();
        let idx_of = |key: &str| -> usize {
            els.iter()
                .position(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{key} mounted"))
        };
        // Every list item: its inline row fits inside the item row.
        for j in 0..4 {
            let li = format!("md-li0-{j}");
            let li_idx = idx_of(&li);
            let li_rect = els[li_idx].rect;
            let inline = els
                .iter()
                .find(|e| {
                    !e.exiting && e.key.as_deref() == Some("md-inline") && e.parent == Some(li_idx)
                })
                .unwrap_or_else(|| panic!("inline row under {li}"));
            assert!(
                inline.rect[0] + inline.rect[2] <= li_rect[0] + li_rect[2] + 0.5,
                "{li} inline row inside item: inline {:?} item {li_rect:?}",
                inline.rect
            );
        }
        // Markers: bullet dot at the row edge, nested dot indented one
        // level (16pt), ordered items carry their `1.`/`2.` text.
        let marker_x = |li: &str| -> f32 {
            let li_idx = idx_of(li);
            els.iter()
                .find(|e| {
                    !e.exiting
                        && e.parent == Some(li_idx)
                        && matches!(e.key.as_deref(), Some("md-dot" | "md-marker"))
                })
                .unwrap_or_else(|| panic!("marker under {li}"))
                .rect[0]
        };
        let top_x = marker_x("md-li0-0");
        assert!(
            (marker_x("md-li0-1") - top_x - 16.0).abs() < 1.0,
            "nested item indented one level: top {top_x} nested {}",
            marker_x("md-li0-1")
        );
        assert!(
            els.iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("1.")),
            "ordered marker 1. rendered as text"
        );
        assert!(
            els.iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("2.")),
            "ordered marker 2. rendered as text"
        );
        // Quote: inline row fits inside the quote row.
        let q_idx = idx_of("md-quote0");
        let q_rect = els[q_idx].rect;
        let q_inline = els
            .iter()
            .find(|e| {
                !e.exiting && e.key.as_deref() == Some("md-inline") && e.parent == Some(q_idx)
            })
            .expect("quote inline row");
        assert!(
            q_inline.rect[0] + q_inline.rect[2] <= q_rect[0] + q_rect[2] + 0.5,
            "quote inline inside quote row: inline {:?} row {q_rect:?}",
            q_inline.rect
        );
        // Paragraph (block 0 of the third message): the inline row is
        // the `md-p0` element; dropping `w_full` must not shrink it
        // below the markdown column width, and it wraps (>1 line).
        let p_idx = idx_of("md-p0");
        let p_rect = els[p_idx].rect;
        let md_idx = els[p_idx]
            .parent
            .expect("para row has the md column as parent");
        let md_rect = els[md_idx].rect;
        assert!(
            (p_rect[2] - md_rect[2]).abs() < 1.0,
            "paragraph row still full width: para {p_rect:?} md {md_rect:?}"
        );
        assert!(
            p_rect[3] > 23.0,
            "paragraph wraps past one line at body size: {p_rect:?}"
        );
    }

    #[test]
    fn snapshot_reactions_render_badges_deduped() {
        use serde_json::json;
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            apply_snapshot(
                s,
                &json!({ "id": "demo-launch", "bot": "launch-bot", "status": "idle",
                    "messages": [
                        { "turn": "t9", "role": "user", "text": "ship it",
                          "reactions": ["👍", "❤️", "👍"] },
                        { "turn": "t9", "role": "assistant", "text": "shipped" }
                    ],
                    "pending_approvals": [], "notices": [], "pending_secrets": [], "queue": [] }),
            );
        });
        r.frame(1.0 / 60.0);
        let ses = r.state.session("demo-launch").expect("session");
        assert!(
            matches!(&ses.items[0], Item::User { reactions, .. } if reactions == &["👍".to_string(), "❤️".to_string()])
        );
        assert!(has_key(&r, "reaction/msg/t9/0"), "👍 badge from snapshot");
        assert!(has_key(&r, "reaction/msg/t9/1"), "❤️ badge from snapshot");
        assert!(!has_key(&r, "reaction/msg/t9/2"), "snapshot dupe deduped");
    }

    #[test]
    fn mcp_baseline_notice_hidden_until_activity() {
        use serde_json::json;
        fn fresh() -> State {
            let mut s = demo_state();
            s.sessions.clear();
            let mut ses = Session::default();
            ses.id = "s1".into();
            ses.bot = "default".into();
            s.sessions.push(ses);
            s
        }
        fn delta(seq: u64, event: serde_json::Value) -> serde_json::Value {
            json!({ "type": "delta", "seq": seq, "session": "s1", "event": event })
        }
        let mcp = || json!({ "type": "mcp_tools_changed", "added": ["a", "b"], "removed": [] });
        // Legacy baseline shape: user, mcp(+2), assistant -> no mcp notice.
        let mut s = fresh();
        apply_delta(
            &mut s,
            &delta(
                1,
                json!({ "type": "user_message", "turn": "t1", "text": "hi" }),
            ),
        );
        apply_delta(&mut s, &delta(2, mcp()));
        apply_delta(
            &mut s,
            &delta(
                3,
                json!({ "type": "assistant_text_delta", "turn": "t1", "text": "hello" }),
            ),
        );
        let ses = s.session("s1").expect("session");
        assert!(
            !ses.items
                .iter()
                .any(|it| matches!(it, Item::Notice { kind, .. } if kind == "mcp")),
            "{:?}",
            ses.items
        );
        // Genuine mid-session change: user, assistant, mcp -> notice shows.
        let mut s = fresh();
        apply_delta(
            &mut s,
            &delta(
                1,
                json!({ "type": "user_message", "turn": "t1", "text": "hi" }),
            ),
        );
        apply_delta(
            &mut s,
            &delta(
                2,
                json!({ "type": "assistant_text_delta", "turn": "t1", "text": "hello" }),
            ),
        );
        apply_delta(&mut s, &delta(3, mcp()));
        let ses = s.session("s1").expect("session");
        assert!(matches!(
            ses.items.last(),
            Some(Item::Notice { kind, title, .. }) if kind == "mcp" && title == "MCP tools changed (+2 −0)"
        ));
    }

    #[test]
    fn relay_time_and_snapshot_worked_come_from_message_ts() {
        // 1_700_000_000_000 ms = 22:13:20 UTC; absent ts omits the word.
        assert_eq!(relay_time_label(0), None);
        assert_eq!(relay_time_label(-1), None);
        assert_eq!(
            relay_time_label(1_700_000_000_000).as_deref(),
            Some("22:13")
        );

        assert_eq!(snapshot_worked_s(0, 15_000), None);
        assert_eq!(snapshot_worked_s(1_000, 0), None);
        assert_eq!(snapshot_worked_s(15_000, 1_000), None);
        assert_eq!(snapshot_worked_s(1_000, 15_000), Some(14));
        assert_eq!(snapshot_worked_s(1_000, 1_400), Some(1));

        use serde_json::json;
        let mut s = demo_state();
        s.demo = false;
        let inbox = s.inbox.clone();
        {
            let mut q = inbox.lock().unwrap();
            q.push_back(json!({ "type": "snapshot", "seq": 3, "session": {
                "id": "s-ts", "bot": "default", "status": "idle",
                "messages": [
                    { "turn": "t1", "role": "user", "text": "From @bob: numbers are in", "ts_ms": 1700000000000i64 },
                    { "turn": "t1", "role": "assistant", "text": "on it", "ts_ms": 1700000014000i64 },
                    { "turn": "t2", "role": "assistant", "text": "no start known", "ts_ms": 1700000020000i64 }
                ],
                "pending_approvals": [], "spend": { "input_tokens": 0, "output_tokens": 0, "cached_tokens": 0, "cost_micro_usd": 0 },
                "notices": [], "pending_secrets": [], "queue": []
            }}));
        }
        let mut tx = Tx::default();
        assert!(poll(&mut s, 2.0, &mut tx));
        let ses = s.session("s-ts").expect("session s-ts");
        assert!(matches!(
            &ses.items[0],
            Item::Relay { sender, ts_ms, .. } if sender == "bob" && *ts_ms == 1700000000000
        ));
        assert!(matches!(
            &ses.items[1],
            Item::Assistant {
                worked_s: Some(14),
                ..
            }
        ));
        // No preceding user ts for t2: meta omitted, never faked.
        assert!(matches!(
            &ses.items[2],
            Item::Assistant { worked_s: None, .. }
        ));
    }

    #[test]
    fn live_turn_worked_still_comes_from_turn_completed() {
        use serde_json::json;
        let mut s = demo_state();
        s.demo = false;
        let inbox = s.inbox.clone();
        let mut tx = Tx::default();
        {
            let mut q = inbox.lock().unwrap();
            q.push_back(json!({ "type": "delta", "seq": 6, "session": "demo-launch",
                     "event": { "type": "assistant_text_delta", "turn": "tl", "text": "hi" } }));
        }
        assert!(poll(&mut s, 2.0, &mut tx)); // running transition stamps t=2
        {
            let mut q = inbox.lock().unwrap();
            q.push_back(json!({ "type": "delta", "seq": 7, "session": "demo-launch",
                     "event": { "type": "turn_completed", "turn": "tl" } }));
        }
        assert!(poll(&mut s, 5.0, &mut tx));
        let ses = s.session("demo-launch").expect("session");
        assert!(matches!(
            ses.items.last(),
            Some(Item::Assistant {
                worked_s: Some(3),
                ..
            })
        ));
    }

    #[test]
    fn composer_slot_derives_from_draft_and_running() {
        // M-C1: no Mic state — empty draft is Send (rendered disabled),
        // typed draft is Send (armed), running is Stop either way.
        assert_eq!(slot_state(false, false), SlotKind::Send);
        assert_eq!(slot_state(true, false), SlotKind::Send);
        assert_eq!(slot_state(false, true), SlotKind::Stop);
        assert_eq!(slot_state(true, true), SlotKind::Stop);
    }

    #[test]
    fn relay_clamp_budget_and_body() {
        // 600px measure at ~8.8px/char (15px) ≈ 68 chars/line × 3 lines.
        assert_eq!(relay_clamp_budget(600.0, 8.8), 204);
        // M-D2: a narrower measured width budgets proportionally less:
        // 300 / 8.8 = 34 chars/line × 3 lines.
        assert_eq!(relay_clamp_budget(300.0, 8.8), 102);
        let short = "short relay";
        assert_eq!(
            relay_body_shown(short, false, 600.0),
            (short.to_string(), false)
        );
        let long = "word ".repeat(80); // 400 chars
        let (shown, needs) = relay_body_shown(&long, false, 600.0);
        assert!(needs);
        assert!(shown.ends_with('…'));
        assert!(shown.chars().count() <= 205);
        // At a 300px measured width the same text clamps far sooner.
        let (narrow, needs_narrow) = relay_body_shown(&long, false, 300.0);
        assert!(needs_narrow);
        assert!(narrow.chars().count() <= 103);
        assert!(narrow.chars().count() < shown.chars().count());
        let (full, needs_full) = relay_body_shown(&long, true, 600.0);
        assert!(needs_full);
        assert_eq!(full, long);
        assert!(has_long_token(
            "see abcdefghijklmnopqrstuvwxyz0123456789 now"
        ));
        assert!(!has_long_token("ordinary words only here"));
    }

    #[test]
    fn draft_empty_state_shows_centre_pill() {
        let mut r = rt();
        r.frame(0.0);
        // Drive through the real button: direct state pokes do not dirty
        // the harness tree the way a press commit does.
        let (x, y) = r.find("new-chat-btn").expect("new chat pill");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            r.find("centre-bot-pill").is_some(),
            "draft transcript centres the floating pill"
        );
        assert!(
            r.find("empty-face-float").is_none(),
            "no 56px hero in the empty draft"
        );
    }

    #[test]
    fn assistant_run_grouping_bounds_worked_meta() {
        let a = |k: &str| Item::Assistant {
            scan: AssistantScan::default(),
            key: k.into(),
            turn: k.into(),
            text: "x".into(),
            worked_s: None,
        };
        let u = |k: &str| Item::User {
            key: k.into(),
            turn: k.into(),
            text: "y".into(),
            reactions: Vec::new(),
        };
        let t = Item::Tool {
            key: "tool/c1".into(),
            call: "c1".into(),
            label: "bash".into(),
            ok: Some(true),
            output: String::new(),
            phrase: String::new(),
            intent: String::new(),
            guardian: None,
        };
        // user, a1, tool, a2, a3, user, a4 — one run spans a1..a3
        // (the tool row inside the turn does not restart it).
        let items = vec![u("u1"), a("a1"), t, a("a2"), a("a3"), u("u2"), a("a4")];
        assert!(assistant_run_start(&items, 1));
        assert!(!assistant_run_start(&items, 3));
        assert!(!assistant_run_start(&items, 4));
        assert!(assistant_run_start(&items, 6));
        assert!(!assistant_run_start(&items, 0));
        assert!(!assistant_run_start(&items, 2));
        assert!(!assistant_run_last(&items, 1));
        assert!(!assistant_run_last(&items, 3));
        assert!(assistant_run_last(&items, 4));
        assert!(assistant_run_last(&items, 6));
    }

    #[test]
    fn tool_activity_ranges_group_consecutive_tools_and_break_on_others() {
        let tool = |call: &str| Item::Tool {
            key: format!("tool/{call}"),
            call: call.into(),
            label: "bash ls".into(),
            ok: Some(true),
            output: String::new(),
            phrase: String::new(),
            intent: String::new(),
            guardian: None,
        };
        let items = vec![
            Item::User {
                key: "msg/u1".into(),
                turn: "u1".into(),
                text: "go".into(),
                reactions: Vec::new(),
            },
            tool("c1"),
            tool("c2"),
            Item::Assistant {
                scan: AssistantScan::default(),
                key: "msg/a1".into(),
                turn: "a1".into(),
                text: "done".into(),
                worked_s: None,
            },
            tool("c3-pending"),
            tool("c4"),
            Item::Relay {
                key: "msg/r1".into(),
                sender: "data-bot".into(),
                text: "hi".into(),
                ts_ms: 0,
            },
            tool("c5"),
            tool("c6"),
            Item::Notice {
                key: "notice/n1".into(),
                kind: "memory".into(),
                title: "Recalled 2 memories".into(),
                detail: String::new(),
            },
            tool("c7"),
        ];
        let approval_calls: HashSet<String> = ["c3-pending".to_string()].into_iter().collect();
        // Text, relay, notice, and an approval-pending tool (excluded)
        // each break the run.
        assert_eq!(
            tool_activity_ranges(&items, &approval_calls),
            vec![(1, 3), (5, 6), (7, 9), (10, 11)]
        );
        assert!(!tool_is_groupable(&items[4], &approval_calls));
        assert!(tool_is_groupable(&items[1], &approval_calls));
        assert!(!tool_is_groupable(&items[0], &approval_calls));
    }

    #[test]
    fn tool_step_phrases_map_by_kind_with_fallbacks() {
        let label = |tool: &str, args: serde_json::Value| format!("{tool} {args}");
        // read / write / edit: filename from common path fields.
        assert_eq!(
            tool_step_phrase(&label(
                "read",
                serde_json::json!({"path": "/repo/src/main.rs"})
            )),
            "Reading main.rs"
        );
        assert_eq!(tool_step_phrase("read"), "Reading a file");
        assert_eq!(
            tool_step_phrase(&label(
                "write",
                serde_json::json!({"file": "notes/todo.md"})
            )),
            "Updating todo.md"
        );
        assert_eq!(
            tool_step_phrase(&label("edit", serde_json::json!({"path": "a/b.rs"}))),
            "Updating b.rs"
        );
        assert_eq!(tool_step_phrase("edit"), "Updating a file");
        // Long filenames middle-truncate (40 chars).
        let long = format!(
            "read {}",
            serde_json::json!({"path": format!("/very/long/path/to/{}.rs", "a".repeat(50))})
        );
        let phrase = tool_step_phrase(&long);
        assert!(phrase.starts_with("Reading "), "{phrase}");
        assert!(phrase.contains('\u{2026}'), "{phrase}");
        assert_eq!(phrase.chars().count(), "Reading ".len() + 40);
        // search-like
        assert_eq!(
            tool_step_phrase(&label("glob", serde_json::json!({"pattern": "**/*.rs"}))),
            "Searching through your folders"
        );
        assert_eq!(
            tool_step_phrase(&label("grep", serde_json::json!({"pattern": "todo"}))),
            "Searching through your folders"
        );
        // bash: command field, bare string, and fallbacks.
        assert_eq!(
            tool_step_phrase(&label(
                "bash",
                serde_json::json!({"command": "cargo test --workspace"})
            )),
            "Running cargo test --workspace"
        );
        assert_eq!(tool_step_phrase("bash ls -la"), "Running ls -la");
        assert_eq!(tool_step_phrase("bash"), "Running a shell command");
        let long_cmd = label("bash", serde_json::json!({"command": "x".repeat(100)}));
        let phrase = tool_step_phrase(&long_cmd);
        assert_eq!(phrase.chars().count(), "Running ".len() + 48);
        assert!(phrase.contains('\u{2026}'), "{phrase}");
        // skill by action
        assert_eq!(
            tool_step_phrase(&label(
                "skill",
                serde_json::json!({"action": "load", "name": "launch-email"})
            )),
            "Loading skill launch-email"
        );
        assert_eq!(
            tool_step_phrase(&label(
                "skill",
                serde_json::json!({"action": "save", "name": "weekly"})
            )),
            "Using skill weekly"
        );
        assert_eq!(tool_step_phrase("skill"), "Using a skill");
        // memory / http / mcp / delegate / job / secret
        assert_eq!(
            tool_step_phrase(&label("memory", serde_json::json!({"query": "launch"}))),
            "Checking memory"
        );
        assert_eq!(
            tool_step_phrase(&label(
                "http",
                serde_json::json!({"url": "https://example.com/api"})
            )),
            "Using example.com"
        );
        assert_eq!(tool_step_phrase("http"), "Using the web");
        assert_eq!(
            tool_step_phrase(&label(
                "websearch",
                serde_json::json!({"query": "secret launch plans"})
            )),
            "Searching the web"
        );
        assert_eq!(tool_step_phrase("websearch"), "Searching the web");
        assert_eq!(
            tool_step_phrase(&label(
                "mcp__github__search_code",
                serde_json::json!({"q": "x"})
            )),
            "Using Github search code"
        );
        assert_eq!(
            tool_step_phrase(&label("delegate", serde_json::json!({"bot": "launch-bot"}))),
            "Handing off to Launch Bot"
        );
        assert_eq!(tool_step_phrase("delegate"), "Handing off work");
        assert_eq!(
            tool_step_phrase(&label("job", serde_json::json!({"name": "nightly-digest"}))),
            "Working on nightly-digest"
        );
        assert_eq!(tool_step_phrase("job"), "Working on a job");
        assert_eq!(
            tool_step_phrase(&label("secret", serde_json::json!({"action": "request"}))),
            "Asking for a secret"
        );
        assert_eq!(
            tool_step_phrase(&label(
                "wots",
                serde_json::json!({"action": "create", "name": "nova"})
            )),
            "Creating a wot"
        );
        assert_eq!(
            tool_step_phrase(&label("wots", serde_json::json!({"action": "list"}))),
            "Checking the wots"
        );
        // unknown fallback humanises the tool name; empty label reads Working.
        assert_eq!(tool_step_phrase("frobnicate now"), "Using frobnicate");
        assert_eq!(tool_step_phrase("custom_search q"), "Using custom search");
        assert_eq!(tool_step_phrase(""), "Working");
        // Expanded args display is capped.
        assert_eq!(tool_args_shown(&"x".repeat(700)).chars().count(), 600);
        assert_eq!(tool_args_shown("small"), "small");
    }

    #[test]
    fn tool_intent_phrases_never_show_raw_commands_or_urls() {
        let label = |tool: &str, args: serde_json::Value| format!("{tool} {args}");
        let bash = |command: &str| label("bash", serde_json::json!({"command": command}));
        let cases: Vec<(String, &str)> = vec![
            // bash keyword rules, in order: weather/calendar/mail beat curl.
            (
                bash("curl -s -m 20 \"https://wttr.in/Paris?format=3\" | head -c 3000"),
                "Checking the weather",
            ),
            (
                bash("curl -s https://api.open-meteo.com/v1/forecast?latitude=1"),
                "Checking the weather",
            ),
            (
                bash("curl -s https://www.googleapis.com/calendar/v3/calendars/primary/events"),
                "Getting your calendar",
            ),
            (
                bash("curl -s https://gmail.googleapis.com/gmail/v1/users/me/messages"),
                "Checking your email",
            ),
            (bash("date"), "Checking the current date and time"),
            (bash("date +%Y-%m-%d"), "Checking the current date and time"),
            (bash("git status --short"), "Checking Git status"),
            (bash("git log --oneline -3"), "Working with Git"),
            (
                bash("curl -s https://example.com/api"),
                "Fetching from the web",
            ),
            (
                bash("wget -qO- https://example.com/x"),
                "Fetching from the web",
            ),
            (bash("python3 scripts/report.py"), "Running a script"),
            (bash("node server.js"), "Running a script"),
            (bash("ls -la"), "Looking through your files"),
            (bash("find . -name '*.rs'"), "Looking through your files"),
            (bash("echo hello"), "Running a command"),
            ("bash ls -la".to_string(), "Looking through your files"),
            (
                label(
                    "bash",
                    serde_json::json!({"command": "sleep 5", "background": true}),
                ),
                "Running in the background",
            ),
            // http: same weather/calendar/mail rules, else fetching.
            (
                label("http", serde_json::json!({"url": "https://wttr.in/Paris"})),
                "Checking the weather",
            ),
            (
                label(
                    "http",
                    serde_json::json!({"url": "https://example.com/api"}),
                ),
                "Fetching from the web",
            ),
            // MCP: keyword rules over server+tool, else the prettified server.
            (
                label("mcp__gmail__list_messages", serde_json::json!({"q": "x"})),
                "Checking your email",
            ),
            (
                label("mcp__gcal__list_events", serde_json::json!({})),
                "Getting your calendar",
            ),
            (
                label("mcp__weather__forecast", serde_json::json!({})),
                "Checking the weather",
            ),
            (
                label("mcp__slack__history", serde_json::json!({})),
                "Checking Slack",
            ),
            (
                label("mcp__github__search_code", serde_json::json!({})),
                "Checking GitHub",
            ),
            (
                label("mcp__notion__search", serde_json::json!({})),
                "Checking Notion",
            ),
            (
                label("mcp__google_drive__list_files", serde_json::json!({})),
                "Looking through your files",
            ),
            (
                label("mcp__code_search__lookup", serde_json::json!({})),
                "Using Code Search",
            ),
            (
                label(
                    "wots",
                    serde_json::json!({"action": "create", "name": "nova"}),
                ),
                "Creating a wot",
            ),
            (
                label("wots", serde_json::json!({"action": "list"})),
                "Checking the wots",
            ),
            // memory: recall is checking, remember/share/block save, forget updates.
            (
                label(
                    "memory",
                    serde_json::json!({"action": "recall", "query": "launch"}),
                ),
                "Checking memory",
            ),
            (
                label("memory", serde_json::json!({"query": "launch"})),
                "Checking memory",
            ),
            (
                label("memory", serde_json::json!({"action": "remember"})),
                "Saving to memory",
            ),
            (
                label("memory", serde_json::json!({"action": "share"})),
                "Saving to memory",
            ),
            (
                label("memory", serde_json::json!({"action": "forget"})),
                "Updating memory",
            ),
            // skill by action.
            (
                label(
                    "skill",
                    serde_json::json!({"action": "load", "name": "launch-email"}),
                ),
                "Loading a skill",
            ),
            (
                label(
                    "skill",
                    serde_json::json!({"action": "create", "name": "weekly"}),
                ),
                "Updating a skill",
            ),
            (
                label(
                    "skill",
                    serde_json::json!({"action": "rate", "name": "weekly"}),
                ),
                "Rating a skill",
            ),
            // read/edit keep the extracted filename; search-like tools search files.
            (
                label("read", serde_json::json!({"path": "/repo/src/main.rs"})),
                "Reading main.rs",
            ),
            ("read".to_string(), "Reading a file"),
            (
                label("edit", serde_json::json!({"path": "a/b.rs"})),
                "Editing b.rs",
            ),
            ("edit".to_string(), "Editing a file"),
            (
                label("write", serde_json::json!({"file": "notes/todo.md"})),
                "Editing todo.md",
            ),
            (
                label("grep", serde_json::json!({"pattern": "todo"})),
                "Searching your files",
            ),
            (
                label("list", serde_json::json!({"path": "/repo"})),
                "Searching your files",
            ),
            // delegate / job / task / secret.
            (
                label("delegate", serde_json::json!({"bot": "launch-bot"})),
                "Handing work to a sub-agent",
            ),
            (
                label("job", serde_json::json!({"name": "nightly"})),
                "Running a scheduled job",
            ),
            (
                label("task", serde_json::json!({"command": "sleep 5"})),
                "Running in the background",
            ),
            (
                label("secret", serde_json::json!({"action": "request"})),
                "Using a secret",
            ),
            // websearch: fixed phrase, the query never appears.
            (
                label(
                    "websearch",
                    serde_json::json!({"query": "secret launch plans"}),
                ),
                "Searching the web",
            ),
            // unknown fallback: humanised tool name only, never the args.
            ("frobnicate now".to_string(), "Using frobnicate"),
            (String::new(), "Working"),
        ];
        for (raw, want) in &cases {
            let got = tool_intent_phrase(raw);
            assert_eq!(got, *want, "label {raw}");
            let lowered = got.to_lowercase();
            for raw_text in ["curl", "wget", "https://", "wttr", "example.com"] {
                assert!(
                    !lowered.contains(raw_text),
                    "intent {got} leaks {raw_text} (label {raw})"
                );
            }
        }
    }

    #[test]
    fn tool_group_renders_steps_and_expands_detail() {
        let mut st = demo_state();
        {
            let ses = st.session_mut("demo-launch").expect("demo session");
            ses.approvals.clear();
            // A running tool only animates in a running session (the
            // executing-tool rule), so the fixture really runs.
            ses.status = "running".into();
            ses.streaming_turn = None;
            ses.items = vec![
                Item::User {
                    key: "msg/u1".into(),
                    turn: "u1".into(),
                    text: "go".into(),
                    reactions: Vec::new(),
                },
                Item::Tool {
                    key: "tool/c1".into(),
                    call: "c1".into(),
                    label: "bash {\"command\":\"ls -la\"}".into(),
                    ok: Some(true),
                    output: "file-a\nfile-b".into(),
                    phrase: String::new(),
                    intent: String::new(),
                    guardian: Some("Guardian allowed — checked".into()),
                },
                Item::Tool {
                    key: "tool/c2".into(),
                    call: "c2".into(),
                    label: format!("read {}", serde_json::json!({"path": "/repo/src/main.rs"})),
                    ok: None,
                    output: String::new(),
                    phrase: String::new(),
                    intent: String::new(),
                    guardian: None,
                },
                Item::Assistant {
                    scan: AssistantScan::default(),
                    key: "msg/a1".into(),
                    turn: "a1".into(),
                    text: "done".into(),
                    worked_s: Some(3),
                },
            ];
        }
        let mut r = Runtime::new(
            st,
            view,
            (1280.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(poll);
        r.frame(0.0);
        assert!(
            r.find("tool-group/tool/c1").is_some(),
            "consecutive tools render as one group"
        );
        // Multi-step groups collapse to the summary line by default: the
        // latest running step (c2, still running) drives the intent text,
        // and no step rows render until the group is pressed open.
        assert!(r.find("tool-group-summary/tool/c1").is_some());
        let intent = r
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("tool-group-intent/tool/c1"))
            .expect("summary intent text");
        assert_eq!(intent.text.as_deref(), Some("Reading main.rs"));
        assert!(intent.loop_phase.is_some(), "running intent shimmers");
        assert!(r.find("tool-step/c1").is_none(), "steps hidden collapsed");
        assert!(r.find("tool-step/c2").is_none());
        assert!(r.find("tool-glyph/c1").is_none());
        assert!(r.find("tool-detail/c1").is_none(), "collapsed by default");
        assert!(
            r.find("guardian/c1").is_none(),
            "guardian line lives in the expanded detail"
        );
        let (x, y) = r
            .find("tool-group-summary/tool/c1")
            .expect("summary header pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(r.state.expanded.contains("tool-group/tool/c1"));
        assert!(r.find("tool-step/c1").is_some());
        assert!(r.find("tool-step/c2").is_some());
        assert!(r.find("tool-glyph/c1").is_some());
        assert!(r.find("tool-glyph/c2").is_some());
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        let (x, y) = r.find("tool-step/c1").expect("step header pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(r.state.expanded.contains("tool/c1"));
        assert!(r.find("tool-detail/c1").is_some());
        assert!(r.find("tool-chip/c1").is_some());
        assert!(r.find("tool-status/c1").is_some());
        assert!(r.find("guardian/c1").is_some());
        assert!(
            r.find("wrap/tool/c1-out").is_some(),
            "existing output wrap rendering inside the detail"
        );
        // Pressing again collapses via the same factored toggle, without
        // touching the group's own expanded state.
        let (x, y) = r.find("tool-step/c1").expect("step header pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(!r.state.expanded.contains("tool/c1"));
        assert!(r.find("tool-detail/c1").is_none());
        assert!(r.state.expanded.contains("tool-group/tool/c1"));
        assert!(r.find("tool-step/c1").is_some());
    }

    #[test]
    fn tool_group_summary_states_and_single_step_direct_render() {
        fn group_runtime(items: Vec<Item>) -> Runtime<State> {
            let mut st = demo_state();
            {
                let ses = st.session_mut("demo-launch").expect("demo session");
                ses.approvals.clear();
                // A running tool only animates in a running session (the
                // executing-tool rule), so the fixture really runs.
                ses.status = "running".into();
                ses.streaming_turn = None;
                ses.items = items;
            }
            let mut r = Runtime::new(
                st,
                view,
                (1280.0, 800.0),
                Env {
                    system_dark: true,
                    scale: 2.0,
                },
            );
            r.poll = Some(poll);
            r.frame(0.0);
            r
        }
        let user = || Item::User {
            key: "msg/u1".into(),
            turn: "u1".into(),
            text: "go".into(),
            reactions: Vec::new(),
        };
        let tool = |call: &str, label: &str, ok: Option<bool>| Item::Tool {
            key: format!("tool/{call}"),
            call: call.to_string(),
            label: label.to_string(),
            ok,
            output: "out".into(),
            phrase: String::new(),
            intent: String::new(),
            guardian: None,
        };
        let by_key = |r: &Runtime<State>, key: &str| {
            r.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        };
        // Three steps, the last still running a weather curl: the summary
        // shows that step's intent (no raw command), shimmers, counts the
        // tools, and hides every step row until pressed.
        let mut r = group_runtime(vec![
            user(),
            tool(
                "c1",
                &format!("bash {}", serde_json::json!({"command": "date"})),
                Some(true),
            ),
            tool(
                "c2",
                &format!(
                    "memory {}",
                    serde_json::json!({"action": "recall", "query": "x"})
                ),
                Some(true),
            ),
            tool(
                "c3",
                &format!(
                    "bash {}",
                    serde_json::json!({"command": "curl -s https://wttr.in/Paris"})
                ),
                None,
            ),
        ]);
        let summary = "tool-group-summary/tool/c1";
        let intent_key = "tool-group-intent/tool/c1";
        assert!(r.find(summary).is_some(), "collapsed summary line");
        let intent = by_key(&r, intent_key).expect("intent text element");
        assert_eq!(intent.text.as_deref(), Some("Checking the weather"));
        assert!(
            intent.loop_phase.is_some(),
            "shimmer loop phases on the intent key while running"
        );
        assert_eq!(
            by_key(&r, "tool-group-count/tool/c1")
                .and_then(|e| e.text)
                .as_deref(),
            Some("· 3 tools")
        );
        assert!(
            by_key(&r, "tool-group-glyph/tool/c1-spin").is_some(),
            "running summary glyph is the static asterisk"
        );
        for call in ["c1", "c2", "c3"] {
            assert!(
                r.find(&format!("tool-step/{call}")).is_none(),
                "step {call} hidden while collapsed"
            );
        }
        let (x, y) = r.find(summary).expect("summary pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        for call in ["c1", "c2", "c3"] {
            assert!(
                r.find(&format!("tool-step/{call}")).is_some(),
                "step {call} revealed by pressing the summary"
            );
        }
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        let (x, y) = r.find("tool-step/c3").expect("step pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            by_key(&r, "tool-chip/c3").is_some(),
            "pressing a step expands its detail chip"
        );
        // All-done variant: check glyph, last step's intent, no shimmer.
        let r = group_runtime(vec![
            user(),
            tool("c1", "bash {\"command\":\"ls -la\"}", Some(true)),
            tool(
                "c2",
                &format!("read {}", serde_json::json!({"path": "/repo/src/main.rs"})),
                Some(true),
            ),
        ]);
        let intent = by_key(&r, intent_key).expect("intent text element");
        assert_eq!(intent.text.as_deref(), Some("Reading main.rs"));
        assert!(intent.loop_phase.is_none(), "no shimmer once done");
        assert!(
            by_key(&r, "tool-group-glyph/tool/c1-short").is_some(),
            "all-done summary glyph is the check"
        );
        assert!(by_key(&r, "tool-group-glyph/tool/c1-spin").is_none());
        // Single-step group: the step row renders directly, no summary.
        let r = group_runtime(vec![
            user(),
            tool("c1", "bash {\"command\":\"ls -la\"}", Some(true)),
        ]);
        assert!(r.find("tool-group/tool/c1").is_some());
        assert!(r.find(summary).is_none(), "one tool gets no double level");
        assert!(r.find("tool-step/c1").is_some());
    }

    #[test]
    fn context_notes_render_quiet_line_and_toggle_detail() {
        fn note_runtime(items: Vec<Item>) -> Runtime<State> {
            let mut st = demo_state();
            {
                let ses = st.session_mut("demo-launch").expect("demo session");
                ses.approvals.clear();
                ses.status = "idle".into();
                ses.streaming_turn = None;
                ses.items = items;
            }
            let mut r = Runtime::new(
                st,
                view,
                (1280.0, 800.0),
                Env {
                    system_dark: true,
                    scale: 2.0,
                },
            );
            r.poll = Some(poll);
            r.frame(0.0);
            r
        }
        let user = || Item::User {
            key: "msg/u1".into(),
            turn: "u1".into(),
            text: "go".into(),
            reactions: Vec::new(),
        };
        // Memory + skills: the quiet meta line, no pill/dot structure.
        let mut r = note_runtime(vec![
            user(),
            Item::Notice {
                key: "notice/mem-1".into(),
                kind: "memory".into(),
                title: "Recalled 2 memories".into(),
                detail: "Prefers terse replies\nShips on Fridays".into(),
            },
            Item::Notice {
                key: "notice/skills-1".into(),
                kind: "skills".into(),
                title: "Skills updated for this turn".into(),
                detail: "launch-email refreshed".into(),
            },
        ]);
        let mem = "memory-note/notice/mem-1";
        let skills = "skills-note/notice/skills-1";
        for base in [mem, skills] {
            assert!(r.find(base).is_some(), "line {base}");
            assert!(r.find(&format!("{base}/glyph")).is_some(), "glyph {base}");
            assert!(r.find(&format!("{base}/title")).is_some(), "title {base}");
            assert!(
                r.find(&format!("{base}/chevron")).is_some(),
                "chevron {base}"
            );
            assert!(
                r.find(&format!("{base}/detail")).is_none(),
                "collapsed by default {base}"
            );
        }
        assert!(
            r.find("notice-dot").is_none(),
            "no pill dot for memory/skills notes"
        );
        // Press the memory line: detail under its hairline appears.
        let (x, y) = r.find(mem).expect("memory line pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(r.state.expanded.contains("notice/mem-1"));
        assert!(r.find(&format!("{mem}/detail")).is_some());
        assert!(r.find(&format!("{mem}/hairline")).is_some());
        // Press again: collapses.
        let (x, y) = r.find(mem).expect("memory line pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(!r.state.expanded.contains("notice/mem-1"));
        assert!(r.find(&format!("{mem}/detail")).is_none());
        // Skills line toggles its own key the same way.
        let (x, y) = r.find(skills).expect("skills line pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(r.state.expanded.contains("notice/skills-1"));
        assert!(r.find(&format!("{skills}/detail")).is_some());
        // Other notice kinds keep the pill: compacted still renders the dot.
        let r = note_runtime(vec![
            user(),
            Item::Notice {
                key: "notice/comp-1".into(),
                kind: "compacted".into(),
                title: "Context compacted".into(),
                detail: String::new(),
            },
        ]);
        assert!(r.find("notice-dot").is_some(), "compacted keeps the pill");
        assert!(r.find("compacted-note/notice/comp-1").is_none());
    }

    #[test]
    fn daemon_status_line_reads_version_or_absence() {
        assert_eq!(
            daemon_status_line(true, "0.1.0", "Connected · wotd 0.1.0"),
            "Daemon connected \u{00b7} wotd 0.1.0"
        );
        assert_eq!(
            daemon_status_line(true, "", "Connected · wotd 0.2.0"),
            "Daemon connected \u{00b7} wotd 0.2.0"
        );
        assert_eq!(daemon_status_line(true, "", ""), "Daemon connected");
        assert_eq!(
            daemon_status_line(false, "0.1.0", "Offline"),
            "Daemon not reachable"
        );
    }

    #[test]
    fn sidebar_footer_leading_edges_align_and_status_sits_in_profile_row() {
        let mut r = rt();
        r.frame(0.0);
        // No banner box in either state; status is the profile sublabel.
        assert!(r.find("daemon-banner").is_none());
        assert!(r.find("daemon-connected").is_none());
        assert!(r.find("daemon-status-line").is_some());
        assert!(r.find("daemon-status-dot").is_some());
        assert!(
            r.find("daemon-retry").is_some(),
            "disconnected demo shows the tiny profile-row Retry"
        );
        // Settings is no longer a pinned footer row (it lives in the
        // profile popup and the header overflow menu now).
        assert!(r.find("settings-row").is_none(), "no Settings footer row");
        // Leading edges (centre minus half the element): wot avatar 28
        // and profile avatar 28 both sit on x26.
        let (wx, _) = r.find("avatar/launch-bot/28").expect("wot avatar");
        let (px, _) = r.find("user-avatar").expect("profile avatar");
        let wot_left = wx - 14.0;
        let profile_left = px - 14.0;
        assert!(
            (profile_left - wot_left).abs() < 3.0,
            "profile avatar left {profile_left} vs wot avatar left {wot_left}"
        );
        // Connected (fresh runtime: a direct state poke does not dirty
        // the live tree): still no banner, and no Retry button at all.
        let mut st = demo_state();
        st.connected = true;
        st.daemon_version = "0.1.0".into();
        let mut r = Runtime::new(
            st,
            view,
            (1280.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(poll);
        r.frame(0.0);
        assert!(r.find("daemon-status-line").is_some());
        assert!(r.find("daemon-retry").is_none());
        assert!(r.find("daemon-banner").is_none());
        assert!(r.find("daemon-connected").is_none());
    }

    #[test]
    fn chat_row_leads_with_wot_face_or_neutral_dot_fallback() {
        // Known wot (demo-chat-1 -> launch-bot): the 20 px blob face
        // leads the row; no dot fallback.
        let mut r = rt();
        r.frame(0.0);
        let (face_x, _) = r
            .find("avatar/launch-bot/20")
            .expect("known-bot chat row leads with the wot's 20px face");
        assert!(
            r.find("chat-dot").is_none(),
            "no dot fallback for a known wot"
        );
        // Unknown wot: an 8 px neutral dot centred in the 20 px slot (same
        // centre x as the known row's face, so titles align), and no face
        // for the gone wot.
        let mut st = demo_state();
        let mut gone = Session::default();
        gone.id = "demo-chat-gone".into();
        gone.bot = "gone-bot".into();
        gone.kind = Some("chat".into());
        gone.title = Some("Orphan chat".into());
        gone.status = "idle".into();
        st.sessions.push(gone);
        let mut r = Runtime::new(
            st,
            view,
            (1280.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(poll);
        r.frame(0.0);
        let (dot_x, _) = r
            .find("chat-dot")
            .expect("unknown-bot chat row keeps the neutral dot fallback");
        assert!(
            (dot_x - face_x).abs() < 1.0,
            "dot centred in the 20 px slot: dot centre {dot_x} vs face centre {face_x}"
        );
        assert!(r.find("avatar/gone-bot/20").is_none());
    }

    #[test]
    fn chat_delete_arms_before_it_deletes() {
        assert_eq!(chat_delete_action(None, "s1"), DeleteAction::Arm);
        assert_eq!(chat_delete_action(Some("s1"), "s1"), DeleteAction::Confirm);
        assert_eq!(chat_delete_action(Some("s2"), "s1"), DeleteAction::Arm);
        let mut s = demo_state();
        s.clock_t = 10.0;
        press_chat_delete(&mut s, "demo-launch");
        assert_eq!(s.confirm_delete.as_deref(), Some("demo-launch"));
        assert!(
            s.session("demo-launch").is_some(),
            "first press only arms — nothing deleted yet"
        );
        press_chat_delete(&mut s, "demo-launch");
        assert!(s.confirm_delete.is_none());
        // SB-C2: the confirm defers — the row survives locally as a
        // pending delete with a 5s deadline, and no flush happens early.
        assert!(
            s.session("demo-launch").is_some(),
            "second press parks a pending delete — session still here"
        );
        assert_eq!(
            s.pending_delete_chats.get("demo-launch"),
            Some(&chat_delete_deadline(10.0))
        );
        assert!(!flush_expired_chat_deletes(
            &mut s,
            chat_delete_deadline(10.0) - 0.1
        ));
        assert!(s.session("demo-launch").is_some(), "window still open");
        // Undo inside the window cancels locally and resurrects the row.
        assert!(undo_chat_delete(&mut s, "demo-launch"));
        assert!(s.pending_delete_chats.is_empty());
        assert!(!undo_chat_delete(&mut s, "demo-launch"), "nothing to undo");
        assert!(s.session("demo-launch").is_some(), "undo restored the row");
        assert!(
            !flush_expired_chat_deletes(&mut s, 999.0),
            "cancelled stays kept"
        );
        // Re-confirm and let the window expire: the poll flush deletes.
        press_chat_delete(&mut s, "demo-launch");
        press_chat_delete(&mut s, "demo-launch");
        assert!(flush_expired_chat_deletes(
            &mut s,
            chat_delete_deadline(10.0)
        ));
        assert!(s.pending_delete_chats.is_empty());
        assert!(
            s.session("demo-launch").is_none(),
            "flush at deadline deletes"
        );
    }

    #[test]
    fn expired_chat_deletes_are_sorted_and_window_is_pure() {
        assert_eq!(
            chat_delete_deadline(2.5),
            2.5 + CHAT_DELETE_UNDO_WINDOW_SECS
        );
        let pending: HashMap<String, f64> = [
            ("b".to_string(), 3.0),
            ("a".to_string(), 9.0),
            ("c".to_string(), 1.0),
        ]
        .into_iter()
        .collect();
        assert_eq!(expired_chat_deletes(&pending, 0.5), Vec::<String>::new());
        assert_eq!(
            expired_chat_deletes(&pending, 3.0),
            vec!["b".to_string(), "c".to_string()]
        );
        assert_eq!(
            expired_chat_deletes(&pending, 9.0),
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );
    }

    #[test]
    fn thinking_label_counts_elapsed_from_stamp() {
        assert_eq!(thinking_label("Working", None, 5.0), "Working");
        assert_eq!(thinking_label("Working", Some(10.0), 12.7), "Working · 2s");
        assert_eq!(thinking_label("Writing", Some(10.0), 9.0), "Writing · 0s");
    }

    #[test]
    fn retry_press_sets_the_reconnect_flag() {
        let mut s = demo_state();
        assert!(!s.reconnect.load(Ordering::SeqCst));
        request_reconnect(&mut s);
        assert!(s.reconnect.load(Ordering::SeqCst));
    }

    #[test]
    fn approving_the_seeded_card_dismisses_it() {
        let mut r = rt();
        r.frame(0.0);
        // The approval card is keyed by its id.
        assert!(r.find("approval/demo-approval").is_some());
        let mut st = std::mem::replace(&mut r.state, demo_state());
        approve(&mut st, "demo-approval", "approve_once", "demo-launch");
        r.state = st;
        r.frame(1.0 / 60.0);
        assert!(r.state.cur().unwrap().approvals.is_empty());
    }

    #[test]
    fn for_session_button_only_when_session_approvable() {
        fn set_approvable(s: &mut State, approvable: bool) {
            if let Some(ses) = s.session_mut("demo-launch")
                && let Some(a) = ses.approvals.first_mut()
            {
                // Real (non-demo) card: protocol decisions, no demo labels.
                a.primary = None;
                a.secondary = None;
                a.session_approvable = approvable;
            }
        }
        let mut r = rt();
        r.frame(0.0);
        assert!(r.find("approval/demo-approval").is_some(), "approval card");
        // Not session-approvable (MCP management, secret-carrying calls): the
        // daemon would ignore "For session", so the card must not offer it.
        r.update(|s, _| set_approvable(s, false));
        r.frame(1.0 / 60.0);
        assert!(
            r.find("approval-primary").is_some(),
            "approve once still offered"
        );
        assert!(r.find("approval-deny").is_some(), "deny still offered");
        assert!(
            r.find("approval-session").is_none(),
            "For session must be absent for non-approvable calls"
        );
        // Session-approvable: the button is there.
        r.update(|s, _| set_approvable(s, true));
        r.frame(1.0 / 60.0);
        assert!(
            r.find("approval-session").is_some(),
            "For session offered for approvable calls"
        );
    }

    #[test]
    fn session_button_label_shows_the_pattern_truncated() {
        assert_eq!(session_button_label(None), "For session");
        assert_eq!(session_button_label(Some("")), "For session");
        assert_eq!(
            session_button_label(Some("cargo test")),
            "For session · cargo test"
        );
        // A long exact-match interpreter command is cut at ~32 chars.
        let long = "python3 very/long/path/to/some/script.py --with-many-flags and arguments";
        let label = session_button_label(Some(long));
        assert!(
            label.starts_with("For session · python3 very/long/path/to/some/s"),
            "{label}"
        );
        assert!(label.ends_with('…'), "{label}");
        assert!(
            label.chars().count() <= "For session · ".chars().count() + 33,
            "{label}"
        );
    }

    fn rt_at(w: f32, h: f32) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(demo_state(), view, (w, h), env);
        r.poll = Some(poll);
        r
    }

    /// Rect containment: `inner` inside `outer` (1pt slack).
    fn assert_inside(inner: [f32; 4], outer: [f32; 4], what: &str) {
        assert!(
            inner[0] >= outer[0] - 1.0
                && inner[1] >= outer[1] - 1.0
                && inner[0] + inner[2] <= outer[0] + outer[2] + 1.0
                && inner[1] + inner[3] <= outer[1] + outer[3] + 1.0,
            "{what} {inner:?} escapes {outer:?}"
        );
    }

    #[test]
    fn approval_buttons_stay_inside_card_at_900_and_1280() {
        // UI-wave-B item 1: the buttons row wraps and the session pill
        // truncates, so Deny can never paint outside the card (900pt
        // probe: Deny at x933 in a 900pt window).
        for (w, h) in [(900.0f32, 600.0f32), (1280.0, 800.0)] {
            let mut r = rt_at(w, h);
            r.frame(0.0);
            r.update(|s, _| {
                if let Some(ses) = s.session_mut("demo-launch") {
                    if let Some(a) = ses.approvals.first_mut() {
                        a.session_approvable = true;
                        a.secondary = None;
                        a.session_pattern = Some("/very/long/deploy/path/segment/".repeat(6));
                    }
                }
            });
            settle_frames(&mut r, 10);
            let card = keyed_rect(&r, "approval/demo-approval").expect("approval card");
            for key in ["approval-primary", "approval-session", "approval-deny"] {
                let b = keyed_rect(&r, key).unwrap_or_else(|| panic!("{key} at {w}x{h}"));
                assert_inside(b, card, &format!("{key} at {w}x{h}"));
                assert!(b[0] + b[2] <= w + 1.0, "{key} past window: {b:?}");
            }
        }
    }

    #[test]
    fn usage_panel_scrolls_within_window_at_600() {
        // Item 5: panel capped by window height, body scrolls — the
        // monthly Go row is inside the window after scrolling down.
        use serde_json::json;
        let mut r = rt_at(900.0, 600.0);
        seed_live_usage(&mut r.state);
        apply_message(
            &mut r.state,
            &json!({"type":"go_usage","req_id":"g1","windows":[
                {"key":"rolling","percent":23.0,"status":"ok","resets_at":"2026-12-09T10:00:00Z"},
                {"key":"weekly","percent":61.0,"status":"ok","resets_at":"2026-12-14T00:00:00Z"},
                {"key":"monthly","percent":74.0,"status":"ok","resets_at":null}],
                "fetched_at_ms":1767225600000i64,"error":null,"message":null}),
        );
        open_panel(&mut r.state, USAGE_PANEL_KEY);
        r.frame(0.0);
        settle_frames(&mut r, 10);
        let panel = keyed_rect(&r, "usage-panel").expect("usage panel");
        assert_inside(panel, [0.0, 0.0, 900.0, 600.0], "usage panel at 900x600");
        assert!(has_key(&r, "usage-body-scroll"), "usage body scrolls");
        assert!(has_key(&r, "usage-row-go-monthly"), "monthly row in tree");
        wheel_settled(&mut r, "usage-body-scroll", -800.0, 6);
        let monthly = keyed_rect(&r, "usage-row-go-monthly").expect("monthly row");
        assert_inside(
            monthly,
            [0.0, 0.0, 900.0, 600.0],
            "monthly row after scroll",
        );
        assert_inside(monthly, panel, "monthly row inside panel");
    }

    #[test]
    fn models_panel_scrolls_with_footer_pinned_at_600() {
        // Item 6: 14 models at 600pt — the list scrolls inside a capped
        // card and the selection-summary footer stays in the window.
        let mut r = rt_at(900.0, 600.0);
        r.frame(0.0);
        r.update(|s, _| {
            s.models = (0..14)
                .map(|i| ModelEntry {
                    id: format!("model-{i}"),
                    efforts: vec!["high".into()],
                    reasoning: true,
                    context: Some(1_000_000),
                    has_metadata: true,
                })
                .collect();
            open_panel(s, MODELS_PANEL_KEY);
        });
        settle_frames(&mut r, 10);
        let panel = keyed_rect(&r, "models-panel").expect("models panel");
        assert_inside(panel, [0.0, 0.0, 900.0, 600.0], "models panel at 900x600");
        assert!(has_key(&r, "models-list-scroll"), "list scrolls");
        let footer = keyed_rect(&r, "models-selection-summary").expect("footer summary");
        assert_inside(footer, [0.0, 0.0, 900.0, 600.0], "footer pinned in window");
        wheel_settled(&mut r, "models-list-scroll", -800.0, 6);
        let last = keyed_rect(&r, "model-item/model-13").expect("last model row");
        assert_inside(last, [0.0, 0.0, 900.0, 600.0], "last row after scroll");
    }

    #[test]
    fn model_search_long_query_stays_inside_field() {
        // Item 7: the single-line search field scrolls sideways under
        // the caret (`single_line`) instead of painting past the panel.
        let mut r = rt_at(900.0, 600.0);
        r.frame(0.0);
        r.update(|s, _| {
            s.models = vec![ModelEntry {
                id: "kimi-k3".into(),
                efforts: vec![],
                reasoning: true,
                context: Some(1_000_000),
                has_metadata: true,
            }];
            open_panel(s, MODELS_PANEL_KEY);
            s.model_query = TextEdit::new(format!("zzz-no-match-{}", "q".repeat(120)));
        });
        settle_frames(&mut r, 10);
        let panel = keyed_rect(&r, "models-panel").expect("models panel");
        let field = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("model-search") && !e.exiting)
            .expect("search field");
        assert_inside(field.rect, panel, "search field inside panel");
        assert!(
            field.visible[0] + field.visible[2] <= 900.0 + 1.0,
            "field visible rect in window: {:?}",
            field.visible
        );
        assert!(
            field.text_size.is_none_or(|ts| ts[0] > field.rect[2]),
            "long query overflows internally (side scroll), field rect stays"
        );
    }

    #[test]
    fn error_note_ellipsises_inside_banner_at_900() {
        // Item 8: the transient banner text truncates inside its row.
        let mut r = rt_at(900.0, 600.0);
        r.frame(0.0);
        r.update(|s, _| {
            s.error_note =
                "connection refused while dialing the very long daemon address ".repeat(6);
        });
        settle_frames(&mut r, 10);
        let banner = keyed_rect(&r, "error-note").expect("error banner");
        assert_inside(banner, [0.0, 0.0, 900.0, 600.0], "banner in window");
        let txt = r
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.starts_with("wotd:")))
            .expect("banner text");
        assert_inside(txt.rect, banner, "banner text inside row");
        assert!(txt.truncate && txt.text_cut, "banner text ellipsised");
    }

    #[test]
    fn composer_placeholder_one_line_with_long_model_label_at_900() {
        // Item 9: with an over-long armed model label the placeholder
        // (and the bar) stay one line tall at 900pt; the label chip
        // truncates instead of squeezing the field to words-per-line.
        let mut r = rt_at(900.0, 600.0);
        r.frame(0.0);
        r.update(|s, _| {
            s.draft_model = Some(format!("probe-model-{}", "m".repeat(80)));
        });
        settle_frames(&mut r, 10);
        let bar = keyed_rect(&r, "composer-bar").expect("composer bar");
        assert!(
            bar[3] < 75.0,
            "one-line bar at 900 (placeholder not wrapping): h={}",
            bar[3]
        );
        let label = keyed_rect(&r, "composer-model-label").expect("model label chip");
        assert_inside(label, bar, "model label inside bar");
        let field = keyed_rect(&r, "composer").expect("composer field");
        assert!(field[2] > 120.0, "field keeps usable width: {field:?}");
    }

    #[test]
    fn approval_long_command_wraps_inside_card() {
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                if let Some(a) = ses.approvals.first_mut() {
                    // Screenshot report: a long bash command as line 1,
                    // plus a long subtitle and a >28-char unbroken token.
                    a.summary = "$ date; echo \"---\"; readlink /etc/localtime 2>/dev/null; \
                        echo \"---\"; defaults read -g AppleLocale 2>/dev/null; \
                        defaults read -g AppleInterfaceStyle; \
                        cat /private/var/folders/ty/zbd319w909zcscmsq7ghjm3r0000gn/T/opencode/very-long-output.json\n\
                        Working directory /Users/testuser/workspace/sheys-wot-ui-revamp/apps/desktop/src/main.rs \
                        with the whole approval summary rendered in full for the user to check before it runs"
                        .into();
                }
            }
        });
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("approval/demo-approval").is_some(), "approval card");
        assert!(
            r.find("approval-title/demo-approval").is_some(),
            "title goes through wrap_text"
        );
        assert!(
            r.find("approval-title/demo-approval-p0").is_some(),
            "title paragraph row"
        );
        assert!(
            r.find("approval-subtitle/demo-approval").is_some(),
            "subtitle goes through wrap_text"
        );
        // Multi-line: the title is taller than even two 16.5px lines.
        let title = rect_of(&r, "approval-title/demo-approval");
        assert!(
            title[3] > 2.0 * 16.5,
            "long title wraps to multiple rows, height {}",
            title[3]
        );
        // Nothing in the card subtree crosses the card's right edge.
        let card = rect_of(&r, "approval/demo-approval");
        let card_right = card[0] + card[2];
        let els = r.elements();
        let subtree = els
            .iter()
            .filter(|e| {
                !e.exiting
                    && e.path
                        .replace("%2F", "/")
                        .contains("approval/demo-approval")
            })
            .count();
        assert!(
            subtree > 10,
            "approval subtree measured: {subtree} elements"
        );
        let offenders: Vec<String> = els
            .into_iter()
            .filter(|e| !e.exiting)
            .filter(|e| {
                e.path
                    .replace("%2F", "/")
                    .contains("approval/demo-approval")
            })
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
            "approval subtree overflows card right edge {card_right}: {offenders:?}"
        );
    }

    #[test]
    fn io_loop_eof_before_hello_backs_off() {
        use std::os::unix::net::UnixListener;
        use std::sync::atomic::AtomicUsize;
        let sock =
            std::env::temp_dir().join(format!("wot-desktop-io-probe-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();
        listener.set_nonblocking(true).unwrap();
        let accepts = std::sync::Arc::new(AtomicUsize::new(0));
        let acc = accepts.clone();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        std::thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((s, _)) => {
                        acc.fetch_add(1, Ordering::SeqCst);
                        drop(s);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2))
                    }
                    Err(_) => break,
                }
            }
        });
        let inbox = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
        let writer = std::sync::Arc::new(std::sync::Mutex::new(None));
        let reconnect = std::sync::Arc::new(AtomicBool::new(false));
        std::thread::spawn(move || {
            io_loop_at(sock, inbox, writer, std::sync::Arc::new(|| {}), reconnect);
        });
        std::thread::sleep(Duration::from_millis(1500));
        stop.store(true, Ordering::SeqCst);
        let n = accepts.load(Ordering::SeqCst);
        assert!(
            n < 20,
            "io_loop redialled {n} times in 1.5s against accept-and-close server (busy loop, no backoff)"
        );
    }

    #[test]
    fn chat_delete_flush_offline_keeps_pending_until_sent() {
        let mut s = demo_state();
        s.demo = false;
        s.connected = false;
        assert!(s.session("demo-launch").is_some());
        defer_chat_delete(&mut s, "demo-launch", 0.0);
        assert!(flush_expired_chat_deletes(&mut s, 99.0));
        // send_op had no writer (offline), so the delete op was not
        // sent: the pending entry must survive for the next tick's
        // retry (memory flush requeues the same way) instead of the
        // row being dropped locally with the op never sent.
        assert!(
            s.pending_delete_chats.contains_key("demo-launch"),
            "pending delete discarded although delete_chat op could not be sent (offline)"
        );
    }

    #[test]
    fn centre_bot_menu_toggles_closes_on_new_chat_and_renders() {
        let mut s = demo_state();
        assert!(
            !s.expanded.contains(CENTRE_BOT_MENU_KEY),
            "closed by default"
        );
        assert!(toggle_expanded_key(&mut s, CENTRE_BOT_MENU_KEY));
        assert!(s.expanded.contains(CENTRE_BOT_MENU_KEY));
        assert!(!toggle_expanded_key(&mut s, CENTRE_BOT_MENU_KEY));
        toggle_expanded_key(&mut s, CENTRE_BOT_MENU_KEY);
        new_chat(&mut s);
        assert!(
            !s.expanded.contains(CENTRE_BOT_MENU_KEY),
            "a new draft starts with the menu closed"
        );
        // Rendered in draft state: the pill, and its menu only when open.
        let mut st = demo_state();
        st.sel = Sel::Draft;
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(st, view, (1280.0, 800.0), env);
        r.poll = Some(poll);
        r.frame(0.0);
        assert!(r.find("centre-bot-pill").is_some(), "centre dropdown pill");
        assert!(
            r.find("centre-bot-item/launch-bot").is_none(),
            "menu items absent while closed"
        );
        // Press the pill: menu opens; press an item: draft bot switches
        // and the menu closes.
        let (x, y) = r.find("centre-bot-pill").expect("pill pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "pill press opens the menu"
        );
        let (x, y) = r
            .find("centre-bot-item/data-bot")
            .expect("data-bot menu item");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.draft_bot, "data-bot");
        assert_eq!(r.state.selected_bot, "data-bot");
        assert!(
            !r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "item press closes the menu"
        );
    }

    #[test]
    fn centre_pill_aligns_with_new_chat_row() {
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        let mut r = rt();
        r.frame(0.0);
        for _ in 0..5 {
            r.frame(1.0 / 60.0);
        }
        // Started session (demo launch): the overlay pill's centre sits
        // on the sidebar "+ New chat" row's centreline. Pin top −6
        // (was 10, 16px low) puts the 32px pill at y50 — 6px above the
        // stream wrap's top (56), over the empty header strip.
        let pill = rect_of(&r, "centre-bot-pill");
        let btn = rect_of(&r, "new-chat-btn");
        let stream = rect_of(&r, "stream-wrap");
        let pill_cy = pill[1] + pill[3] / 2.0;
        let btn_cy = btn[1] + btn[3] / 2.0;
        assert!(
            (pill_cy - btn_cy).abs() <= 1.0,
            "pill centre-y {pill_cy} aligns with New chat centre-y {btn_cy}: pill {pill:?} btn {btn:?}"
        );
        assert!(
            pill[1] >= 0.0 && pill[1] < stream[1],
            "negative pin paints above the stream wrap, inside the window: pill {pill:?} stream {stream:?}"
        );
        // Paint order: the pill lists after header and stream wrap, so
        // it draws (and hits) above both despite the header overlap.
        let els = r.elements();
        let pos = |key: &str| {
            els.iter()
                .position(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .unwrap_or_else(|| panic!("{key} in element order"))
        };
        assert!(
            pos("centre-bot-pill") > pos("header") && pos("centre-bot-pill") > pos("stream-wrap"),
            "pill paints above header and transcript"
        );
        // Started session: the pill is static. A press at its aligned
        // centre opens nothing — no chevron, menu or items, ever.
        assert!(
            r.find("centre-bot-chevron").is_none(),
            "no chevron on a started session's pill"
        );
        let (x, y) = (pill[0] + pill[2] / 2.0, pill_cy);
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            !r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "press at the aligned centre opens no menu in a session"
        );
        assert!(r.find("centre-bot-menu").is_none(), "no menu card");
        assert!(
            r.find("centre-bot-item/launch-bot").is_none(),
            "no menu items"
        );
        assert!(
            r.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("centre-bot-pill") && !e.exiting),
            "static pill still present after the press"
        );
    }

    fn jobs_rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .map(|e| e.rect)
            .unwrap_or_else(|| panic!("element {key} present"))
    }

    fn jobs_centre_x(rect: [f32; 4]) -> f32 {
        rect[0] + rect[2] / 2.0
    }

    fn jobs_click(r: &mut Runtime<State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        // Let the docked column's relayout settle (the flex allocation
        // lands at once, content re-measures over the next frames).
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn docked_rail_narrows_chat_column_and_close_restores_layout() {
        let mut r = rt();
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("jobs-rail").is_none(), "rail closed at start");
        assert!(!r.state.jobs.rail_open, "rail state closed by default");
        let sidebar_closed = jobs_rect_of(&r, "sidebar");
        // Main-pane column bounds are derived from the allocated row
        // (sidebar + 1px divider .. window/rail edge): the kit reports a
        // grow child's rect at its measured content width, not its flex
        // allocation, so allocation is what the sibling rects prove.
        let main_left = sidebar_closed[0] + sidebar_closed[2] + 1.0;
        let main_closed_centre = (main_left + 1280.0) / 2.0;
        let composer_closed = jobs_rect_of(&r, "composer-bar");
        // Closed: the composer centres on the (full) main pane.
        assert!(
            (jobs_centre_x(composer_closed) - main_closed_centre).abs() < 2.0,
            "closed composer centred in main: composer {composer_closed:?} centre {main_closed_centre}"
        );
        // Open via the real chat-header monitor toggle.
        jobs_click(&mut r, "jobs-rail-toggle");
        assert!(r.state.jobs.rail_open, "toggle opens the rail");
        let rail = jobs_rect_of(&r, "jobs-rail");
        // Allocated main column: sidebar+divider .. rail-divider.
        let main_open_right = rail[0] - 1.0;
        let main_open_centre = (main_left + main_open_right) / 2.0;
        let sidebar_open = jobs_rect_of(&r, "sidebar");
        let composer_open = jobs_rect_of(&r, "composer-bar");
        let pill_open = jobs_rect_of(&r, "centre-bot-pill");
        let stream_open = jobs_rect_of(&r, "stream-wrap");
        // Docked third column: 300px, right edge on the window edge, a 1px
        // divider between main and rail; sidebar untouched.
        assert!((rail[2] - 300.0).abs() < 1.0, "rail width 300: {rail:?}");
        assert!(
            (rail[0] + rail[2] - 1280.0).abs() < 1.0,
            "rail right edge on window edge: {rail:?}"
        );
        assert!(
            (rail[0] - main_open_right - 1.0).abs() < 1.5,
            "divider between main and rail: main right {main_open_right} rail {rail:?}"
        );
        assert_eq!(sidebar_open, sidebar_closed, "sidebar unmoved");
        // Chat column narrowed into the middle: composer and transcript
        // sit wholly inside the (smaller) main pane and re-centre on it.
        assert!(
            composer_open[0] >= main_left - 0.5
                && composer_open[0] + composer_open[2] <= main_open_right + 0.5,
            "composer inside chat column: composer {composer_open:?} column {main_left}..{main_open_right}"
        );
        assert!(
            (jobs_centre_x(composer_open) - main_open_centre).abs() < 2.0,
            "open composer centred in narrowed main: composer {composer_open:?} centre {main_open_centre}"
        );
        assert!(
            (jobs_centre_x(pill_open) - main_open_centre).abs() < 2.0,
            "centre pill centred in narrowed main: pill {pill_open:?} centre {main_open_centre}"
        );
        assert!(
            stream_open[0] >= main_left - 0.5
                && stream_open[0] + stream_open[2] <= main_open_right + 0.5,
            "transcript inside chat column: stream {stream_open:?} column {main_left}..{main_open_right}"
        );
        // The column really narrowed (composer centre moved left ~150px).
        assert!(
            jobs_centre_x(composer_closed) - jobs_centre_x(composer_open) > 100.0,
            "composer shifted left into middle column"
        );
        // L1 reference anatomy is mounted.
        assert!(r.find("jobs-rail-preview").is_some(), "preview card");
        assert!(r.find("jobs-rail-job/j1").is_some(), "routines rows");
        assert!(r.find("jobs-rail-new").is_some(), "+ New routine footer");
        // Footer pill carries the standard pill-button height token (the
        // same metrics `pill_button` reads), not a one-off size.
        let new_btn = jobs_rect_of(&r, "jobs-rail-new");
        assert!(
            (new_btn[3] - PILL_BUTTON_HEIGHT).abs() < 1.0,
            "+ New routine height is the standard pill height: {new_btn:?}"
        );
        // X in the rail header closes it and layout returns to today's main.
        jobs_click(&mut r, "jobs-rail-close");
        assert!(!r.state.jobs.rail_open, "X closes the rail");
        r.frame(1.0 / 60.0);
        assert!(r.find("jobs-rail").is_none(), "rail unmounted when closed");
        let composer_back = jobs_rect_of(&r, "composer-bar");
        assert!(
            (composer_back[0] - composer_closed[0]).abs() < 2.0
                && (composer_back[2] - composer_closed[2]).abs() < 2.0,
            "composer restored to closed layout: {composer_back:?} vs {composer_closed:?}"
        );
        assert!(
            (jobs_centre_x(composer_back) - main_closed_centre).abs() < 2.0,
            "composer centre = main-pane centre when closed"
        );
    }

    #[test]
    fn docked_rail_on_jobs_page_keeps_table_actions_visible() {
        let mut r = rt();
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        r.state.page = Page::Jobs;
        jobs_page::show_rail_scene(&mut r.state, 1, None, None);
        for _ in 0..3 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.state.jobs.rail_open && r.state.page == Page::Jobs);
        let rail = jobs_rect_of(&r, "jobs-rail");
        let sidebar = jobs_rect_of(&r, "sidebar");
        // Allocated main column (see the Chat docked test): sidebar+divider
        // .. rail-divider. The table squeezes inside it; Actions are
        // narrowed to, never covered by the rail.
        let main_left = sidebar[0] + sidebar[2] + 1.0;
        let main_right = rail[0] - 1.0;
        let table = jobs_rect_of(&r, "jobs-table");
        let actions = jobs_rect_of(&r, "jobs-row-actions/j1");
        let actions2 = jobs_rect_of(&r, "jobs-row-actions/j2");
        assert!((rail[2] - 300.0).abs() < 1.0, "rail width 300: {rail:?}");
        assert!(
            (rail[0] - main_right - 1.0).abs() < 1.5,
            "rail docked after main, not over it: main right {main_right} rail {rail:?}"
        );
        for (label, a) in [("j1", actions), ("j2", actions2)] {
            assert!(
                a[0] + a[2] <= main_right + 0.5,
                "{label} Actions inside main pane: {a:?} main right {main_right}"
            );
            assert!(
                a[0] + a[2] < rail[0] - 0.5,
                "{label} Actions not covered by rail: {a:?} rail {rail:?}"
            );
            assert!(
                a[0] >= main_left - 0.5,
                "{label} Actions start inside main pane: {a:?}"
            );
        }
        assert!(
            table[0] + table[2] <= main_right + 0.5,
            "table inside main pane: {table:?} main right {main_right}"
        );
    }

    #[test]
    fn rail_gear_opens_jobs_then_closes_rail_and_monitor_reopens() {
        let mut r = rt();
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.page, Page::Chat, "starts on Chat");
        // Open the rail from Chat via the header monitor toggle.
        jobs_click(&mut r, "jobs-rail-toggle");
        assert!(r.state.jobs.rail_open, "monitor opens the rail");
        assert!(r.find("jobs-rail-gear").is_some(), "gear in rail header");
        // First gear press (not on Jobs): navigate to Jobs, rail stays open.
        jobs_click(&mut r, "jobs-rail-gear");
        assert_eq!(r.state.page, Page::Jobs, "gear navigates to Jobs");
        assert!(r.state.jobs.rail_open, "rail stays open beside Jobs");
        let rail = jobs_rect_of(&r, "jobs-rail");
        assert!((rail[2] - 300.0).abs() < 1.0, "rail rect present: {rail:?}");
        let table_open = jobs_rect_of(&r, "jobs-table");
        // Second gear press (already on Jobs): close the rail, stay on Jobs.
        jobs_click(&mut r, "jobs-rail-gear");
        assert_eq!(r.state.page, Page::Jobs, "still on Jobs after close");
        assert!(!r.state.jobs.rail_open, "second gear press closes the rail");
        assert!(r.find("jobs-rail").is_none(), "rail unmounted when closed");
        let table_closed = jobs_rect_of(&r, "jobs-table");
        assert!(
            table_closed[2] > table_open[2] + 200.0,
            "main column back to full width: open {table_open:?} closed {table_closed:?}"
        );
        // Monitor toggle (Jobs header) reopens the rail.
        jobs_click(&mut r, "jobs-rail-toggle");
        assert_eq!(r.state.page, Page::Jobs, "monitor keeps Jobs page");
        assert!(r.state.jobs.rail_open, "monitor reopens the rail");
        assert!(r.find("jobs-rail").is_some(), "rail remounted");
    }

    #[test]
    fn rail_row_clicks_drill_l1_l2_l3_and_back() {
        let mut r = rt();
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        jobs_click(&mut r, "jobs-rail-toggle");
        assert_eq!(r.state.jobs.rail_level, 1);
        assert!(r.find("jobs-rail-preview").is_some(), "preview card at L1");
        assert!(r.find("jobs-rail-running/r1").is_some(), "running pinned");
        // L1 -> L2 (agent job) -> L3 (agent run: report + Open transcript).
        jobs_click(&mut r, "jobs-rail-job/j1");
        assert_eq!(r.state.jobs.rail_level, 2, "job row drills to runs");
        assert!(r.find("jobs-rail-run/r3").is_some(), "runs listed");
        jobs_click(&mut r, "jobs-rail-run/r3");
        assert_eq!(r.state.jobs.rail_level, 3, "run row drills to detail");
        assert!(
            r.find("jobs-rail-open-transcript").is_some(),
            "agent L3 has Open transcript"
        );
        assert!(r.find("jobs-rail-report").is_some(), "agent report shown");
        // Back out to L1, then the script path L1 -> L2 -> L3.
        jobs_click(&mut r, "jobs-rail-back-runs");
        assert_eq!(r.state.jobs.rail_level, 2);
        jobs_click(&mut r, "jobs-rail-back-routines");
        assert_eq!(r.state.jobs.rail_level, 1);
        jobs_click(&mut r, "jobs-rail-job/j2");
        assert_eq!(r.state.jobs.rail_level, 2);
        jobs_click(&mut r, "jobs-rail-run/r2");
        assert_eq!(r.state.jobs.rail_level, 3);
        assert!(r.find("jobs-rail-script-block").is_some(), "script shown");
        assert!(r.find("jobs-rail-output").is_some(), "output shown");
        assert!(r.find("jobs-rail-copy/r2").is_some(), "real Copy present");
    }

    #[test]
    fn rail_l3_cancel_only_for_runs_with_a_session() {
        // Preset before the first frame (like the demo scenes): external
        // state mutation alone does not force a Runtime rebuild.
        // Agent run r1 is running and has a transcript session: Cancel and
        // Open transcript both offered.
        let mut r = rt();
        jobs_page::show_rail_scene(&mut r.state, 3, Some("j1"), Some("r1"));
        r.frame(0.0);
        for _ in 0..3 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.find("jobs-rail-cancel/r1").is_some(),
            "running agent run offers Cancel"
        );
        assert!(r.find("jobs-rail-open-transcript").is_some());
        // Script run r2 (no session), forced running: backend CancelRun
        // always fails for script runs, so no Cancel anywhere — not in
        // L3, and the L1 preview action is View run only.
        let mut r = rt();
        jobs_page::show_rail_scene(&mut r.state, 3, Some("j2"), Some("r2"));
        if let Some(run) = r.state.jobs.runs.iter_mut().find(|x| x.id == "r2") {
            run.status = "running".to_string();
            run.finished_ms = None;
        }
        r.frame(0.0);
        for _ in 0..3 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.find("jobs-rail-cancel/r2").is_none(),
            "no Cancel for a running script run at L3"
        );
        assert!(r.find("jobs-rail-script-block").is_some(), "script shown");
        assert!(r.find("jobs-rail-output").is_some(), "output shown");
        // Same script run at L1: preview offers View run, never Cancel.
        let mut r = rt();
        jobs_page::show_rail_scene(&mut r.state, 1, None, None);
        if let Some(run) = r.state.jobs.runs.iter_mut().find(|x| x.id == "r2") {
            run.status = "running".to_string();
            run.finished_ms = None;
        }
        if let Some(run) = r.state.jobs.runs.iter_mut().find(|x| x.id == "r1") {
            run.status = "succeeded".to_string();
        }
        r.frame(0.0);
        for _ in 0..3 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("jobs-rail-preview").is_some(), "preview card");
        assert!(
            r.find("jobs-rail-cancel/r2").is_none(),
            "no Cancel for a script run at L1/preview"
        );
    }

    #[test]
    fn bot_switch_resets_rail_selection() {
        let mut r = rt();
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        jobs_page::show_rail_scene(&mut r.state, 3, Some("j1"), Some("r3"));
        for _ in 0..3 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.jobs.rail_level, 3);
        assert_eq!(r.state.jobs.selected_job.as_deref(), Some("j1"));
        // Real sidebar bot switch: poll sees the display-bot change and
        // resets the drill before refetching for the new wot.
        jobs_click(&mut r, "botrow/data-bot");
        assert_eq!(r.state.draft_bot, "data-bot");
        assert_eq!(r.state.jobs.selected_job, None, "job selection cleared");
        assert_eq!(r.state.jobs.selected_run, None, "run selection cleared");
        assert_eq!(r.state.jobs.rail_level, 1, "drill back at routines");
        assert!(r.state.jobs.rail_open, "rail itself stays open");
        assert!(
            r.find("jobs-rail-l1").is_some(),
            "rail renders the new wot's routines level"
        );
    }

    #[test]
    fn jobs_table_actions_stay_in_main_at_900px_with_rail_open() {
        // Minimum window (900x600) with the docked rail open: sidebar 260 +
        // main + divider + rail 300 leaves a ~338px main column. Every
        // row's Actions (Run/Pause/Delete pills) must stay inside it —
        // columns squeeze/truncate, Actions are never covered or hidden.
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(demo_state(), view, (900.0, 600.0), env);
        r.poll = Some(poll);
        r.state.page = Page::Jobs;
        jobs_page::show_rail_scene(&mut r.state, 1, None, None);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        let rail = jobs_rect_of(&r, "jobs-rail");
        let sidebar = jobs_rect_of(&r, "sidebar");
        let main_left = sidebar[0] + sidebar[2] + 1.0;
        let main_right = rail[0] - 1.0;
        assert!((rail[2] - 300.0).abs() < 1.0, "rail stays 300px: {rail:?}");
        assert!(
            (rail[0] + rail[2] - 900.0).abs() < 1.0,
            "rail right edge on 900px window edge: {rail:?}"
        );
        for jid in ["j1", "j2", "j3", "j4"] {
            for key in [
                format!("jobs-row-actions/{jid}"),
                format!("jobs-row-run/{jid}"),
                format!("jobs-row-toggle/{jid}"),
                format!("jobs-row-delete/{jid}"),
            ] {
                let a = jobs_rect_of(&r, &key);
                assert!(
                    a[0] >= main_left - 0.5 && a[0] + a[2] <= main_right + 0.5,
                    "{key} inside main column {main_left}..{main_right}: {a:?}"
                );
            }
            let table = jobs_rect_of(&r, "jobs-table");
            assert!(
                table[0] + table[2] <= main_right + 0.5,
                "table inside main column {main_left}..{main_right}: {table:?}"
            );
        }
    }

    #[test]
    fn centre_pill_session_selection_is_noop() {
        // Session bot is fixed once started and the pill is static
        // there: selecting any bot (current or another) stays in the
        // session and repoints nothing — no draft is created.
        let mut s = demo_state();
        assert!(matches!(s.sel, Sel::Session(_)), "demo starts in a session");
        let sel_before = s.sel.clone();
        s.expanded.insert(CENTRE_BOT_MENU_KEY.to_string());
        select_centre_bot(&mut s, "launch-bot");
        assert_eq!(s.sel, sel_before, "same bot keeps the session");
        assert!(
            !s.expanded.contains(CENTRE_BOT_MENU_KEY),
            "same-bot press just closes the menu"
        );
        s.expanded.insert(CENTRE_BOT_MENU_KEY.to_string());
        select_centre_bot(&mut s, "data-bot");
        assert_eq!(s.sel, sel_before, "other bot stays in the session");
        assert_eq!(s.draft_bot, "launch-bot", "next-chat bot unmoved");
        assert_eq!(s.selected_bot, "launch-bot", "selected bot unmoved");
        assert!(
            !s.expanded.contains(CENTRE_BOT_MENU_KEY),
            "other-bot press just closes the menu"
        );
        assert!(
            s.session("demo-launch")
                .is_some_and(|x| x.bot == "launch-bot"),
            "the started session keeps its bot"
        );
        // Toggle is likewise a no-op outside a draft.
        toggle_centre_menu(&mut s);
        assert!(
            !s.expanded.contains(CENTRE_BOT_MENU_KEY),
            "pill toggle cannot open the menu in a session"
        );
        // In draft, selection just repoints the next chat's bot.
        s.sel = Sel::Draft;
        select_centre_bot(&mut s, "data-bot");
        assert_eq!(s.sel, Sel::Draft);
        assert_eq!(s.draft_bot, "data-bot");
        assert_eq!(s.selected_bot, "data-bot");
        select_centre_bot(&mut s, "media-bot");
        assert_eq!(s.draft_bot, "media-bot");
    }

    #[test]
    fn centre_pill_interactive_only_in_draft() {
        // Presence is read off the element tree (not `r.find`, which
        // only sees pressable elements — a static pill has no press).
        fn present(r: &Runtime<State>, key: &str) -> bool {
            r.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some(key) && !e.exiting)
        }
        fn any_item(r: &Runtime<State>) -> bool {
            r.elements().iter().any(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("centre-bot-item/"))
            })
        }
        fn runtime_for(sel: Sel, with_sub: bool) -> Runtime<State> {
            let mut st = demo_state();
            if with_sub {
                let mut sub = st.session("demo-launch").expect("seed session").clone();
                sub.id = "demo-sub-1".into();
                sub.kind = Some("sub".into());
                st.sessions.push(sub);
            }
            st.sel = sel;
            let env = Env {
                system_dark: true,
                scale: 2.0,
            };
            let mut r = Runtime::new(st, view, (1280.0, 800.0), env);
            r.poll = Some(poll);
            r.frame(0.0);
            for _ in 0..5 {
                r.frame(1.0 / 60.0);
            }
            r
        }
        // Draft: chevron present, press opens the menu with its items.
        let mut r = runtime_for(Sel::Draft, false);
        assert!(present(&r, "centre-bot-pill"), "draft pill present");
        assert!(
            present(&r, "centre-bot-chevron"),
            "draft pill carries the dropdown chevron"
        );
        assert!(!present(&r, "centre-bot-menu"), "menu closed at start");
        let (x, y) = r.find("centre-bot-pill").expect("draft pill pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "draft pill press opens the menu"
        );
        assert!(present(&r, "centre-bot-menu"), "draft menu mounted");
        assert!(any_item(&r), "draft menu items mounted");
        // Started sessions — persistent (kind None), started chat and
        // sub alike: static pill, and a press at its centre opens
        // nothing (no chevron, menu or items before or after).
        for (label, id, with_sub) in [
            ("persistent kind=None", "demo-launch", false),
            ("started kind=chat", "demo-chat-1", false),
            ("kind=sub", "demo-sub-1", true),
        ] {
            let mut r = runtime_for(Sel::Session(id.into()), with_sub);
            assert!(
                present(&r, "centre-bot-pill"),
                "{label}: static pill present"
            );
            assert!(!present(&r, "centre-bot-chevron"), "{label}: no chevron");
            assert!(!present(&r, "centre-bot-menu"), "{label}: no menu");
            assert!(!any_item(&r), "{label}: no menu items");
            let pill = r
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("centre-bot-pill") && !e.exiting)
                .map(|e| e.rect)
                .expect("pill rect");
            let (x, y) = (pill[0] + pill[2] / 2.0, pill[1] + pill[3] / 2.0);
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
            assert!(
                !r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
                "{label}: press opens no menu"
            );
            assert!(
                present(&r, "centre-bot-pill"),
                "{label}: pill still present after press"
            );
            assert!(
                !present(&r, "centre-bot-chevron"),
                "{label}: still no chevron after press"
            );
            assert!(
                !present(&r, "centre-bot-menu"),
                "{label}: still no menu after press"
            );
            assert!(!any_item(&r), "{label}: still no menu items after press");
        }
    }

    #[test]
    fn overflow_menu_opens_as_pinned_overlay_without_shifting_transcript() {
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        let mut r = rt();
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        // Closed: the zero-height in-flow slot, no menu card anywhere.
        assert!(r.find("header-menu-slot").is_some(), "closed slot stays");
        assert!(r.find("header-menu-row").is_none(), "no pinned row closed");
        assert!(r.find("header-menu").is_none(), "no menu card closed");
        let header_before = rect_of(&r, "header");
        let stream_before = rect_of(&r, "stream-wrap");
        let marker_before = rect_of(&r, "urow/msg/t2");
        let btn_before = rect_of(&r, "overflow-btn");

        // Real `…` press opens the overlay.
        let (x, y) = r.find("overflow-btn").expect("overflow button");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 120.0);
        assert!(
            r.state.expanded.contains("header-menu-open"),
            "overflow press opens the menu"
        );
        assert!(r.find("header-menu-row").is_some(), "pinned row mounted");
        assert!(r.find("header-menu").is_some(), "menu card mounted");
        assert!(
            r.find("header-menu-slot").is_none(),
            "in-flow slot replaced"
        );
        // Entrance must actually play (enter_in_instant): mid-flight, not
        // mounted at its final state.
        let early = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("header-menu") && !e.exiting)
            .map(|e| e.opacity)
            .expect("menu card present");
        assert!(early < 0.99, "menu entering, not landed: opacity {early}");
        // Zero layout shift, exact: header, transcript and its first
        // user row sit at the very same rects with the menu open.
        assert_eq!(rect_of(&r, "header"), header_before, "header unmoved");
        assert_eq!(
            rect_of(&r, "stream-wrap"),
            stream_before,
            "transcript wrap unmoved"
        );
        assert_eq!(
            rect_of(&r, "urow/msg/t2"),
            marker_before,
            "transcript row unmoved"
        );

        // Settle the entrance: the card sits pinned under the button —
        // top at 64 (56 header + 8 gap), right edge on the button's.
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        let card = rect_of(&r, "header-menu");
        assert!(
            (card[1] - 64.0).abs() < 1.0,
            "card top pinned at 64: {card:?}"
        );
        let btn_right = btn_before[0] + btn_before[2];
        let card_right = card[0] + card[2];
        assert!(
            (card_right - btn_right).abs() < 1.0,
            "card right edge aligns with button right edge {btn_right}: {card:?}"
        );
        assert_eq!(rect_of(&r, "header"), header_before, "header still unmoved");
        assert_eq!(
            rect_of(&r, "stream-wrap"),
            stream_before,
            "transcript still unmoved settled"
        );
        // Paint order: the card lists after the transcript wrap, so it
        // draws (and hits) above transcript content.
        let els = r.elements();
        let pos = |key: &str| {
            els.iter()
                .position(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .unwrap_or_else(|| panic!("{key} in element order"))
        };
        assert!(
            pos("header-menu") > pos("stream-wrap"),
            "menu paints above the transcript"
        );

        // Pressing an item closes the menu and navigates (unchanged).
        let (x, y) = r.find("header-menu-Memory").expect("Memory menu item");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.page, Page::Memory, "Memory item navigates");
        assert!(
            !r.state.expanded.contains("header-menu-open"),
            "item press closes the menu"
        );
        assert!(r.find("header-menu").is_none(), "menu card gone");
        assert!(r.find("header-menu-row").is_none(), "pinned row gone");

        // Settings is the last overflow item: back on Chat, reopen and
        // press it — the generic item handler navigates and closes.
        r.update(|s, _| s.page = Page::Chat);
        r.frame(1.0 / 60.0);
        let (x, y) = r.find("overflow-btn").expect("overflow button again");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.expanded.contains("header-menu-open"),
            "overflow reopened"
        );
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        let (x, y) = r.find("header-menu-Settings").expect("Settings menu item");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.page, Page::Settings, "Settings item navigates");
        assert!(
            !r.state.expanded.contains("header-menu-open"),
            "Settings press closes the menu"
        );
        assert!(r.find("header-menu").is_none(), "menu card gone");
    }

    #[test]
    fn profile_menu_opens_above_profile_row_and_navigates_to_settings() {
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        fn press(r: &mut Runtime<State>, key: &str) {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
        }
        let mut r = rt();
        r.frame(0.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            !r.state.expanded.contains(PROFILE_MENU_KEY),
            "profile menu closed at rest"
        );
        assert!(r.find("profile-menu").is_none(), "no popup card at rest");
        assert!(r.find("settings-row").is_none(), "no Settings footer row");
        let footer_before = rect_of(&r, "sidebar-footer");
        let library_before = rect_of(&r, "library-icons");
        let user_before = rect_of(&r, "user-row");

        // The nested Retry keeps its own press (chat-delete precedent
        // for a button inside a row button): it reconnects, and does
        // not toggle the profile popup around it.
        press(&mut r, "daemon-retry");
        assert!(
            r.state.reconnect.load(std::sync::atomic::Ordering::SeqCst),
            "Retry press ran request_reconnect"
        );
        assert!(
            !r.state.expanded.contains(PROFILE_MENU_KEY),
            "Retry press does not toggle the profile menu"
        );
        assert!(r.find("profile-menu").is_none(), "no popup after Retry");

        // Profile press opens the popup; a second press toggles it shut.
        press(&mut r, "user-row");
        assert!(
            r.state.expanded.contains(PROFILE_MENU_KEY),
            "profile press opens the popup"
        );
        assert!(r.find("profile-menu").is_some(), "popup card mounted");
        assert!(
            r.find("profile-menu-Settings").is_some(),
            "Settings item mounted in the popup"
        );
        assert!(
            r.find("profile-menu-icon-Settings").is_some(),
            "Settings item carries the 16px gear icon"
        );
        press(&mut r, "user-row");
        assert!(
            !r.state.expanded.contains(PROFILE_MENU_KEY),
            "second profile press toggles the popup shut"
        );
        assert!(r.find("profile-menu").is_none(), "popup card gone");

        // Reopen and settle: the card sits above the profile row with
        // the footer rows exactly where they were (zero layout shift).
        press(&mut r, "user-row");
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        let card = rect_of(&r, "profile-menu");
        assert!(
            card[1] < user_before[1],
            "popup card above the profile row: {card:?} vs {user_before:?}"
        );
        assert!(
            card[1] + card[3] <= user_before[1] + 1.0,
            "popup card bottom clears the profile row top: {card:?}"
        );
        assert!((card[2] - 220.0).abs() < 1.0, "popup width 220: {card:?}");
        assert_eq!(
            rect_of(&r, "sidebar-footer"),
            footer_before,
            "footer unmoved with the popup open"
        );
        assert_eq!(
            rect_of(&r, "library-icons"),
            library_before,
            "Library row unmoved with the popup open"
        );
        assert_eq!(
            rect_of(&r, "user-row"),
            user_before,
            "profile row unmoved with the popup open"
        );

        // Mutual exclusion, both directions: opening the ⋯ menu
        // closes the profile popup, and vice versa.
        press(&mut r, "overflow-btn");
        assert!(
            r.state.expanded.contains("header-menu-open"),
            "overflow press opens its menu"
        );
        assert!(
            !r.state.expanded.contains(PROFILE_MENU_KEY),
            "opening the overflow menu closes the profile popup"
        );
        assert!(r.find("profile-menu").is_none(), "profile card gone");
        press(&mut r, "user-row");
        assert!(
            r.state.expanded.contains(PROFILE_MENU_KEY),
            "profile press reopens the popup"
        );
        assert!(
            !r.state.expanded.contains("header-menu-open"),
            "opening the profile popup closes the overflow menu"
        );
        assert!(r.find("header-menu").is_none(), "overflow card gone");

        // The Settings item navigates and closes both menu keys.
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        press(&mut r, "profile-menu-Settings");
        assert_eq!(r.state.page, Page::Settings, "Settings item navigates");
        assert!(
            !r.state.expanded.contains(PROFILE_MENU_KEY),
            "Settings press closes the profile popup"
        );
        assert!(
            !r.state.expanded.contains("header-menu-open"),
            "Settings press leaves the overflow menu closed"
        );
        assert!(r.find("profile-menu").is_none(), "popup card gone");
    }

    #[test]
    fn profile_menu_closes_on_outside_press_and_root_escape() {
        fn tap(r: &mut Runtime<State>, key: &str) {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
        }
        let mut r = rt();
        r.frame(0.0);
        tap(&mut r, "user-row");
        assert!(
            r.state.expanded.contains(PROFILE_MENU_KEY),
            "profile press opens the popup"
        );
        // Outside press on a sidebar bot row: the popup dismisses AND
        // the row's own action still runs (non-blocking observer).
        tap(&mut r, "botrow/data-bot");
        assert!(
            !r.state.expanded.contains(PROFILE_MENU_KEY),
            "outside press dismisses the profile popup"
        );
        assert!(r.find("profile-menu").is_none(), "popup card gone");
        assert_eq!(r.state.draft_bot, "data-bot", "target below still acted");
        // Root Escape fallback closes it too (composer focused, so the
        // key reaches the root preview hook).
        tap(&mut r, "user-row");
        assert!(
            r.state.expanded.contains(PROFILE_MENU_KEY),
            "profile press reopens the popup"
        );
        r.update(|_s, tx| tx.focus("composer", false));
        r.frame(1.0 / 60.0);
        composer_key(&mut r, Key::Escape);
        assert!(
            !r.state.expanded.contains(PROFILE_MENU_KEY),
            "root Escape closes the profile popup"
        );
        assert!(r.find("profile-menu").is_none(), "popup card gone");
    }

    #[test]
    fn overflow_outside_press_dismisses_nonblocking_and_trigger_toggles() {
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        fn tap(r: &mut Runtime<State>, key: &str) {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
        }
        let mut r = rt();
        r.frame(0.0);
        tap(&mut r, "overflow-btn");
        assert!(
            r.state.expanded.contains(HEADER_MENU_KEY),
            "overflow press opens the menu"
        );
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        // Press on the card's own padding: still open.
        let card = rect_of(&r, "header-menu");
        r.pointer_down(card[0] + 3.0, card[1] + 3.0);
        r.pointer_up(card[0] + 3.0, card[1] + 3.0);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.expanded.contains(HEADER_MENU_KEY),
            "press inside the card keeps it open"
        );
        // Trigger press while open closes (no close-then-reopen), and
        // pressing it again reopens.
        tap(&mut r, "overflow-btn");
        assert!(
            !r.state.expanded.contains(HEADER_MENU_KEY),
            "trigger press while open closes"
        );
        assert!(r.find("header-menu").is_none(), "card gone");
        tap(&mut r, "overflow-btn");
        assert!(
            r.state.expanded.contains(HEADER_MENU_KEY),
            "trigger press while closed reopens"
        );
        // Outside press on a sidebar bot row: the menu dismisses AND
        // the row's own action still runs (non-blocking observer).
        tap(&mut r, "botrow/data-bot");
        assert!(
            !r.state.expanded.contains(HEADER_MENU_KEY),
            "outside press dismisses the menu"
        );
        assert!(
            r.find("header-menu").is_none(),
            "card gone after outside press"
        );
        assert_eq!(r.state.draft_bot, "data-bot", "target below still acted");
    }

    #[test]
    fn root_escape_closes_header_menu_with_composer_focused() {
        let mut r = rt();
        r.frame(0.0);
        focus_composer_via_pointer(&mut r);
        let (x, y) = r.find("overflow-btn").expect("overflow button");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.expanded.contains(HEADER_MENU_KEY),
            "menu open before Escape"
        );
        // Return focus to the composer without a pointer press (an
        // outside press would dismiss the menu first).
        r.update(|_s, tx| tx.focus("composer", false));
        r.frame(1.0 / 60.0);
        composer_key(&mut r, Key::Escape);
        assert!(
            !r.state.expanded.contains(HEADER_MENU_KEY),
            "root Escape fallback closes the header menu"
        );
        assert!(r.find("header-menu").is_none(), "card gone");
        assert_eq!(
            r.state.cur().unwrap().status,
            "running",
            "Escape was consumed by the menu, not the stop/recall fallback"
        );
    }

    #[test]
    fn centre_menu_outside_trigger_and_escape_in_draft() {
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        fn tap(r: &mut Runtime<State>, key: &str) {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
        }
        let mut r = rt();
        r.frame(0.0);
        centre_menu_open_draft(&mut r);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        // Card padding press: still open.
        let card = rect_of(&r, "centre-bot-menu");
        r.pointer_down(card[0] + 3.0, card[1] + 3.0);
        r.pointer_up(card[0] + 3.0, card[1] + 3.0);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "press inside the card keeps it open"
        );
        // Outside press (empty header strip): closes.
        r.pointer_down(600.0, 28.0);
        r.pointer_up(600.0, 28.0);
        r.frame(1.0 / 60.0);
        assert!(
            !r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "outside press closes the centre menu"
        );
        // Trigger press while open closes without reopening; again reopens.
        tap(&mut r, "centre-bot-pill");
        assert!(
            r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "pill press reopens"
        );
        tap(&mut r, "centre-bot-pill");
        assert!(
            !r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "pill press while open closes (no reopen)"
        );
        // Esc in the search field still closes (innermost handler).
        tap(&mut r, "centre-bot-pill");
        centre_key(&mut r, Key::Escape);
        assert!(
            !r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "search-field Escape closes"
        );
        assert!(r.state.draft.focused, "composer regains focus");
    }

    #[test]
    fn settings_dropdown_outside_trigger_and_escape() {
        fn rect_of(r: &Runtime<State>, key: &str) -> [f32; 4] {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        fn tap(r: &mut Runtime<State>, key: &str) {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
        }
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            s.page = Page::Settings;
            s.expanded.retain(|k| !k.starts_with("settings-rail/sel/"));
            s.expanded.insert("settings-rail/sel/Basics".to_string());
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        r.update(|s, _| {
            s.settings.default_model.text = "kimi-k3".to_string();
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        tap(&mut r, "settings-val-model");
        assert!(
            r.state.expanded.contains(settings_page::MODEL_MENU_OPEN),
            "pill press opens the model dropdown"
        );
        assert!(r.find("settings-model-menu").is_some(), "menu card mounted");
        // Card padding press: still open.
        let card = rect_of(&r, "settings-model-menu");
        r.pointer_down(card[0] + 3.0, card[1] + 3.0);
        r.pointer_up(card[0] + 3.0, card[1] + 3.0);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.expanded.contains(settings_page::MODEL_MENU_OPEN),
            "press inside the card keeps it open"
        );
        // Pill press while open closes (exempt band + toggle, no reopen).
        tap(&mut r, "settings-val-model");
        assert!(
            !r.state.expanded.contains(settings_page::MODEL_MENU_OPEN),
            "pill press while open closes"
        );
        // Root Esc fallback closes it: the handler itself (the
        // runtime dispatch through a focused ancestor is proven by
        // `root_escape_closes_header_menu_with_composer_focused`;
        // the settings pill does not take kit focus on tap here).
        tap(&mut r, "settings-val-model");
        assert!(
            r.state.expanded.contains(settings_page::MODEL_MENU_OPEN),
            "dropdown reopened"
        );
        let mut tx = Tx::default();
        let consumed = root_preview_key(
            &mut r.state,
            &rune::KeyEvent {
                key: Key::Escape,
                mods: rune::Mods::default(),
            },
            &mut tx,
        );
        assert!(consumed, "root Esc consumes for a settings dropdown");
        assert!(
            !r.state.expanded.contains(settings_page::MODEL_MENU_OPEN),
            "root Escape closes the settings dropdown"
        );
        // Outside press on a sidebar bot row dismisses and still acts.
        tap(&mut r, "settings-val-model");
        tap(&mut r, "botrow/data-bot");
        assert!(
            !r.state.expanded.contains(settings_page::MODEL_MENU_OPEN),
            "outside press dismisses the dropdown"
        );
        assert_eq!(r.state.draft_bot, "data-bot", "target below still acted");
    }

    #[test]
    fn models_panel_label_toggle_and_outside_press_and_usage_outside() {
        fn tap(r: &mut Runtime<State>, key: &str) {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
        }
        fn settle(r: &mut Runtime<State>) {
            for _ in 0..30 {
                r.frame(1.0 / 60.0);
            }
        }
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            s.draft_model = Some("kimi-k3".to_string());
            open_panel(s, MODELS_PANEL_KEY);
        });
        settle(&mut r);
        assert!(panel_is_open(&r.state), "models panel open");
        assert!(
            r.find("composer-model-label").is_some(),
            "model label rendered"
        );
        // Label press while open closes via its toggle (observer
        // exempts the label band — no close-then-reopen).
        tap(&mut r, "composer-model-label");
        settle(&mut r);
        assert!(!panel_is_open(&r.state), "label press while open closes");
        tap(&mut r, "composer-model-label");
        settle(&mut r);
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "label press while closed reopens"
        );
        // Outside press on a sidebar bot row dismisses and still acts.
        tap(&mut r, "botrow/data-bot");
        assert!(!panel_is_open(&r.state), "outside press closes the panel");
        assert_eq!(r.state.draft_bot, "data-bot", "target below still acted");
        // Usage panel: same observer treatment.
        r.update(|s, _| open_panel(s, USAGE_PANEL_KEY));
        settle(&mut r);
        assert!(
            r.state.expanded.contains(USAGE_PANEL_KEY),
            "usage panel open"
        );
        r.pointer_down(600.0, 28.0);
        r.pointer_up(600.0, 28.0);
        r.frame(1.0 / 60.0);
        assert!(!panel_is_open(&r.state), "outside press closes usage panel");
    }

    #[test]
    fn composer_popup_outside_press_dismisses_field_band_exempt() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        composer_type(&mut r, "/");
        assert!(popup_open(&r.state).is_some(), "slash popup open");
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("slash-popup").is_some(), "popup card mounted");
        // Pressing into the composer field (field band below the
        // card) keeps the popup.
        let (x, y) = r.find("composer").expect("composer field");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            popup_open(&r.state).is_some(),
            "field press keeps the popup open"
        );
        // Outside press dismisses for this query (Esc semantics).
        r.pointer_down(600.0, 28.0);
        r.pointer_up(600.0, 28.0);
        r.frame(1.0 / 60.0);
        assert!(popup_open(&r.state).is_none(), "outside press dismisses");
        assert_eq!(
            r.state.popup_dismissed.as_deref(),
            Some("c:"),
            "dismissed for the current trigger query"
        );
        assert_eq!(r.state.draft.text, "/", "draft text untouched");
    }

    /// Open the centre-bot menu in draft state via a real pill press.
    fn centre_menu_open_draft(r: &mut Runtime<State>) {
        r.update(|s, _| s.sel = Sel::Draft);
        r.frame(1.0 / 60.0);
        let (x, y) = r.find("centre-bot-pill").expect("pill pressable");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "pill press opens the menu"
        );
    }

    fn centre_key(r: &mut Runtime<State>, key: Key) {
        r.key(rune::KeyEvent {
            key,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
    }

    fn centre_type(r: &mut Runtime<State>, text: &str) {
        for ch in text.chars() {
            centre_key(r, Key::Text(ch.to_string()));
        }
    }

    #[test]
    fn centre_menu_opens_focused_search_and_typing_filters() {
        let mut r = rt();
        r.frame(0.0);
        centre_menu_open_draft(&mut r);
        assert!(
            r.find("centre-bot-search").is_some(),
            "search field mounted at the top of the menu"
        );
        assert!(
            r.state.centre_query.focused,
            "search field is focused the moment the menu opens"
        );
        centre_type(&mut r, "dat");
        assert_eq!(r.state.centre_query.text, "dat");
        assert!(
            r.find("centre-bot-item/data-bot").is_some(),
            "matching row stays"
        );
        assert!(
            r.find("centre-bot-item/launch-bot").is_none(),
            "non-matching rows are filtered out"
        );
        assert!(
            r.find("centre-bot-item/media-bot").is_none(),
            "non-matching rows are filtered out"
        );
        assert_eq!(r.state.centre_sel, None, "typing resets the selection");
    }

    #[test]
    fn centre_menu_arrows_then_enter_opens_bot_and_refocuses_composer() {
        let mut r = rt();
        r.frame(0.0);
        centre_menu_open_draft(&mut r);
        centre_key(&mut r, Key::Down);
        centre_key(&mut r, Key::Down);
        centre_key(&mut r, Key::Down);
        assert_eq!(r.state.centre_sel, Some(2), "third row (media-bot)");
        centre_key(&mut r, Key::Enter);
        assert_eq!(r.state.draft_bot, "media-bot");
        assert_eq!(r.state.selected_bot, "media-bot");
        assert!(
            !r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "Enter closes the menu"
        );
        assert!(r.state.centre_query.text.is_empty(), "query cleared");
        assert_eq!(r.state.centre_sel, None, "selection cleared");
        assert!(r.state.draft.focused, "composer regains focus");
    }

    #[test]
    fn centre_menu_enter_without_arrows_picks_first_match() {
        let mut r = rt();
        r.frame(0.0);
        centre_menu_open_draft(&mut r);
        centre_type(&mut r, "dat");
        centre_key(&mut r, Key::Enter);
        assert_eq!(r.state.draft_bot, "data-bot");
        assert!(
            !r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "Enter closes the menu"
        );
        assert!(r.state.centre_query.text.is_empty(), "query cleared");
        assert!(r.state.draft.focused, "composer regains focus");
    }

    #[test]
    fn centre_menu_arrows_clamp_at_ends() {
        let mut r = rt();
        r.frame(0.0);
        centre_menu_open_draft(&mut r);
        centre_key(&mut r, Key::Up);
        assert_eq!(
            r.state.centre_sel,
            Some(5),
            "Up with no selection lands on the last bot"
        );
        centre_key(&mut r, Key::Down);
        assert_eq!(r.state.centre_sel, Some(5), "Down clamps at the last row");
        centre_key(&mut r, Key::Enter);
        assert_eq!(r.state.draft_bot, "expense-bot");
    }

    #[test]
    fn centre_menu_escape_closes_clears_and_refocuses() {
        let mut r = rt();
        r.frame(0.0);
        centre_menu_open_draft(&mut r);
        centre_type(&mut r, "dat");
        centre_key(&mut r, Key::Escape);
        assert!(
            !r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "Escape closes the menu"
        );
        assert!(r.state.centre_query.text.is_empty(), "query cleared");
        assert_eq!(r.state.centre_sel, None, "selection cleared");
        assert_eq!(r.state.draft_bot, "launch-bot", "Escape changes no bot");
        assert!(r.state.draft.focused, "composer regains focus");
    }

    #[test]
    fn centre_menu_no_match_row_and_enter_is_noop() {
        let mut r = rt();
        r.frame(0.0);
        centre_menu_open_draft(&mut r);
        centre_type(&mut r, "zzz");
        assert!(r.find("centre-bot-empty").is_some(), "no-match row shown");
        assert!(
            r.find("centre-bot-item/launch-bot").is_none(),
            "no bot rows remain"
        );
        centre_key(&mut r, Key::Down);
        assert_eq!(r.state.centre_sel, None, "arrows select nothing");
        centre_key(&mut r, Key::Enter);
        assert_eq!(
            r.state.draft_bot, "launch-bot",
            "Enter with no matches opens nothing"
        );
        assert!(
            r.state.expanded.contains(CENTRE_BOT_MENU_KEY),
            "menu stays open"
        );
    }

    #[test]
    fn centre_bot_matches_mirrors_mention_filter() {
        let bots = demo_state().bots;
        let all = vec![0, 1, 2, 3, 4, 5];
        assert_eq!(centre_bot_matches(&bots, ""), all, "empty query = all");
        assert_eq!(
            centre_bot_matches(&bots, "  "),
            all,
            "whitespace-only query = all"
        );
        assert_eq!(centre_bot_matches(&bots, "dat"), vec![1], "prefix");
        assert_eq!(
            centre_bot_matches(&bots, "LAU"),
            vec![0],
            "prefix is case-insensitive"
        );
        assert_eq!(
            centre_bot_matches(&bots, "Media Bot"),
            vec![2],
            "spaceless display-name form matches"
        );
        assert_eq!(
            centre_bot_matches(&bots, "aunchb"),
            vec![0],
            "substring fallback when no prefix hits"
        );
        assert_eq!(
            centre_bot_matches(&bots, "a"),
            vec![0, 1, 2],
            "substring hits keep bots order"
        );
        assert_eq!(centre_bot_matches(&bots, "bot"), all, "shared substring");
        assert_eq!(
            centre_bot_matches(&bots, "zzz"),
            Vec::<usize>::new(),
            "no match"
        );
    }

    #[test]
    fn centre_menu_switches_clear_query_and_selection() {
        fn dirty(s: &mut State) {
            s.expanded.insert(CENTRE_BOT_MENU_KEY.to_string());
            s.centre_query.replace_text("dat");
            s.centre_sel = Some(1);
        }
        fn assert_cleared(s: &State, what: &str) {
            assert!(
                !s.expanded.contains(CENTRE_BOT_MENU_KEY),
                "{what}: menu closed"
            );
            assert!(s.centre_query.text.is_empty(), "{what}: query cleared");
            assert_eq!(s.centre_sel, None, "{what}: selection cleared");
        }
        let mut s = demo_state();
        dirty(&mut s);
        new_chat(&mut s);
        assert_cleared(&s, "new_chat");
        dirty(&mut s);
        open_bot(&mut s, "data-bot");
        assert_cleared(&s, "open_bot");
        dirty(&mut s);
        open_session_by_id(&mut s, "demo-launch");
        assert_cleared(&s, "open_session_by_id");
    }

    #[test]
    fn composer_trigger_parses_mention_and_slash_distinctly() {
        assert_eq!(
            composer_trigger("@"),
            Some((0, String::new(), TriggerKind::Mention))
        );
        assert_eq!(
            composer_trigger("hi @ja"),
            Some((3, "ja".to_string(), TriggerKind::Mention))
        );
        assert_eq!(
            composer_trigger("/mo"),
            Some((0, "mo".to_string(), TriggerKind::Command))
        );
        assert_eq!(
            composer_trigger("run /comp"),
            Some((4, "comp".to_string(), TriggerKind::Command))
        );
        assert_eq!(composer_trigger("run /compact fo"), None);
        // Mid-word triggers never fire; a completed token (space after) is done.
        assert_eq!(composer_trigger("a@b"), None);
        assert_eq!(composer_trigger("and/or"), None);
        assert_eq!(composer_trigger("mail me@x"), None);
        assert_eq!(composer_trigger("@jarvis done"), None);
        assert_eq!(composer_trigger("plain text"), None);
    }

    #[test]
    fn popup_filter_prefix_then_substring_and_insert_formats() {
        let forms: Vec<Vec<String>> = vec![
            vec!["launch-bot".into(), "Launch Bot".into()],
            vec!["data-bot".into(), "Data Bot".into()],
            vec!["media-bot".into(), "Media Bot".into()],
        ];
        assert_eq!(filter_by_query(&forms, ""), vec![0, 1, 2]);
        assert_eq!(filter_by_query(&forms, "LAU"), vec![0]);
        assert_eq!(filter_by_query(&forms, "aunchb"), vec![0]);
        assert_eq!(filter_by_query(&forms, "bot"), vec![0, 1, 2]);
        assert_eq!(filter_by_query(&forms, "zzz"), Vec::<usize>::new());
        // Insertion formats: command, and the new skill convention.
        // (Bot mentions no longer insert "@id " text — popup accept
        // pill-ifies via `replace_with_pill`; see the pill tests below.
        // `apply_trigger_insert` remains the tail-replace primitive.)
        assert_eq!(
            apply_trigger_insert("hi @ja", 3, "@data-bot "),
            "hi @data-bot "
        );
        assert_eq!(apply_trigger_insert("/mo", 0, "/models "), "/models ");
        assert_eq!(
            apply_trigger_insert("x /lau", 2, "/launch-email "),
            "x /launch-email "
        );
    }

    #[test]
    fn mention_classification_and_word_split() {
        let s = demo_state();
        assert_eq!(
            mention_token_bot(&s.bots, "launch-bot"),
            s.bots.iter().position(|b| b.id == "launch-bot")
        );
        assert_eq!(
            mention_token_bot(&s.bots, "LAUNCHBOT"),
            s.bots.iter().position(|b| b.id == "launch-bot")
        );
        assert_eq!(mention_token_bot(&s.bots, "jarvis"), None);
        assert_eq!(mention_token_bot(&s.bots, ""), None);
        assert_eq!(
            split_mention_word("@data-bot,"),
            Some(("@data-bot".to_string(), ",".to_string()))
        );
        assert_eq!(split_mention_word("plain"), None);
        assert_eq!(split_mention_word("@"), None);
        assert!(has_mention_token("ping @data-bot please"));
        assert!(!has_mention_token("no mentions here"));
    }

    #[test]
    fn typed_mention_conversion_cases() {
        let s = demo_state();
        let data = s
            .bots
            .iter()
            .position(|b| b.id == "data-bot")
            .expect("data bot");
        let launch = s
            .bots
            .iter()
            .position(|b| b.id == "launch-bot")
            .expect("launch bot");
        let conv = |text: &str, caret: usize, pills: &[std::ops::Range<usize>]| {
            typed_mention_at_caret(&s.bots, text, caret, pills)
        };
        // Complete known tokens at the caret convert.
        assert_eq!(conv("@data-bot", 9, &[]), Some((0..9, data)));
        assert_eq!(conv("hi @data-bot", 12, &[]), Some((3..12, data)));
        assert_eq!(conv("@Data-Bot", 9, &[]), Some((0..9, data)));
        assert_eq!(conv("@LAUNCHBOT", 10, &[]), Some((0..10, launch)));
        // Partial, unknown, punctuated, mid-word, and already-pill stay text.
        assert_eq!(conv("@def", 4, &[]), None);
        assert_eq!(conv("@jarvis", 7, &[]), None);
        assert_eq!(conv("@data-bot,", 10, &[]), None);
        assert_eq!(conv("mail@data-bot", 13, &[]), None);
        let already: Vec<std::ops::Range<usize>> = std::iter::once(0..9).collect();
        assert_eq!(conv("@data-bot", 9, &already), None);
        assert_eq!(conv("@data-bot hi", 4, &[]), None);
        assert_eq!(conv("@data-bot ", 10, &[]), None, "space already typed");
        assert_eq!(conv("@", 1, &[]), None);
    }

    #[test]
    fn composer_popup_bot_accept_inserts_pill_not_text() {
        let mut s = demo_state();
        let bi = s
            .bots
            .iter()
            .position(|b| b.id == "data-bot")
            .expect("data bot");
        s.draft.replace_text("hi @da");
        accept_popup_item(&mut s, PopupItem::Bot(bi));
        assert_eq!(s.draft.text, "hi Data Bot ");
        assert!(
            !s.draft.text.contains("@data-bot"),
            "pill display drops the `@`"
        );
        let pills: Vec<(std::ops::Range<usize>, String)> =
            s.draft.pills().map(|(r, id)| (r, id.to_string())).collect();
        assert_eq!(pills, vec![(3..11, "data-bot".to_string())]);
        assert_eq!(s.draft.focus, s.draft.text.len(), "caret after the space");
    }

    #[test]
    fn typed_space_converts_mention_to_pill() {
        let mut s = demo_state();
        s.draft.replace_text("@data-bot");
        s.draft.set_caret(s.draft.text.len());
        s.draft.focused = true;
        let mut tx = Tx::default();
        let consumed = composer_on_key(
            &mut s,
            &KeyEvent {
                key: Key::Text(" ".into()),
                mods: rune::Mods::default(),
            },
            &mut tx,
        );
        assert!(consumed, "space completing a mention is consumed");
        assert_eq!(s.draft.text, "Data Bot ");
        assert!(
            !s.draft.text.contains("@data-bot"),
            "pill display drops the `@`"
        );
        let pills: Vec<(std::ops::Range<usize>, String)> =
            s.draft.pills().map(|(r, id)| (r, id.to_string())).collect();
        assert_eq!(pills, vec![(0..8, "data-bot".to_string())]);
        assert!(s.draft.focused, "composer focus survives conversion");
        assert_eq!(s.draft.focus, s.draft.text.len());
    }

    #[test]
    fn send_with_mention_pill_serializes_plain_text() {
        let mut s = demo_state();
        s.draft.replace_text("");
        s.draft.undo_group(|e| {
            e.replace_with_pill(0..0, "data-bot", &prettify("data-bot"));
            e.insert(" hello");
        });
        assert_eq!(
            s.draft.text, "Data Bot hello",
            "display text carries no `@` before the send"
        );
        let mut tx = Tx::default();
        send_current(&mut s, &mut tx);
        assert!(s.draft.text.is_empty(), "draft cleared on send");
        assert_eq!(s.draft.pills().count(), 0, "pills cleared with the draft");
        let ses = s.cur().expect("session");
        match ses.items.last() {
            Some(Item::User { text, .. }) => assert_eq!(text, "@data-bot hello"),
            other => panic!("expected user item, got {other:?}"),
        }
    }

    #[test]
    fn serialize_draft_pills_cases() {
        let pill = |start: usize, end: usize, id: &str| (start..end, id.to_string());
        // No pills: byte-identical passthrough (typed `@data-bot`
        // that never pill-ified stays exactly as typed).
        assert_eq!(
            serialize_draft_pills("plain @data-bot text", &[]),
            "plain @data-bot text"
        );
        assert_eq!(serialize_draft_pills("", &[]), "");
        // Single pill at start / middle / end.
        assert_eq!(
            serialize_draft_pills("Data Bot hello", &[pill(0, 8, "data-bot")]),
            "@data-bot hello"
        );
        assert_eq!(
            serialize_draft_pills("hi Data Bot please", &[pill(3, 11, "data-bot")]),
            "hi @data-bot please"
        );
        assert_eq!(
            serialize_draft_pills("ping Data Bot", &[pill(5, 13, "data-bot")]),
            "ping @data-bot"
        );
        // Punctuation suffix stays display text after the pill range.
        assert_eq!(
            serialize_draft_pills("Data Bot, please", &[pill(0, 8, "data-bot")]),
            "@data-bot, please"
        );
        // Multiple pills, wire form exactly once each; input order
        // does not matter (ranges apply ascending).
        let multi = "Data Bot and Launch Bot!";
        let wire =
            serialize_draft_pills(multi, &[pill(13, 23, "launch-bot"), pill(0, 8, "data-bot")]);
        assert_eq!(wire, "@data-bot and @launch-bot!");
        assert_eq!(wire.matches("@data-bot").count(), 1);
        assert_eq!(wire.matches("@launch-bot").count(), 1);
        // Adjacent pills with only the separator between them.
        assert_eq!(
            serialize_draft_pills(
                "Data Bot Launch Bot",
                &[pill(0, 8, "data-bot"), pill(9, 19, "launch-bot")]
            ),
            "@data-bot @launch-bot"
        );
    }

    #[test]
    fn typing_a_mention_pillifies_on_space_and_keeps_focus() {
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            s.draft = TextEdit::new("");
            s.draft.focused = true;
        });
        r.frame(1.0 / 60.0);
        for ch in "@data-bot ".chars() {
            r.key(rune::KeyEvent {
                key: Key::Text(ch.to_string()),
                mods: rune::Mods::default(),
            });
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.draft.text, "Data Bot ");
        assert!(
            !r.state.draft.text.contains("@data-bot"),
            "pill display drops the `@`"
        );
        let pills: Vec<(std::ops::Range<usize>, String)> = r
            .state
            .draft
            .pills()
            .map(|(rg, id)| (rg, id.to_string()))
            .collect();
        assert_eq!(pills, vec![(0..8, "data-bot".to_string())]);
        assert!(r.state.draft.focused, "focus survives typed conversion");
        for ch in "hi".chars() {
            r.key(rune::KeyEvent {
                key: Key::Text(ch.to_string()),
                mods: rune::Mods::default(),
            });
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.draft.text, "Data Bot hi");
        assert_eq!(r.state.draft.pills().count(), 1, "pill survives typing on");
    }

    #[test]
    fn chat_mentions_render_as_avatar_chips() {
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.items.push(Item::User {
                    key: "msg/m1".into(),
                    turn: "m1".into(),
                    text: "@data-bot hi".into(),
                    reactions: Vec::new(),
                });
                ses.items.push(Item::Assistant {
                    scan: AssistantScan::default(),
                    key: "msg/m2".into(),
                    turn: "m2".into(),
                    text: "ping @launch-bot please".into(),
                    worked_s: None,
                });
                ses.items.push(Item::Assistant {
                    scan: AssistantScan::default(),
                    key: "msg/m3".into(),
                    turn: "m3".into(),
                    text: "@Social hi".into(),
                    worked_s: None,
                });
            }
        });
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        // User bubble chip (word 0, wrap_text) and assistant chip
        // (word 1, markdown span chip) both carry the 18px avatar.
        assert!(
            r.find("wrap/msg/m1-mention-0-0").is_some(),
            "user mention chip keyed in the tree"
        );
        assert!(
            r.find("msg/m2-mention-0-1").is_some(),
            "assistant mention chip keyed in the tree"
        );
        let els = r.elements();
        // Avatar identity by element key (paths percent-encode the
        // slashes inside keys); chip identity by its mention segment.
        let in_chip = |chip: &str, avatar: &str| {
            els.iter()
                .any(|e| e.key.as_deref() == Some(avatar) && e.path.contains(chip))
        };
        assert!(
            in_chip("mention-0-0", "avatar/data-bot/18"),
            "user chip carries the data-bot avatar"
        );
        assert!(
            in_chip("mention-0-1", "avatar/launch-bot/18"),
            "assistant chip carries the launch-bot avatar"
        );
        // Known chips show the prettified bot name without `@`; an
        // unknown @word keeps its text exactly as typed, avatarless.
        // Segments carry the msg key so m1/m2/m3 word indices stay
        // distinct (paths percent-encode the slashes in keys).
        let chip_texts = |seg: &str| {
            els.iter()
                .filter(|e| !e.exiting && e.path.contains(seg))
                .filter_map(|e| e.text.as_deref())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            chip_texts("m1-mention-0-0"),
            vec!["Data Bot"],
            "known user chip drops @, shows prettified name"
        );
        assert_eq!(
            chip_texts("m2-mention-0-1"),
            vec!["Launch Bot"],
            "known assistant chip drops @, shows prettified name"
        );
        assert!(
            r.find("msg/m3-mention-0-0").is_some(),
            "unknown mention chip keyed in the tree"
        );
        assert_eq!(
            chip_texts("m3-mention-0-0"),
            vec!["@Social"],
            "unknown @word keeps its @ and exact text"
        );
        assert!(
            !els.iter().any(|e| e.path.contains("m3-mention-0-0")
                && e.key.as_deref().is_some_and(|k| k.starts_with("avatar/"))),
            "unknown chip is avatarless"
        );
    }

    #[test]
    fn finished_assistant_markdown_with_long_links_tokens_and_mentions() {
        // Regression: a finished message containing a >28-char token
        // (a link URL in the raw text counts) or an @mention used to
        // render via plain wrap_text for the WHOLE message, so
        // **bold** and [links](url) showed literally. Finished
        // messages always take the markdown path now: long spans are
        // chunked, link destinations dropped, mentions chipped.
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.items.push(Item::Assistant {
                    scan: AssistantScan::default(),
                    key: "msg/md1".into(),
                    turn: "md1".into(),
                    text: "Big **win** — see [the report](https://example.com/some/very/long/path/that/goes/on) and ping @launch-bot, or read https://bare.example.com/a/very/long/unbroken/token/that/keeps/going here."
                        .into(),
                    worked_s: None,
                });
            }
        });
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        let els = r.elements();
        let texts: Vec<&str> = els
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text.as_deref())
            .collect();
        assert!(
            !texts.iter().any(|t| t.contains("**")),
            "no literal bold markers: {texts:?}"
        );
        assert!(
            !texts
                .iter()
                .any(|t| t.contains("](https") || t.contains("(https://")),
            "no literal link syntax: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("example.com/some")),
            "link destination is dropped, label remains"
        );
        assert!(
            texts.iter().any(|t| t.contains("win")),
            "bold word renders as its own span"
        );
        assert!(
            texts.concat().contains("bare.example.com"),
            "bare long token survives chunking"
        );
        assert!(
            els.iter().any(|e| e
                .key
                .as_deref()
                .is_some_and(|k| k.starts_with("msg/md1-mention-"))),
            "assistant mention renders as a markdown chip"
        );
        assert!(
            texts.contains(&"Launch Bot"),
            "mention chip shows the prettified bot name"
        );
    }

    #[test]
    fn bot_avatar_pixels_rasterize_and_cache() {
        let s = demo_state();
        let bot = s
            .bots
            .iter()
            .find(|b| b.id == "data-bot")
            .expect("data bot");
        let a = bot_avatar_pixels(bot);
        let b = bot_avatar_pixels(bot);
        assert!(
            format!("{a:?}").contains("48x48"),
            "raster face painted: {a:?}"
        );
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "cached per bot");
    }

    #[test]
    fn compact_command_parse() {
        assert_eq!(parse_compact_command("/compact"), Some(None));
        assert_eq!(
            parse_compact_command("/compact focus on X"),
            Some(Some("focus on X".to_string()))
        );
        assert_eq!(parse_compact_command("/compactx"), None);
        assert_eq!(parse_compact_command("say /compact hi"), None);
    }

    #[test]
    fn recall_target_merge_and_last_user_selection() {
        let s = demo_state();
        let ses = s.session("demo-launch").unwrap();
        assert_eq!(
            recall_target(&ses.items, 0).as_deref(),
            Some("amazing, what are people saying so far?")
        );
        assert_eq!(
            recall_target(&ses.items, 1).as_deref(),
            Some("love the subject line. schedule it")
        );
        assert_eq!(recall_target(&ses.items, 99), None);
        assert_eq!(recall_target(&[], 0), None);
        assert_eq!(recall_merge("", "again"), "again");
        assert_eq!(recall_merge("draft", "again"), "draft\nagain");
        // /undo via state: last user text lands in the composer.
        let mut st = demo_state();
        recall_last_user(&mut st, false);
        assert_eq!(st.draft.text, "amazing, what are people saying so far?");
        assert_eq!(st.recall_back, Some(0));
    }

    #[test]
    fn escape_after_send_stops_turn_and_recalls_last_user() {
        // Just-sent state: demo-launch is running, draft empty (send
        // cleared it), last user message present.
        let mut s = demo_state();
        if let Some(ses) = s.session_mut("demo-launch") {
            ses.streaming_turn = Some("t4".into());
            ses.run_started_t = Some(1.0);
        }
        s.demo_reply = Some((12.0, "partial".into()));
        assert_eq!(s.cur().unwrap().status, "running");
        assert!(s.draft.text.is_empty());
        let mut tx = Tx::default();
        let consumed = composer_on_key(
            &mut s,
            &KeyEvent {
                key: Key::Escape,
                mods: rune::Mods::default(),
            },
            &mut tx,
        );
        assert!(consumed, "just-sent Escape is consumed");
        let ses = s.session("demo-launch").unwrap();
        assert_eq!(ses.status, "idle", "demo stop_turn idles the session");
        assert_eq!(ses.streaming_turn, None);
        assert_eq!(ses.run_started_t, None);
        assert_eq!(s.demo_reply, None, "demo stop_turn clears the reply");
        assert_eq!(
            s.draft.text, "amazing, what are people saying so far?",
            "last user message recalled into the composer"
        );
        assert_eq!(s.draft.focus, s.draft.text.len(), "caret at end");
        assert!(s.draft.focused, "recall focuses the composer");
        assert_eq!(s.recall_back, Some(0));
    }

    #[test]
    fn escape_with_draft_while_running_does_not_stop_or_recall() {
        let mut s = demo_state();
        s.draft.replace_text("still editing");
        s.demo_reply = Some((12.0, "partial".into()));
        let mut tx = Tx::default();
        let consumed = composer_on_key(
            &mut s,
            &KeyEvent {
                key: Key::Escape,
                mods: rune::Mods::default(),
            },
            &mut tx,
        );
        assert!(!consumed, "non-empty draft: Escape falls through");
        assert_eq!(s.cur().unwrap().status, "running");
        assert_eq!(s.draft.text, "still editing");
        assert!(s.demo_reply.is_some(), "turn not stopped");
    }

    #[test]
    fn escape_with_popup_open_dismisses_popup_only() {
        let mut s = demo_state();
        s.draft.replace_text("/mo");
        assert!(popup_open(&s).is_some(), "slash popup open");
        s.demo_reply = Some((12.0, "partial".into()));
        let mut tx = Tx::default();
        let consumed = composer_on_key(
            &mut s,
            &KeyEvent {
                key: Key::Escape,
                mods: rune::Mods::default(),
            },
            &mut tx,
        );
        assert!(consumed, "popup Escape is consumed by the popup");
        assert!(popup_open(&s).is_none(), "popup dismissed");
        assert_eq!(s.cur().unwrap().status, "running", "turn not stopped");
        assert_eq!(s.draft.text, "/mo", "no recall over the draft");
        assert!(s.demo_reply.is_some(), "turn not stopped");
    }

    #[test]
    fn escape_when_idle_empty_draft_does_nothing() {
        let mut s = demo_state();
        if let Some(ses) = s.session_mut("demo-launch") {
            ses.status = "idle".into();
        }
        let mut tx = Tx::default();
        let consumed = composer_on_key(
            &mut s,
            &KeyEvent {
                key: Key::Escape,
                mods: rune::Mods::default(),
            },
            &mut tx,
        );
        assert!(!consumed);
        assert_eq!(s.cur().unwrap().status, "idle");
        assert!(s.draft.text.is_empty());
        assert_eq!(s.error_note, "", "recall error path not taken");
    }

    #[test]
    fn escape_with_panel_open_closes_panel_only_even_when_running_empty() {
        let mut s = demo_state();
        open_panel(&mut s, MODELS_PANEL_KEY);
        assert!(panel_is_open(&s));
        let mut tx = Tx::default();
        let consumed = composer_on_key(
            &mut s,
            &KeyEvent {
                key: Key::Escape,
                mods: rune::Mods::default(),
            },
            &mut tx,
        );
        assert!(consumed, "panel Escape is consumed by the panel");
        assert!(!panel_is_open(&s), "panel closed");
        assert_eq!(s.cur().unwrap().status, "running", "turn not stopped");
        assert!(s.draft.text.is_empty(), "no recall behind the panel");
    }

    #[test]
    fn escape_running_empty_draft_without_user_message_falls_through() {
        let mut s = demo_state();
        if let Some(ses) = s.session_mut("demo-launch") {
            ses.items.clear();
        }
        let mut tx = Tx::default();
        let consumed = composer_on_key(
            &mut s,
            &KeyEvent {
                key: Key::Escape,
                mods: rune::Mods::default(),
            },
            &mut tx,
        );
        assert!(!consumed, "nothing to recall: Escape falls through");
        assert_eq!(s.cur().unwrap().status, "running", "turn not stopped");
        assert!(s.draft.text.is_empty());
        assert_eq!(s.error_note, "", "recall error path not taken");
    }

    fn element_text(r: &Runtime<State>, key: &str) -> Option<String> {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .and_then(|e| e.text)
    }

    /// Give the demo-launch session a full live usage record + spend
    /// (the numbers the v3 demo seeded, now arriving via the fold).
    fn seed_live_usage(s: &mut State) {
        let ses = s.session_mut("demo-launch").expect("demo session");
        ses.spend_in = 1_284_910;
        ses.spend_out = 96_442;
        ses.spend_cached = 812_003;
        ses.spend_seen = true;
        ses.usage = Some(SessionUsageData {
            context_tokens: Some(184_203),
            window: Some(256_000),
            window_source: Some("model".into()),
            compaction_threshold: Some(217_600),
            run_tokens: 41_208,
            guard_cap: Some(120_000),
            tool_calls: 187,
            skill_calls: 14,
            mcp_calls: 23,
            mcp_servers: vec!["github".into(), "figma".into()],
            compaction_saved_total: Some(1_204_880),
            compaction_last_before: Some(212_400),
            compaction_last_after: Some(48_100),
        });
    }

    #[test]
    fn usage_panel_fixed_columns_and_limited_bar() {
        use serde_json::json;
        let mut r = rt();
        seed_live_usage(&mut r.state);
        apply_message(
            &mut r.state,
            &json!({"type":"go_usage","req_id":"g1","windows":[
                {"key":"rolling","percent":23.0,"status":"ok","resets_at":"2026-12-09T10:00:00Z"},
                {"key":"weekly","percent":61.0,"status":"ok","resets_at":"2026-12-14T00:00:00Z"},
                {"key":"monthly","percent":74.0,"status":"ok","resets_at":null}],
                "fetched_at_ms":1767225600000i64,"error":null,"message":null}),
        );
        open_panel(&mut r.state, USAGE_PANEL_KEY);
        r.frame(0.0);
        assert!(has_key(&r, "usage-panel"), "panel mounted");
        assert!(has_key(&r, "usage-section-session"), "Session head");
        assert!(has_key(&r, "usage-section-go"), "OpenCode Go head");
        assert!(has_key(&r, "usage-context-bar-tick"), "threshold tick");
        // Count rows have no bar fill at all (blank bar column).
        assert!(!has_key(&r, "usage-row-tool-calls-bar-fill"));
        let panel = keyed_rect(&r, "usage-panel").expect("panel rect");
        assert!((panel[2] - 560.0).abs() < 1.0, "panel w {}", panel[2]);
        // Centred over the composer wrapper (not right-flush):
        // panel centre x == wrapper centre x.
        let align = keyed_rect(&r, "usage-panel-align").expect("align wrapper");
        let panel_cx = panel[0] + panel[2] / 2.0;
        let align_cx = align[0] + align[2] / 2.0;
        assert!(
            (panel_cx - align_cx).abs() < 1.0,
            "panel cx {panel_cx} vs wrapper cx {align_cx}"
        );
        assert!(
            panel[3] < 660.0,
            "panel h {} fits the 800pt frame",
            panel[3]
        );
        // Fixed 128px bar column: context fill 92px (184,203/256,000).
        let ctx = keyed_rect(&r, "usage-context-bar-fill").expect("context fill");
        assert!((ctx[2] - 92.0).abs() < 2.0, "context fill w {}", ctx[2]);
        let monthly = keyed_rect(&r, "usage-row-go-monthly-bar-fill").expect("monthly fill");
        assert!(
            (monthly[2] - 95.0).abs() < 2.0,
            "monthly fill w {}",
            monthly[2]
        );
        // Limited: monthly bar is FULL (128px) while the displayed
        // percent stays the REPORTED 97% (never 100%), with the word
        // `rate-limited` in the reset cell.
        let mut r2 = rt();
        seed_live_usage(&mut r2.state);
        apply_message(
            &mut r2.state,
            &json!({"type":"go_usage","req_id":"g2","windows":[
                {"key":"monthly","percent":97.0,"status":"rate-limited","resets_at":null}],
                "fetched_at_ms":1767225600000i64,"error":null,"message":null}),
        );
        open_panel(&mut r2.state, USAGE_PANEL_KEY);
        r2.frame(0.0);
        let lf = keyed_rect(&r2, "usage-row-go-monthly-bar-fill").expect("limited fill");
        assert!((lf[2] - 128.0).abs() < 1.0, "limited fill w {}", lf[2]);
        assert_eq!(
            element_text(&r2, "usage-row-go-monthly-pct-text").as_deref(),
            Some("97%")
        );
        assert_eq!(
            element_text(&r2, "usage-row-go-monthly-reset").as_deref(),
            Some("rate-limited")
        );
    }

    #[test]
    fn snapshot_and_deltas_fold_spend_and_usage() {
        use serde_json::json;
        let mut s = demo_state();
        apply_message(
            &mut s,
            &json!({"type":"snapshot","seq":5,"session":{
                "id":"s1","bot":"b1","status":"idle","messages":[],"pending_approvals":[],
                "spend":{"input_tokens":1000,"output_tokens":200,"cached_tokens":300,"cost_micro_usd":0},
                "usage":{"context_tokens":900,"window":128000,"window_source":"model",
                    "compaction_threshold":108800,"run_tokens":150,"guard_cap":null,
                    "tool_calls":2,"skill_calls":1,"mcp_calls":0,"mcp_servers":[],
                    "compaction_saved_total":null,"compaction_last_before":null,"compaction_last_after":null}}}),
        );
        {
            let ses = s.session_mut("s1").expect("snapshot session");
            assert_eq!(
                (ses.spend_in, ses.spend_out, ses.spend_cached),
                (1000, 200, 300)
            );
            assert!(ses.spend_seen);
            assert_eq!(ses.usage.as_ref().unwrap().run_tokens, 150);
        }
        let usage_delta = |seq: u64, inp: u64, out: u64| {
            json!({"type":"delta","seq":seq,"session":"s1","event":
                {"type":"usage","turn":"t9","spend":{"input_tokens":inp,"output_tokens":out,"cached_tokens":0,"cost_micro_usd":0}}})
        };
        apply_message(&mut s, &usage_delta(6, 50, 25));
        apply_message(
            &mut s,
            &json!({"type":"delta","seq":7,"session":"s1","event":
                {"type":"user_message","turn":"t2","text":"hi"}}),
        );
        apply_message(&mut s, &usage_delta(8, 40, 10));
        let ses = s.session_mut("s1").expect("session");
        assert_eq!(ses.spend_in, 1090, "snapshot + live usage deltas");
        let u = ses.usage.as_ref().unwrap();
        assert_eq!(u.run_tokens, 50, "user_message resets the run");
        assert_eq!(u.context_tokens, Some(40), "last reported prompt size");
        let st = usage_stats_for(ses);
        assert_eq!(st.session_in, Some(1090));
        assert_eq!(st.session_out, Some(235));
        assert_eq!(st.context_window, Some(128_000));
        assert_eq!(st.guard_run, Some(50));
    }

    #[test]
    fn go_usage_panel_states() {
        use serde_json::json;
        // First fetch in flight: the Checking… skeleton.
        let mut r = rt();
        r.state.go_loading = true;
        open_panel(&mut r.state, USAGE_PANEL_KEY);
        r.frame(0.0);
        assert_eq!(
            element_text(&r, "usage-go-unavailable-text").as_deref(),
            Some("Checking\u{2026}")
        );
        // Exact error lines per kind.
        for (kind, message, want) in [
            (
                "invalid_key",
                "",
                "Go usage unavailable \u{00b7} key rejected (run wot login)",
            ),
            (
                "no_subscription",
                "OpenCode Go subscription required.",
                "Go usage unavailable \u{00b7} no active Go subscription",
            ),
            (
                "unavailable",
                "usage is only available on opencode.ai",
                "Go usage unavailable \u{00b7} usage is only available on opencode.ai",
            ),
        ] {
            let mut r = rt();
            apply_message(
                &mut r.state,
                &json!({"type":"go_usage","req_id":"g","windows":[],
                    "fetched_at_ms":0,"error":kind,"message":message}),
            );
            open_panel(&mut r.state, USAGE_PANEL_KEY);
            r.frame(0.0);
            assert_eq!(
                element_text(&r, "usage-go-unavailable-text").as_deref(),
                Some(want),
                "kind {kind}"
            );
        }
        // Success, then a failed refetch: stale windows stay, with
        // the `updated HH:MM · refresh failed` stamp.
        let mut r = rt();
        apply_message(
            &mut r.state,
            &json!({"type":"go_usage","req_id":"g1","windows":[
                {"key":"monthly","percent":74.0,"status":"ok","resets_at":null}],
                "fetched_at_ms":1767225600000i64,"error":null,"message":null}),
        );
        apply_message(
            &mut r.state,
            &json!({"type":"go_usage","req_id":"g2","windows":[],
                "fetched_at_ms":0,"error":"unavailable","message":"could not reach OpenCode Go"}),
        );
        open_panel(&mut r.state, USAGE_PANEL_KEY);
        r.frame(0.0);
        assert_eq!(
            element_text(&r, "usage-row-go-monthly-pct-text").as_deref(),
            Some("74%"),
            "stale window survives the failed refetch"
        );
        let stamp = element_text(&r, "usage-go-unavailable-text").unwrap_or_default();
        assert!(
            stamp.contains("updated 00:00") && stamp.contains("refresh failed"),
            "stale stamp: {stamp}"
        );
    }

    #[test]
    fn go_reset_text_and_rfc3339() {
        let now = parse_rfc3339_ms("2026-12-09T08:00:00Z").unwrap();
        assert_eq!(
            go_reset_text("2026-12-09T10:10:00Z", now),
            "resets in 2h 10m"
        );
        assert_eq!(go_reset_text("2026-12-09T08:30:00Z", now), "resets in 30m");
        assert_eq!(go_reset_text("2026-12-12T10:00:00Z", now), "Sat 10:00 UTC");
        assert_eq!(go_reset_text("2026-12-25T00:00:00Z", now), "Dec 25");
        assert_eq!(go_reset_text("garbage", now), "");
        assert_eq!(
            parse_rfc3339_ms("2026-12-09T10:00:00+02:00"),
            parse_rfc3339_ms("2026-12-09T08:00:00Z")
        );
        assert_eq!(
            hhmm_utc(parse_rfc3339_ms("2026-12-09T10:05:00Z").unwrap()),
            "10:05"
        );
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 9)), (2026, 12, 9));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
    }

    #[test]
    fn usage_stats_aggregate_items() {
        let tool = |label: &str| Item::Tool {
            key: format!("tool/{label}"),
            call: label.to_string(),
            label: label.to_string(),
            ok: None,
            output: String::new(),
            phrase: String::new(),
            intent: String::new(),
            guardian: None,
        };
        let items = vec![
            Item::User {
                key: "u1".into(),
                turn: "t1".into(),
                text: "hi".into(),
                reactions: Vec::new(),
            },
            Item::Assistant {
                scan: AssistantScan::default(),
                key: "a1".into(),
                turn: "t1".into(),
                text: "yo".into(),
                worked_s: None,
            },
            tool("skill load launch-email"),
            tool("skill run weekly"),
            tool("mcp__github__search_code q"),
            tool("mcp__github__get_file"),
            tool("mcp__figma__use_figma"),
            tool("bash ls"),
            Item::Relay {
                key: "r1".into(),
                sender: "data-bot".into(),
                text: "numbers".into(),
                ts_ms: 0,
            },
        ];
        let st = usage_stats(&items);
        assert_eq!(st.tool_calls, 6);
        assert_eq!(st.skill_calls, 2);
        assert_eq!(st.mcp_calls, 3);
        assert_eq!(
            st.mcp_servers,
            vec!["github".to_string(), "figma".to_string()]
        );
        assert_eq!(st.user_msgs, 2);
        assert_eq!(st.assistant_msgs, 1);
        assert_eq!(
            st.context_tokens, None,
            "no token fields in the desktop fold"
        );
        assert_eq!(usage_progress(50, 100), Some(0.5));
        assert_eq!(usage_progress(50, 0), None);
        assert_eq!(settings_token_value("1,000"), Some(1000));
        assert_eq!(settings_token_value(""), None);
    }

    #[test]
    fn model_picker_options_and_selection_transition() {
        let mut s = demo_state();
        assert_eq!(effective_default_model(&s), "kimi-k3");
        assert_eq!(
            model_picker_options(&s),
            vec!["kimi-k3".to_string(), "deepseek-v4.1-flash".to_string()]
        );
        assert_eq!(s.draft_model, None);
        s.expanded.insert(MODELS_PANEL_KEY.to_string());
        s.model_query.replace_text("deep");
        select_draft_model(&mut s, Some("deepseek-v4.1-flash".to_string()));
        assert_eq!(s.draft_model.as_deref(), Some("deepseek-v4.1-flash"));
        assert!(
            s.expanded.contains(MODELS_PANEL_KEY),
            "select keeps the picker open for the thinking step"
        );
        assert_eq!(
            s.model_step,
            ModelPickerStep::Thinking,
            "picking a model advances to its thinking options"
        );
        assert!(s.model_query.text.is_empty(), "search cleared on pick");
        assert_eq!(
            s.model_sel,
            Some(0),
            "step-2 highlight starts on the active option (Auto)"
        );
        // Back returns to the model list with the model kept + highlighted.
        back_to_models(&mut s);
        assert_eq!(s.model_step, ModelPickerStep::Models);
        assert_eq!(
            s.draft_model.as_deref(),
            Some("deepseek-v4.1-flash"),
            "Back keeps the provisional model"
        );
        assert_eq!(s.model_sel, Some(1), "Back highlights the picked row");
        select_draft_model(&mut s, Some("deepseek-v4.1-flash".to_string()));
        assert_eq!(s.model_step, ModelPickerStep::Thinking);
        assert_eq!(
            turn_options_json(&s),
            serde_json::json!({ "models": ["deepseek-v4.1-flash"] }),
            "one-shot model rides TurnOptions"
        );
        // Thinking option: rides alongside the model; Auto clears it
        // back to absence (no `effort` key).
        select_draft_effort(&mut s, Some("high".to_string()));
        assert_eq!(s.draft_effort.as_deref(), Some("high"));
        assert!(
            !s.expanded.contains(MODELS_PANEL_KEY),
            "thinking pick closes the panel"
        );
        assert_eq!(
            s.model_step,
            ModelPickerStep::Models,
            "close resets the picker to step 1"
        );
        assert_eq!(
            turn_options_json(&s),
            serde_json::json!({ "models": ["deepseek-v4.1-flash"], "effort": "high" }),
            "one-shot effort rides TurnOptions"
        );
        s.expanded.insert(MODELS_PANEL_KEY.to_string());
        assert_eq!(
            s.model_step,
            ModelPickerStep::Models,
            "reopen starts at step 1"
        );
        select_draft_model(&mut s, Some("deepseek-v4.1-flash".to_string()));
        assert_eq!(s.model_step, ModelPickerStep::Thinking);
        select_draft_effort(&mut s, None);
        assert_eq!(s.draft_effort, None, "Auto option clears the effort");
        assert_eq!(
            turn_options_json(&s),
            serde_json::json!({ "models": ["deepseek-v4.1-flash"] }),
            "Auto sends no effort key"
        );
        // Effort alone (saved default model) still rides the wire.
        select_draft_model(&mut s, None);
        assert_eq!(s.draft_model, None);
        select_draft_effort(&mut s, Some("none".to_string()));
        assert_eq!(
            turn_options_json(&s),
            serde_json::json!({ "effort": "none" }),
            "explicit Off is a real wire value, unlike Auto"
        );
        select_draft_effort(&mut s, None);
        assert_eq!(turn_options_json(&s), serde_json::json!({}));
    }

    #[test]
    fn filter_model_options_is_case_insensitive_substring() {
        let options: Vec<String> = [
            "kimi-k3",
            "deepseek-v4.1-flash",
            "deepseek-v4-pro",
            "glm-5.4",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(filter_model_options(&options, ""), options, "empty = all");
        assert_eq!(
            filter_model_options(&options, "  "),
            options,
            "whitespace-only = all"
        );
        assert_eq!(
            filter_model_options(&options, "deep"),
            vec![
                "deepseek-v4.1-flash".to_string(),
                "deepseek-v4-pro".to_string()
            ],
            "substring keeps picker order"
        );
        assert_eq!(
            filter_model_options(&options, "DEEP"),
            filter_model_options(&options, "deep"),
            "case-insensitive"
        );
        assert_eq!(
            filter_model_options(&options, "seek-v4-p"),
            vec!["deepseek-v4-pro".to_string()],
            "mid-id substring"
        );
        assert_eq!(
            filter_model_options(&options, "zzz"),
            Vec::<String>::new(),
            "no match = empty"
        );
    }

    #[test]
    fn model_switch_resets_unsupported_effort_and_keeps_supported() {
        let mut s = demo_state();
        s.expanded.insert(MODELS_PANEL_KEY.to_string());
        // No daemon metadata yet: the fallback ladders apply (flash =
        // low/high/max, everything else the broad generic ladder).
        s.draft_effort = Some("medium".to_string());
        select_draft_model(&mut s, Some("deepseek-v4.1-flash".to_string()));
        assert_eq!(s.draft_effort, None, "unsupported effort resets to Auto");
        assert_eq!(
            s.model_step,
            ModelPickerStep::Thinking,
            "model pick advances to step 2"
        );
        s.draft_effort = Some("high".to_string());
        select_draft_model(&mut s, Some("kimi-k3".to_string()));
        assert_eq!(
            s.draft_effort.as_deref(),
            Some("high"),
            "supported effort carries over"
        );
        // Switching to the saved default applies the same rule.
        s.draft_effort = Some("xhigh".to_string());
        select_draft_model(&mut s, None);
        assert_eq!(s.draft_model, None);
        assert_eq!(
            s.draft_effort.as_deref(),
            Some("xhigh"),
            "generic ladder of the default supports xhigh"
        );
    }

    #[test]
    fn picker_default_comes_from_botinfo_when_settings_never_loaded() {
        // Regression ("New chat → /models shows Kimi K3 as default even
        // though Settings shows DeepSeek"): the daemon broadcasts the
        // saved model in BotInfo.model_role_default on every list_bots,
        // but the desktop Bot used to discard it, so the picker fell
        // back to kimi-k3 until Settings was opened. With EMPTY local
        // settings text, the BotInfo value must drive effective/chosen/
        // first (and thereby the Default badge, which compares to
        // effective in `models_panel`).
        let mut s = demo_state();
        assert!(s.settings.default_model.text.is_empty());
        apply_bots(
            &mut s,
            &[serde_json::json!({
                "id": "default",
                "model_role_default": "deepseek-v4.1-flash",
                "agents_md": "",
                "is_default": true
            })],
        );
        assert_eq!(
            effective_default_model(&s),
            "deepseek-v4.1-flash",
            "BotInfo wins over empty settings text"
        );
        assert_eq!(picker_chosen_model(&s), "deepseek-v4.1-flash");
        assert_eq!(
            model_picker_options(&s)[0],
            "deepseek-v4.1-flash",
            "picker lists the effective default first"
        );
        // BotInfo still wins over a (stale/unloaded) settings text.
        s.settings.default_model.text = "kimi-k3".to_string();
        assert_eq!(effective_default_model(&s), "deepseek-v4.1-flash");
        // Without a BotInfo value, the settings text is the fallback…
        let mut s2 = demo_state();
        s2.settings.default_model.text = "glm-5.4".to_string();
        assert_eq!(effective_default_model(&s2), "glm-5.4");
        // …and with neither, the built-in kimi-k3.
        let s3 = demo_state();
        assert_eq!(effective_default_model(&s3), "kimi-k3");
    }

    #[test]
    fn opening_picker_before_settings_reloads_and_sanitizes_effort() {
        // `open_panel` reloads the saved defaults before asking for
        // models, so the armed picker effort is sanitized against the
        // effective (Flash, via BotInfo) model even though Settings was
        // never opened: xhigh drops to Auto, high is kept. BotInfo
        // precedence makes this independent of the on-disk file the
        // reload reads.
        let mut s = demo_state();
        apply_bots(
            &mut s,
            &[serde_json::json!({
                "id": "default",
                "model_role_default": "deepseek-v4.1-flash",
                "agents_md": "",
                "is_default": true
            })],
        );
        s.models = vec![ModelEntry {
            id: "deepseek-v4.1-flash".to_string(),
            efforts: vec!["low".to_string(), "high".to_string(), "max".to_string()],
            reasoning: true,
            context: Some(1_000_000),
            has_metadata: true,
        }];
        s.draft_effort = Some("xhigh".to_string());
        open_panel(&mut s, MODELS_PANEL_KEY);
        assert_eq!(
            s.draft_effort, None,
            "xhigh not offered by Flash resets to Auto on picker open"
        );
        s.draft_effort = Some("high".to_string());
        open_panel(&mut s, MODELS_PANEL_KEY);
        assert_eq!(
            s.draft_effort.as_deref(),
            Some("high"),
            "supported high kept on picker open"
        );
    }

    #[test]
    fn send_clears_one_shot_model_and_effort() {
        let mut s = demo_state();
        s.draft = TextEdit::new("hello there");
        s.draft_model = Some("deepseek-v4.1-flash".to_string());
        s.draft_effort = Some("high".to_string());
        let mut tx = Tx::default();
        send_current(&mut s, &mut tx);
        assert_eq!(s.draft_model, None, "model consumed by the send");
        assert_eq!(s.draft_effort, None, "effort consumed by the send");
    }

    #[test]
    fn session_switches_clear_one_shot_model_and_effort() {
        fn dirty(s: &mut State) {
            s.draft_model = Some("deepseek-v4.1-flash".to_string());
            s.draft_effort = Some("high".to_string());
            s.model_query.replace_text("deep");
            s.model_sel = Some(0);
            s.model_step = ModelPickerStep::Thinking;
        }
        fn assert_cleared(s: &State, what: &str) {
            assert_eq!(s.draft_model, None, "{what}: model cleared");
            assert_eq!(s.draft_effort, None, "{what}: effort cleared");
            assert!(s.model_query.text.is_empty(), "{what}: query cleared");
            assert_eq!(s.model_sel, None, "{what}: highlight cleared");
            assert_eq!(
                s.model_step,
                ModelPickerStep::Models,
                "{what}: step reset to 1"
            );
        }
        let mut s = demo_state();
        dirty(&mut s);
        new_chat(&mut s);
        assert_cleared(&s, "new_chat");
        dirty(&mut s);
        open_bot(&mut s, "data-bot");
        assert_cleared(&s, "open_bot");
        dirty(&mut s);
        open_session_by_id(&mut s, "demo-launch");
        assert_cleared(&s, "open_session_by_id");
    }

    #[test]
    fn slash_models_row_opens_panel_and_clears_trigger() {
        let mut s = demo_state();
        s.draft.replace_text("/mo");
        let open = popup_open(&s).expect("slash popup open");
        assert_eq!(open.kind, TriggerKind::Command);
        let ci = open
            .items
            .iter()
            .find_map(|i| match i {
                PopupItem::Command(ci) if SLASH_COMMANDS[*ci].name == "models" => Some(*ci),
                _ => None,
            })
            .expect("models row");
        accept_popup_item(&mut s, PopupItem::Command(ci));
        assert!(s.expanded.contains(MODELS_PANEL_KEY), "models panel open");
        assert_eq!(s.draft.text, "", "trigger text cleared");
        assert!(popup_open(&s).is_none(), "panel and popup never both open");
    }

    #[test]
    fn popup_and_panel_taps_keep_composer_focus() {
        // Opening the `/models` panel moves typing to its focused
        // search field; picking a model advances to step 2 (its
        // thinking options replace the model list), and picking an
        // option closes the panel and hands focus back to the
        // composer — so keys typed afterwards (scripted or real)
        // reach the text field and the next `/…`/`@…` popup can open
        // without re-clicking it.
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            s.draft = TextEdit::new("/mo");
            s.draft.focused = true;
        });
        r.frame(1.0 / 60.0);
        assert!(
            popup_open(&r.state).is_some(),
            "slash popup open in the session composer"
        );
        // Let the popup's enter transition settle so its tap point is final.
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        let (x, y) = r.find("slash-cmd/models").expect("models slash row");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert!(r.state.expanded.contains(MODELS_PANEL_KEY), "panel open");
        assert!(
            r.state.model_query.focused,
            "panel opens with its search field focused"
        );
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        let (x, y) = r.find("model-item/kimi-k3").expect("kimi-k3 row");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.draft_model.as_deref(), Some("kimi-k3"));
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "selecting a model keeps the panel open for thinking"
        );
        assert_eq!(
            r.state.model_step,
            ModelPickerStep::Thinking,
            "model tap advances to step 2"
        );
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.find("model-item/deepseek-v4.1-flash").is_none(),
            "step 2 replaces the model list"
        );
        assert!(r.find("model-back").is_some(), "step 2 shows Back");
        let (x, y) = r.find("model-effort/high").expect("high effort chip");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.draft_effort.as_deref(), Some("high"));
        assert!(
            !r.state.expanded.contains(MODELS_PANEL_KEY),
            "picking a thinking option closes the panel"
        );
        assert_eq!(
            r.state.model_step,
            ModelPickerStep::Models,
            "close resets the picker to step 1"
        );
        assert!(
            r.state.draft.focused,
            "option tap returns focus to the composer"
        );
        for ch in ["/", "u", "s", "a", "g", "e"] {
            r.key(rune::KeyEvent {
                key: Key::Text(ch.into()),
                mods: rune::Mods::default(),
            });
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.draft.text, "/usage", "keys reach the composer");
        assert!(popup_open(&r.state).is_some(), "next slash popup opens");
    }

    #[test]
    fn models_panel_search_filters_arrows_wrap_and_enter_picks() {
        fn entry(id: &str, efforts: &[&str], reasoning: bool) -> ModelEntry {
            ModelEntry {
                id: id.to_string(),
                efforts: efforts.iter().map(|s| s.to_string()).collect(),
                reasoning,
                context: Some(1_000_000),
                has_metadata: true,
            }
        }
        fn settle(r: &mut Runtime<State>) {
            for _ in 0..30 {
                r.frame(1.0 / 60.0);
            }
        }
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            s.models = vec![
                entry("deepseek-v4.1-flash", &["low", "high", "max"], true),
                entry("deepseek-v4-pro", &["high", "max"], true),
                entry("kimi-k3", &[], false),
            ];
            open_panel(s, MODELS_PANEL_KEY);
        });
        settle(&mut r);
        assert!(r.find("model-search").is_some(), "search field mounted");
        assert!(
            r.state.model_query.focused,
            "search focused the moment the panel opens"
        );
        // No match: honest empty line, Enter is a no-op.
        composer_type(&mut r, "zzz");
        assert_eq!(r.state.model_query.text, "zzz");
        assert!(r.find("model-empty").is_some(), "no-match line shown");
        assert!(r.find("model-item/kimi-k3").is_none(), "no rows remain");
        composer_key(&mut r, Key::Enter);
        assert_eq!(
            r.state.draft_model, None,
            "Enter with no matches picks nothing"
        );
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "panel stays open"
        );
        for _ in 0..3 {
            composer_key(&mut r, Key::Backspace);
        }
        assert!(r.state.model_query.text.is_empty(), "query backspaced away");
        // Live filter: only matching rows render.
        composer_type(&mut r, "deep");
        assert_eq!(r.state.model_query.text, "deep");
        assert!(
            r.find("model-item/deepseek-v4.1-flash").is_some(),
            "matching row stays"
        );
        assert!(
            r.find("model-item/deepseek-v4-pro").is_some(),
            "matching row stays"
        );
        assert!(
            r.find("model-item/kimi-k3").is_none(),
            "non-matching row filtered out"
        );
        assert_eq!(r.state.model_sel, None, "typing resets the highlight");
        // Arrows wrap among the filtered rows; Enter picks the
        // highlighted model and advances to its thinking step.
        composer_key(&mut r, Key::Down);
        assert_eq!(r.state.model_sel, Some(0), "first Down highlights row 0");
        composer_key(&mut r, Key::Down);
        assert_eq!(r.state.model_sel, Some(1), "second Down highlights row 1");
        composer_key(&mut r, Key::Down);
        assert_eq!(r.state.model_sel, Some(0), "Down wraps to the first row");
        composer_key(&mut r, Key::Up);
        assert_eq!(r.state.model_sel, Some(1), "Up wraps to the last row");
        composer_key(&mut r, Key::Enter);
        assert_eq!(
            r.state.draft_model.as_deref(),
            Some("deepseek-v4-pro"),
            "Enter picks the highlighted model"
        );
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "panel stays open for thinking"
        );
        assert_eq!(
            r.state.model_step,
            ModelPickerStep::Thinking,
            "Enter on a model advances to step 2"
        );
        assert!(r.state.model_query.text.is_empty(), "query cleared on pick");
        settle(&mut r);
        assert!(
            r.find("model-item/kimi-k3").is_none(),
            "step 2 replaces the model list"
        );
        assert!(
            r.find("model-effort/max").is_some(),
            "picked model's thinking options shown"
        );
        assert!(r.find("model-back").is_some(), "step 2 shows Back");
        assert_eq!(
            draft_selection_summary(&r.state),
            "deepseek-v4-pro \u{00b7} Auto \u{00b7} Applies to your next message",
            "footer summary shows the one-shot selection"
        );
        // Thinking option for the picked model: sets the one-shot
        // effort, closes the panel, refocuses the composer.
        settle(&mut r);
        let (x, y) = r.find("model-effort/max").expect("max effort chip");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.draft_effort.as_deref(), Some("max"));
        assert!(
            !r.state.expanded.contains(MODELS_PANEL_KEY),
            "thinking pick closes the panel"
        );
        assert_eq!(
            r.state.model_step,
            ModelPickerStep::Models,
            "close resets the picker to step 1"
        );
        assert!(r.state.draft.focused, "composer regains focus");
        assert_eq!(
            turn_options_json(&r.state),
            serde_json::json!({ "models": ["deepseek-v4-pro"], "effort": "max" }),
            "model + effort ride the next send"
        );
        // Reopen via the composer label: always step 1 (the model
        // list), never straight back to step 2. Picking the model
        // again advances; Auto then clears the effort to absence.
        settle(&mut r);
        let (x, y) = r.find("composer-model-label").expect("model label");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        settle(&mut r);
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "label reopens the panel"
        );
        assert_eq!(
            r.state.model_step,
            ModelPickerStep::Models,
            "reopen starts at step 1"
        );
        let (x, y) = r
            .find("model-item/deepseek-v4-pro")
            .expect("deepseek-v4-pro row");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert_eq!(
            r.state.model_step,
            ModelPickerStep::Thinking,
            "model tap advances to step 2"
        );
        settle(&mut r);
        let (x, y) = r.find("model-effort/auto").expect("auto effort chip");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.draft_effort, None, "Auto option clears the effort");
        assert_eq!(
            turn_options_json(&r.state),
            serde_json::json!({ "models": ["deepseek-v4-pro"] }),
            "no effort key after Auto"
        );
    }

    #[test]
    fn models_panel_escape_clears_query_then_closes() {
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| open_panel(s, MODELS_PANEL_KEY));
        composer_type(&mut r, "dat");
        assert_eq!(r.state.model_query.text, "dat");
        composer_key(&mut r, Key::Escape);
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "first Esc only clears the query"
        );
        assert!(r.state.model_query.text.is_empty(), "query cleared");
        assert!(r.state.model_query.focused, "search keeps focus");
        composer_key(&mut r, Key::Escape);
        assert!(
            !r.state.expanded.contains(MODELS_PANEL_KEY),
            "second Esc closes the panel"
        );
        assert_eq!(
            r.state.model_step,
            ModelPickerStep::Models,
            "close resets the picker to step 1"
        );
        assert!(r.state.draft.focused, "composer regains focus");
    }

    #[test]
    fn models_panel_two_step_back_escape_and_enter_effort() {
        fn entry(id: &str, efforts: &[&str], reasoning: bool) -> ModelEntry {
            ModelEntry {
                id: id.to_string(),
                efforts: efforts.iter().map(|s| s.to_string()).collect(),
                reasoning,
                context: Some(1_000_000),
                has_metadata: true,
            }
        }
        fn settle(r: &mut Runtime<State>) {
            for _ in 0..30 {
                r.frame(1.0 / 60.0);
            }
        }
        fn tap(r: &mut Runtime<State>, key: &str) {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} present"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
            r.frame(1.0 / 60.0);
        }
        // Picker order: effective default first, then the daemon list
        // deduped (the effective default is the saved/BotInfo model,
        // so Flash's index varies — assertions compute it); flash
        // thinking = [Auto, Low, High, Max].
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            s.models = vec![
                entry("deepseek-v4.1-flash", &["low", "high", "max"], true),
                entry("deepseek-v4-pro", &["high", "max"], true),
                entry("kimi-k3", &[], false),
            ];
            open_panel(s, MODELS_PANEL_KEY);
        });
        settle(&mut r);
        assert_eq!(r.state.model_step, ModelPickerStep::Models);
        // Step 1: Enter on the first filtered model advances to step 2.
        composer_type(&mut r, "deep");
        composer_key(&mut r, Key::Enter);
        assert_eq!(
            r.state.draft_model.as_deref(),
            Some("deepseek-v4.1-flash"),
            "Enter picks the first filtered model"
        );
        assert_eq!(r.state.model_step, ModelPickerStep::Thinking);
        assert!(r.state.model_query.text.is_empty(), "query cleared");
        settle(&mut r);
        assert!(r.find("model-back").is_some(), "step 2 shows Back");
        assert!(
            r.find("model-thinking-model").is_some(),
            "step 2 header shows the model"
        );
        assert!(
            r.find("model-item/kimi-k3").is_none(),
            "model list replaced by thinking options"
        );
        assert!(r.find("model-effort/auto").is_some(), "Auto option shown");
        assert_eq!(
            r.state.model_sel,
            Some(0),
            "highlight starts on the active option (Auto)"
        );
        // Arrows wrap among the thinking options in step 2.
        composer_key(&mut r, Key::Down);
        composer_key(&mut r, Key::Down);
        composer_key(&mut r, Key::Down);
        assert_eq!(r.state.model_sel, Some(3), "Down reaches Max");
        composer_key(&mut r, Key::Down);
        assert_eq!(r.state.model_sel, Some(0), "Down wraps to Auto");
        composer_key(&mut r, Key::Up);
        assert_eq!(r.state.model_sel, Some(3), "Up wraps to Max");
        // Esc on step 2 is Back: step 1, model kept + highlighted,
        // search focused again.
        composer_key(&mut r, Key::Escape);
        assert_eq!(r.state.model_step, ModelPickerStep::Models, "Esc = Back");
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "panel stays open on Back"
        );
        assert_eq!(
            r.state.draft_model.as_deref(),
            Some("deepseek-v4.1-flash"),
            "Back keeps the provisional model"
        );
        assert_eq!(
            r.state.model_sel,
            model_picker_options(&r.state)
                .iter()
                .position(|m| m == "deepseek-v4.1-flash"),
            "picked row highlighted (its index follows the effective default)"
        );
        assert!(r.state.model_query.focused, "search regains focus");
        settle(&mut r);
        assert!(
            r.find("model-item/kimi-k3").is_some(),
            "model list back on step 1"
        );
        assert!(
            r.find("model-effort/max").is_none(),
            "thinking options gone on step 1"
        );
        // Enter on the highlighted model re-advances; the Back
        // button then returns the same way Esc did.
        composer_key(&mut r, Key::Enter);
        assert_eq!(r.state.model_step, ModelPickerStep::Thinking);
        settle(&mut r);
        tap(&mut r, "model-back");
        assert_eq!(r.state.model_step, ModelPickerStep::Models, "Back button");
        assert_eq!(
            r.state.model_sel,
            model_picker_options(&r.state)
                .iter()
                .position(|m| m == "deepseek-v4.1-flash"),
            "picked row highlighted (its index follows the effective default)"
        );
        // Re-advance and click Auto: closes, effort absent, composer focused.
        composer_key(&mut r, Key::Enter);
        assert_eq!(r.state.model_step, ModelPickerStep::Thinking);
        settle(&mut r);
        tap(&mut r, "model-effort/auto");
        assert_eq!(r.state.draft_effort, None, "Auto clears the effort");
        assert_eq!(
            r.state.draft_model.as_deref(),
            Some("deepseek-v4.1-flash"),
            "model kept after Auto"
        );
        assert!(
            !r.state.expanded.contains(MODELS_PANEL_KEY),
            "thinking pick closes the panel"
        );
        assert_eq!(r.state.model_step, ModelPickerStep::Models);
        assert!(r.state.draft.focused, "composer regains focus");
        assert_eq!(
            turn_options_json(&r.state),
            serde_json::json!({ "models": ["deepseek-v4.1-flash"] }),
            "Auto sends no effort key"
        );
        // Reopen (step 1), tap the model (step 2), arrows + Enter on
        // Max: closes with model + effort on the wire.
        settle(&mut r);
        tap(&mut r, "composer-model-label");
        settle(&mut r);
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "label reopens the panel"
        );
        assert_eq!(
            r.state.model_step,
            ModelPickerStep::Models,
            "reopen starts at step 1"
        );
        tap(&mut r, "model-item/deepseek-v4.1-flash");
        assert_eq!(
            r.state.model_step,
            ModelPickerStep::Thinking,
            "model tap advances to step 2"
        );
        settle(&mut r);
        composer_key(&mut r, Key::Up);
        assert_eq!(r.state.model_sel, Some(3), "Up from Auto wraps to Max");
        composer_key(&mut r, Key::Enter);
        assert_eq!(r.state.draft_effort.as_deref(), Some("max"));
        assert!(
            !r.state.expanded.contains(MODELS_PANEL_KEY),
            "Enter pick closes the panel"
        );
        assert!(r.state.draft.focused, "composer regains focus");
        assert_eq!(
            turn_options_json(&r.state),
            serde_json::json!({ "models": ["deepseek-v4.1-flash"], "effort": "max" }),
            "model + effort ride the next send"
        );
    }

    /// Focus the composer the way the pointer does, then drive keys
    /// through the Runtime (not `composer_on_key` directly).
    fn focus_composer_via_pointer(r: &mut Runtime<State>) {
        r.frame(0.0);
        let (x, y) = r.find("composer").expect("composer field");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(r.state.draft.focused, "pointer press focuses the composer");
    }

    fn composer_key(r: &mut Runtime<State>, key: Key) {
        r.key(rune::KeyEvent {
            key,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
    }

    fn composer_type(r: &mut Runtime<State>, text: &str) {
        for ch in text.chars() {
            composer_key(r, Key::Text(ch.to_string()));
        }
    }

    fn user_item_count(r: &Runtime<State>) -> usize {
        r.state
            .cur()
            .map(|ses| {
                ses.items
                    .iter()
                    .filter(|i| matches!(i, Item::User { .. }))
                    .count()
            })
            .unwrap_or(0)
    }

    fn row_fill(r: &Runtime<State>, key: &str) -> Color {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("row {key} present"))
            .fill
    }

    #[test]
    fn slash_popup_arrows_then_enter_accepts_via_runtime_keys() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        let sent_before = user_item_count(&r);
        composer_type(&mut r, "/mo");
        assert_eq!(r.state.draft.text, "/mo");
        assert!(popup_open(&r.state).is_some(), "slash popup open");
        assert_eq!(r.state.popup_sel, None, "no selection before arrows");
        composer_key(&mut r, Key::Down);
        assert_eq!(r.state.popup_sel, Some(0), "first Down selects row 0");
        composer_key(&mut r, Key::Down);
        // `/mo` may match only one command in demo data; a second Down
        // wraps/clamps within the open list, so assert a selection
        // exists and Enter accepts it without sending.
        let sel = r.state.popup_sel.expect("arrow selection made");
        let open = popup_open(&r.state).expect("slash popup still open");
        let item = open.items[sel];
        composer_key(&mut r, Key::Enter);
        assert_eq!(
            user_item_count(&r),
            sent_before,
            "Enter on a selection accepts, never sends"
        );
        match item {
            PopupItem::Command(ci) if SLASH_COMMANDS[ci].name == "models" => {
                assert!(
                    r.state.expanded.contains(MODELS_PANEL_KEY),
                    "models row opened its panel"
                );
                assert_eq!(r.state.draft.text, "", "trigger cleared");
            }
            PopupItem::Command(ci) => {
                assert_eq!(
                    r.state.draft.text,
                    format!("/{} ", SLASH_COMMANDS[ci].name),
                    "insert command accepted"
                );
            }
            PopupItem::Skill(si) => {
                assert_eq!(
                    r.state.draft.text,
                    format!("/{} ", r.state.library.skills.skills[si].name),
                    "skill row accepted"
                );
            }
            PopupItem::Bot(_) => panic!("slash popup holds no bot rows"),
        }
    }

    #[test]
    fn slash_popup_down_down_enter_selects_second_row_via_runtime_keys() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        let sent_before = user_item_count(&r);
        composer_type(&mut r, "/");
        assert!(popup_open(&r.state).is_some(), "slash popup open");
        composer_key(&mut r, Key::Down);
        assert_eq!(r.state.popup_sel, Some(0), "Down selects first command");
        // The highlight fill tweens in (SNAP): let it land before reading it.
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(
            row_fill(&r, "slash-cmd/compact"),
            c(SURFACE2),
            "first row highlighted"
        );
        composer_key(&mut r, Key::Down);
        assert_eq!(r.state.popup_sel, Some(1), "second Down selects models");
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(
            row_fill(&r, "slash-cmd/models"),
            c(SURFACE2),
            "second row highlighted"
        );
        assert_ne!(
            row_fill(&r, "slash-cmd/compact"),
            c(SURFACE2),
            "highlight moved off the first row"
        );
        composer_key(&mut r, Key::Enter);
        assert_eq!(user_item_count(&r), sent_before, "accept, do not send");
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "Enter accepted the models row"
        );
        assert_eq!(r.state.draft.text, "", "trigger cleared by accept");
    }

    #[test]
    fn slash_popup_up_then_enter_accepts_last_row_via_runtime_keys() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        let sent_before = user_item_count(&r);
        composer_type(&mut r, "/");
        assert!(popup_open(&r.state).is_some(), "slash popup open");
        composer_key(&mut r, Key::Up);
        let open = popup_open(&r.state).expect("slash popup still open");
        let last = *open.items.last().expect("rows present");
        assert_eq!(
            r.state.popup_sel,
            Some(open.items.len() - 1),
            "Up with no selection lands on the last row"
        );
        composer_key(&mut r, Key::Enter);
        assert_eq!(user_item_count(&r), sent_before, "accept, do not send");
        match last {
            PopupItem::Command(ci) => match SLASH_COMMANDS[ci].action {
                SlashAction::Recall => assert_eq!(
                    r.state.draft.text, "amazing, what are people saying so far?",
                    "/undo row recalled the last user message"
                ),
                SlashAction::Insert => assert_eq!(
                    r.state.draft.text,
                    format!("/{} ", SLASH_COMMANDS[ci].name),
                    "insert command accepted"
                ),
                SlashAction::OpenModels => {
                    assert!(r.state.expanded.contains(MODELS_PANEL_KEY));
                }
                SlashAction::OpenUsage => {
                    assert!(r.state.expanded.contains(USAGE_PANEL_KEY));
                }
            },
            PopupItem::Skill(si) => assert_eq!(
                r.state.draft.text,
                format!("/{} ", r.state.library.skills.skills[si].name),
                "skill row accepted"
            ),
            PopupItem::Bot(_) => panic!("slash popup holds no bot rows"),
        }
    }

    #[test]
    fn mention_popup_arrows_then_enter_forms_pill_via_runtime_keys() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        let sent_before = user_item_count(&r);
        composer_type(&mut r, "@da");
        assert_eq!(r.state.draft.text, "@da");
        assert!(popup_open(&r.state).is_some(), "mention popup open");
        composer_key(&mut r, Key::Down);
        assert_eq!(r.state.popup_sel, Some(0), "Down selects data-bot");
        composer_key(&mut r, Key::Enter);
        assert_eq!(user_item_count(&r), sent_before, "accept, do not send");
        assert_eq!(r.state.draft.text, "Data Bot ", "pill formed, no send");
        let pills: Vec<(std::ops::Range<usize>, String)> = r
            .state
            .draft
            .pills()
            .map(|(rg, id)| (rg, id.to_string()))
            .collect();
        assert_eq!(pills, vec![(0..8, "data-bot".to_string())]);
    }

    #[test]
    fn plain_enter_with_popup_open_but_no_selection_still_sends_via_runtime_keys() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        let sent_before = user_item_count(&r);
        composer_type(&mut r, "/mo");
        assert!(popup_open(&r.state).is_some(), "slash popup open");
        assert_eq!(r.state.popup_sel, None, "no arrow selection");
        composer_key(&mut r, Key::Enter);
        assert_eq!(
            user_item_count(&r),
            sent_before + 1,
            "plain Enter still sends (existing design)"
        );
        assert!(r.state.draft.text.is_empty(), "draft cleared on send");
        assert!(
            !r.state.expanded.contains(MODELS_PANEL_KEY),
            "no popup accept happened"
        );
    }

    #[test]
    fn enter_with_popup_closed_sends_via_runtime_keys() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        composer_type(&mut r, "hello there");
        assert!(popup_open(&r.state).is_none(), "no popup");
        let sent_before = user_item_count(&r);
        composer_key(&mut r, Key::Enter);
        assert_eq!(user_item_count(&r), sent_before + 1, "Enter sends");
        assert!(r.state.draft.text.is_empty(), "draft cleared on send");
    }

    #[test]
    fn composer_bar_expands_and_ring_fades_on_field_focus() {
        fn bar(r: &Runtime<State>) -> (f32, [f32; 4]) {
            let e = r
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("composer-bar") && !e.exiting)
                .expect("composer bar present");
            (e.scale, e.rect)
        }
        fn ring(r: &Runtime<State>) -> Option<(f32, [f32; 4])> {
            // Includes an exiting ring (blur fade-out still playing).
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("composer-ring"))
                .map(|e| (e.opacity, e.rect))
        }
        fn settle(r: &mut Runtime<State>) {
            for _ in 0..90 {
                r.frame(1.0 / 60.0);
            }
        }

        let mut r = rt();
        r.frame(0.0);
        assert!(
            !r.state.draft.focused,
            "demo starts with the field unfocused"
        );
        // The rest scale is a finite sequence (1.0 -> 0.98): it plays
        // once as a settle-in at launch, then holds its final pose.
        settle(&mut r);
        let (rest_scale, rest_rect) = bar(&r);
        assert!(
            (rest_scale - 0.98).abs() < 0.005,
            "unfocused bar rests at 0.98 paint scale: {rest_scale}"
        );
        assert!(ring(&r).is_none(), "ring unmounted at rest");
        let rest_cx = rest_rect[0] + rest_rect[2] / 2.0;
        let rest_cy = rest_rect[1] + rest_rect[3] / 2.0;

        // Press the field centre to focus it. (Hit-through with the
        // ring visible is proven below on the model label; here the
        // ring mounts as a result of this very press.)
        let (x, y) = r.find("composer").expect("composer field");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        // Sample the tweens: some frame must catch scale and ring
        // strictly between their endpoints (neither instant nor stuck).
        let mut saw_mid_scale = false;
        let mut saw_mid_ring = false;
        let mut samples: Vec<(f32, f32)> = Vec::new();
        for _ in 0..12 {
            r.frame(1.0 / 60.0);
            let (s, _) = bar(&r);
            saw_mid_scale |= s > 0.98 && s < 1.0;
            let o = ring(&r).map_or(0.0, |(o, _)| o);
            saw_mid_ring |= o > 0.0 && o < 1.0;
            samples.push((s, o));
        }
        assert!(
            r.state.draft.focused,
            "field-centre press focuses the field"
        );
        assert!(
            saw_mid_scale,
            "bar scale tweens 0.98 -> 1.0, not instant: {samples:?}"
        );
        assert!(
            saw_mid_ring,
            "ring opacity tweens 0 -> 1, not instant: {samples:?}"
        );

        settle(&mut r);
        let (focus_scale, focus_rect) = bar(&r);
        assert!(
            (focus_scale - 1.0).abs() < 0.005,
            "focused bar settles at 1.0: {focus_scale}"
        );
        let (ring_opacity, ring_rect) = ring(&r).expect("ring mounted when focused");
        assert!(
            (ring_opacity - 1.0).abs() < 0.005,
            "ring settles visible: {ring_opacity}"
        );
        // Centre pivot: the painted rect grows about the same centre
        // (layout box unchanged) — rest width is the focused width
        // painted at 0.98.
        let focus_cx = focus_rect[0] + focus_rect[2] / 2.0;
        let focus_cy = focus_rect[1] + focus_rect[3] / 2.0;
        assert!(
            (focus_cx - rest_cx).abs() <= 1.0 && (focus_cy - rest_cy).abs() <= 1.0,
            "scale pivots about the centre: rest {rest_rect:?} focused {focus_rect:?}"
        );
        assert!(
            (focus_rect[2] - rest_rect[2] / 0.98).abs() < 1.5,
            "painted width grows by exactly the scale: rest {} focused {}",
            rest_rect[2],
            focus_rect[2]
        );
        // Ring geometry at scale 1.0: pinned 2px outside the bar.
        assert!(
            (ring_rect[0] - (focus_rect[0] - 2.0)).abs() <= 1.5
                && (ring_rect[1] - (focus_rect[1] - 2.0)).abs() <= 1.5
                && (ring_rect[2] - (focus_rect[2] + 4.0)).abs() <= 1.5
                && (ring_rect[3] - (focus_rect[3] + 4.0)).abs() <= 1.5,
            "ring pinned 2px outside the bar: ring {ring_rect:?} bar {focus_rect:?}"
        );

        // Hit-through with the ring fully visible: it covers the
        // whole bar, so a press on the model label (under the ring's
        // rect) must still reach the button. Opening the panel takes
        // typing to its search field by design, so the composer
        // field itself blurs.
        r.update(|s, _| s.draft_model = Some("kimi-k3".to_string()));
        r.frame(1.0 / 60.0);
        let (x, y) = r.find("composer-model-label").expect("model label");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.expanded.contains(MODELS_PANEL_KEY),
            "model-label press reaches through the visible ring"
        );
        assert!(
            r.state.model_query.focused,
            "opened panel focuses its search field"
        );

        // Blur from the transcript: bar and ring rest again, both
        // tweening back (ring as an exit fade).
        let (x, y) = r.find("stream-wrap").expect("stream transcript");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        let mut saw_mid_blur_scale = false;
        let mut saw_exit_ring = false;
        let mut blur_samples: Vec<(f32, f32)> = Vec::new();
        for _ in 0..12 {
            r.frame(1.0 / 60.0);
            let (s, _) = bar(&r);
            saw_mid_blur_scale |= s > 0.98 && s < 1.0;
            let o = ring(&r).map_or(0.0, |(o, _)| o);
            saw_exit_ring |= o > 0.0 && o < 1.0;
            blur_samples.push((s, o));
        }
        assert!(!r.state.draft.focused, "transcript press blurs the field");
        assert!(
            saw_mid_blur_scale,
            "blur scale tweens 1.0 -> 0.98: {blur_samples:?}"
        );
        assert!(saw_exit_ring, "ring fades out on blur: {blur_samples:?}");
        settle(&mut r);
        let (blur_scale, _) = bar(&r);
        assert!(
            (blur_scale - 0.98).abs() < 0.005,
            "blurred bar rests at 0.98 again: {blur_scale}"
        );
        assert!(ring(&r).is_none(), "ring unmounted after blur settles");

        // Reduce Motion: no rest shrink, and the ring lands at once.
        let mut r = rt();
        r.set_system_reduced_motion(true);
        r.frame(0.0);
        let (rm_scale, _) = bar(&r);
        assert!(
            (rm_scale - 1.0).abs() < 0.005,
            "Reduce Motion rest scale is 1.0 (no shrink): {rm_scale}"
        );
        assert!(ring(&r).is_none(), "Reduce Motion ring unmounted at rest");
        let (x, y) = r.find("composer").expect("composer field");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(r.state.draft.focused, "Reduce Motion press still focuses");
        let rm_ring = ring(&r).expect("Reduce Motion ring mounted on focus");
        assert!(
            rm_ring.0 > 0.99,
            "Reduce Motion ring appears without tween: {}",
            rm_ring.0
        );
        let (rm_focus_scale, _) = bar(&r);
        assert!(
            (rm_focus_scale - 1.0).abs() < 0.005,
            "Reduce Motion focused scale stays 1.0: {rm_focus_scale}"
        );
    }

    /// Rect + caret of a mounted element by key (rect is `[x, y, w, h]`).
    fn composer_elem(r: &Runtime<State>, key: &str) -> ([f32; 4], Option<[f32; 4]>) {
        let e = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("element {key} present"));
        (e.rect, e.caret)
    }

    /// The auto-grow viewport inside the bar, slot disjoint from the
    /// field, and the caret — the text's right edge when parked at the
    /// end, as after typing — inside the bar and left of the slot.
    /// The field's own rect is its full content height, which legitimately
    /// extends past the viewport once the text scrolls inside the cap,
    /// so containment is asserted on the viewport (the shown text
    /// window), not on the unscrolled content rect.
    fn assert_composer_text_inside_bar(r: &Runtime<State>) {
        let (bar, _) = composer_elem(r, "composer-bar");
        let (viewport, _) = composer_elem(r, "composer-scroll");
        let (field, caret) = composer_elem(r, "composer");
        let els = r.elements();
        let slot = ["composer-slot-send", "composer-slot-stop"]
            .iter()
            .find_map(|k| {
                els.iter()
                    .find(|e| e.key.as_deref() == Some(*k) && !e.exiting)
                    .map(|e| e.rect)
            })
            .expect("composer slot present");
        assert!(
            viewport[0] >= bar[0] - 0.5
                && viewport[1] >= bar[1] - 0.5
                && viewport[0] + viewport[2] <= bar[0] + bar[2] + 0.5
                && viewport[1] + viewport[3] <= bar[1] + bar[3] + 0.5,
            "viewport {viewport:?} inside bar {bar:?}"
        );
        assert!(
            field[0] >= bar[0] - 0.5
                && field[0] + field[2] <= bar[0] + bar[2] + 0.5
                && field[0] + field[2] <= slot[0] + 0.5,
            "field {field:?} horizontally inside bar {bar:?}, disjoint from slot {slot:?}"
        );
        let caret = caret.expect("focused composer caret");
        assert!(
            caret[0] >= bar[0] - 0.5
                && caret[1] >= bar[1] - 0.5
                && caret[0] + caret[2] <= bar[0] + bar[2] + 0.5
                && caret[1] + caret[3] <= bar[1] + bar[3] + 0.5,
            "caret {caret:?} inside bar {bar:?}"
        );
        assert!(
            caret[0] < slot[0],
            "caret {caret:?} left of send slot {slot:?}"
        );
    }

    /// Let the auto-grow height spring and the caret reveal settle.
    fn settle_composer(r: &mut Runtime<State>) {
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn composer_long_unbroken_word_stays_inside_bar() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        composer_type(&mut r, &"adfa".repeat(75));
        // Let the height spring settle (typing retargets it per key).
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.draft.text.len(), 300);
        assert!(r.state.draft.focused, "composer still focused");
        // The bar grew past its single-line height for the wrapped word,
        // without exceeding the cap.
        let (bar, _) = composer_elem(&r, "composer-bar");
        assert!(
            bar[3] > COMPOSER_BAR_MIN_H && bar[3] <= COMPOSER_BAR_MAX_H + 0.5,
            "bar grew beyond single-line height, within cap: {bar:?}"
        );
        assert_composer_text_inside_bar(&r);
    }

    #[test]
    fn composer_long_spaced_text_still_wraps_inside_bar() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        composer_type(&mut r, &"word ".repeat(80));
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.draft.text.len(), 400);
        let (bar, _) = composer_elem(&r, "composer-bar");
        assert!(
            bar[3] > COMPOSER_BAR_MIN_H && bar[3] <= COMPOSER_BAR_MAX_H + 0.5,
            "spaced text grows the bar line by line, within cap: {bar:?}"
        );
        assert_composer_text_inside_bar(&r);
    }

    #[test]
    fn composer_very_long_text_caps_bar_and_scrolls_with_caret_visible() {
        let mut r = rt();
        focus_composer_via_pointer(&mut r);
        composer_type(&mut r, &"word ".repeat(400));
        settle_composer(&mut r);
        assert_eq!(r.state.draft.text.len(), 2000);
        assert_eq!(
            r.state.draft.focus,
            r.state.draft.text.len(),
            "caret parked at the end after typing"
        );
        // Height stops exactly at the cap: max lines of field + padding.
        let (bar, _) = composer_elem(&r, "composer-bar");
        assert!(
            (bar[3] - COMPOSER_BAR_MAX_H).abs() < 1.5,
            "bar height at the exact cap {COMPOSER_BAR_MAX_H}: {bar:?}"
        );
        let (viewport, _) = composer_elem(&r, "composer-scroll");
        assert!(
            (viewport[3] - COMPOSER_MAX_LINES as f32 * COMPOSER_LINE_H).abs() < 1.5,
            "field viewport capped at {COMPOSER_MAX_LINES} lines: {viewport:?}"
        );
        // The text scrolls inside the capped field, pinned near the
        // bottom so the end caret stays visible.
        let (off, max) = scroll_y(&r, "composer-scroll");
        assert!(
            max > 0.0
                && off > 0.0
                && off <= max + 0.5
                && (max - off) < f64::from(COMPOSER_LINE_H) + 1.0,
            "field scrolled to the caret at the end: off={off} max={max}"
        );
        let (_, caret) = composer_elem(&r, "composer");
        let caret = caret.expect("focused composer caret");
        assert!(
            caret[1] >= viewport[1] - 0.5 && caret[1] + caret[3] <= viewport[1] + viewport[3] + 1.5,
            "caret {caret:?} visible inside the capped viewport {viewport:?}"
        );
        assert_composer_text_inside_bar(&r);
    }

    #[test]
    fn composer_long_word_stays_inside_bar_at_narrow_width() {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(demo_state(), view, (640.0, 800.0), env);
        r.poll = Some(poll);
        focus_composer_via_pointer(&mut r);
        composer_type(&mut r, &"adfa".repeat(75));
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.draft.text.len(), 300);
        let (bar, _) = composer_elem(&r, "composer-bar");
        assert!(
            bar[2] < 720.0 && bar[0] + bar[2] <= 640.0 + 0.5,
            "bar shrinks with the pane: {bar:?}"
        );
        assert!(
            (bar[3] - COMPOSER_BAR_MAX_H).abs() < 1.5,
            "narrow pane caps the bar at the exact max height: {bar:?}"
        );
        assert_composer_text_inside_bar(&r);
    }

    #[test]
    fn composer_popup_pops_in_once_on_open_not_on_filter_edits() {
        fn popup_opacity(r: &Runtime<State>) -> Option<f32> {
            r.elements()
                .into_iter()
                .find(|e| e.path.contains("mention-popup") && !e.exiting)
                .map(|e| e.opacity)
        }
        fn type_char(r: &mut Runtime<State>, ch: &str) {
            r.key(rune::KeyEvent {
                key: Key::Text(ch.into()),
                mods: rune::Mods::default(),
            });
        }
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            s.draft = TextEdit::new("");
            s.draft.focused = true;
        });
        r.frame(1.0 / 60.0);
        // Typing the trigger mounts the popup in the same (instant) typing
        // commit: with `enter_in_instant` it must be mid-entrance, not final.
        type_char(&mut r, "@");
        r.frame(1.0 / 120.0);
        let early = popup_opacity(&r).expect("mention popup mounted");
        assert!(early < 0.5, "popup entering, not landed: opacity {early}");
        for _ in 0..90 {
            r.frame(1.0 / 60.0);
        }
        let settled = popup_opacity(&r).expect("mention popup still mounted");
        assert!(
            (settled - 1.0).abs() < 1e-3,
            "popup settles at final opacity: {settled}"
        );
        // A filter keystroke keeps the same card key/mount: no replay.
        type_char(&mut r, "l");
        r.frame(1.0 / 120.0);
        let after_edit = popup_opacity(&r).expect("mention popup still mounted");
        assert!(
            after_edit > 0.99,
            "filter edit does not restart the entrance: {after_edit}"
        );
    }

    fn t_user(k: &str) -> Item {
        Item::User {
            key: k.into(),
            turn: k.into(),
            text: "hi".into(),
            reactions: Vec::new(),
        }
    }
    fn t_asst(k: &str, text: &str) -> Item {
        Item::Assistant {
            scan: AssistantScan::default(),
            key: k.into(),
            turn: k.into(),
            text: text.into(),
            worked_s: None,
        }
    }
    fn t_tool(k: &str, label: &str, ok: Option<bool>) -> Item {
        Item::Tool {
            key: k.into(),
            call: k.into(),
            label: label.into(),
            ok,
            output: String::new(),
            phrase: String::new(),
            intent: String::new(),
            guardian: None,
        }
    }

    #[test]
    fn send_anchor_waits_for_the_new_user_row() {
        let mut items = vec![t_user("msg/a"), t_asst("msg/b", "x")];
        let prev = last_user_key(&items);
        assert_eq!(
            send_anchor_target(&items, prev.as_deref()),
            None,
            "in flight"
        );
        items.push(t_user("msg/c"));
        assert_eq!(
            send_anchor_target(&items, prev.as_deref()).as_deref(),
            Some("msg/c")
        );
        assert_eq!(
            send_anchor_target(&[t_user("msg/z")], None).as_deref(),
            Some("msg/z")
        );
    }

    #[test]
    fn demo_send_arms_and_resolves_anchor_immediately() {
        let mut s = demo_state();
        // Arm gate inputs (pinned at the bottom of an overflowing
        // transcript): under the send-gating rule a bare demo send
        // without a laid-out scroller never arms.
        s.messages_scroller_session = s.cur().map(|x| x.id.clone());
        {
            let mut pos = s.scroll_pos.lock().unwrap();
            pos.offset = [0.0, 2000.0];
            pos.max = [0.0, 2600.0];
        }
        s.follow_tail = true;
        s.draft = TextEdit::new("hello there");
        let mut tx = Tx::default();
        send_current(&mut s, &mut tx);
        assert!(s.send_anchor.is_none(), "demo row exists, anchor resolved");
        assert!(!s.follow_tail, "anchor landing clears tail-follow");
    }

    #[test]
    fn send_anchor_survives_switch_to_other_session() {
        let mut s = demo_state();
        s.clock_t = 5.0;
        // Anchor armed by a send in demo-launch (its last user row msg/t4),
        // daemon fold still pending.
        s.send_anchor = Some((
            Some("msg/t4".to_string()),
            Some("demo-launch".to_string()),
            5.0,
        ));
        // User switches to another loaded session before the fold lands.
        s.sel = Sel::Session("demo-chat-1".to_string());
        let mut tx = Tx::default();
        try_send_anchor(&mut s, &mut tx);
        assert!(
            s.send_anchor.is_some(),
            "anchor armed for demo-launch was consumed against demo-chat-1 (no session binding)"
        );
        // Back in the bound session with the fold landed, it resolves.
        s.sel = Sel::Session("demo-launch".to_string());
        if let Some(ses) = s.session_mut("demo-launch") {
            ses.items.push(t_user("msg/t5"));
        }
        try_send_anchor(&mut s, &mut tx);
        assert!(
            s.send_anchor.is_none(),
            "anchor resolves once its bound session is current again"
        );
    }

    #[test]
    fn transcript_window_start_snaps_down_to_user_boundary() {
        // Alternating user/assistant, 100 items: target 40 is a user item.
        let alternating: Vec<Item> = (0..100)
            .map(|i| {
                if i % 2 == 0 {
                    t_user(&format!("msg/u{i}"))
                } else {
                    t_asst(&format!("msg/a{i}"), "x")
                }
            })
            .collect();
        assert_eq!(transcript_window_start(&alternating, 60), 40);
        // Target 40 is an assistant item: snap down to the user at 38 so
        // the straddling turn stays whole (window holds 62 items).
        let sparse: Vec<Item> = (0..100)
            .map(|i| {
                if [0usize, 38, 90].contains(&i) {
                    t_user(&format!("msg/u{i}"))
                } else {
                    t_asst(&format!("msg/a{i}"), "x")
                }
            })
            .collect();
        assert_eq!(transcript_window_start(&sparse, 60), 38);
        // No user items at all: full transcript renders.
        let no_user: Vec<Item> = (0..100)
            .map(|i| t_asst(&format!("msg/a{i}"), "x"))
            .collect();
        assert_eq!(transcript_window_start(&no_user, 60), 0);
        // Already fits (exactly `keep`, fewer, empty): full.
        assert_eq!(transcript_window_start(&alternating[..60], 60), 0);
        assert_eq!(transcript_window_start(&alternating[..59], 60), 0);
        assert_eq!(transcript_window_start(&[], 60), 0);
    }

    #[test]
    fn expanded_window_start_steps_to_zero_and_stops() {
        let alternating: Vec<Item> = (0..500)
            .map(|i| {
                if i % 2 == 0 {
                    t_user(&format!("msg/u{i}"))
                } else {
                    t_asst(&format!("msg/a{i}"), "x")
                }
            })
            .collect();
        let mut from = transcript_window_start(&alternating, 60);
        assert_eq!(from, 440);
        while from > 0 {
            let next = expanded_window_start(&alternating, from, 60);
            assert!(next < from, "expand always progresses: {from} -> {next}");
            from = next;
        }
        assert_eq!(from, 0);
        assert_eq!(
            expanded_window_start(&alternating, 0, 60),
            0,
            "0 is a fixed point"
        );
        assert_eq!(
            expanded_window_start(&alternating, 40, 0),
            40,
            "a zero step never moves"
        );
        // Snap: from 100 the target 40 is an assistant item -> user at 38.
        let sparse: Vec<Item> = (0..200)
            .map(|i| {
                if [0usize, 38, 90].contains(&i) {
                    t_user(&format!("msg/u{i}"))
                } else {
                    t_asst(&format!("msg/a{i}"), "x")
                }
            })
            .collect();
        assert_eq!(expanded_window_start(&sparse, 100, 60), 38);
        // No user at/before the target: expand reaches the top (0).
        let late_user: Vec<Item> = (0..200)
            .map(|i| {
                if i == 90 {
                    t_user("msg/u90")
                } else {
                    t_asst(&format!("msg/a{i}"), "x")
                }
            })
            .collect();
        assert_eq!(expanded_window_start(&late_user, 100, 60), 0);
    }

    #[test]
    fn snapshot_fold_sets_the_transcript_window() {
        use serde_json::json;
        let mut s = demo_state();
        let messages: Vec<serde_json::Value> = (0..250)
            .flat_map(|i| {
                [
                    json!({"turn": format!("t{i}"), "role": "user", "text": "q"}),
                    json!({"turn": format!("t{i}"), "role": "assistant", "text": "a"}),
                ]
            })
            .collect();
        apply_snapshot(
            &mut s,
            &json!({ "id": "demo-launch", "bot": "launch-bot", "status": "idle",
                "messages": messages, "pending_approvals": [], "notices": [],
                "pending_secrets": [], "queue": [] }),
        );
        let ses = s.session("demo-launch").expect("session");
        assert_eq!(ses.items.len(), 500);
        assert_eq!(
            ses.visible_from, 440,
            "snapshot snaps to the last user boundary at/before len-60"
        );
        assert!(
            matches!(ses.items[ses.visible_from], Item::User { .. }),
            "window starts on a user row"
        );
        // A short re-snapshot resets to the full transcript.
        apply_snapshot(
            &mut s,
            &json!({ "id": "demo-launch", "bot": "launch-bot", "status": "idle",
                "messages": [
                    { "turn": "t1", "role": "user", "text": "hi" },
                    { "turn": "t1", "role": "assistant", "text": "hello" }
                ],
                "pending_approvals": [], "notices": [], "pending_secrets": [], "queue": [] }),
        );
        assert_eq!(s.session("demo-launch").expect("session").visible_from, 0);
    }

    #[test]
    fn bottom_spacer_height_tiers() {
        // Measured viewport: spacer is viewport − the 56 px anchor gap.
        assert_eq!(bottom_spacer_height(Some(800.0)), 744.0);
        assert_eq!(bottom_spacer_height(Some(57.0)), 1.0);
        // Fallback tiers: unmeasured or implausible measures use 720.
        assert_eq!(bottom_spacer_height(None), 664.0);
        assert_eq!(bottom_spacer_height(Some(56.0)), 664.0);
        assert_eq!(bottom_spacer_height(Some(0.0)), 664.0);
        assert_eq!(bottom_spacer_height(Some(-10.0)), 664.0);
        assert_eq!(bottom_spacer_height(Some(f32::NAN)), 664.0);
        assert_eq!(bottom_spacer_height(Some(f32::INFINITY)), 664.0);
    }

    #[test]
    fn messages_viewport_layout_keeps_first_measure_and_updates_on_change() {
        let mut s = demo_state();
        let mut tx = Tx::default();
        messages_viewport_layout(&mut s, [0.0, 0.0, 800.0, 900.0], &mut tx);
        assert_eq!(s.messages_viewport_h, Some(900.0));
        messages_viewport_layout(&mut s, [0.0, 0.0, 800.0, 900.4], &mut tx);
        assert_eq!(
            s.messages_viewport_h,
            Some(900.0),
            "within 0.5 pt is unchanged"
        );
        messages_viewport_layout(&mut s, [0.0, 0.0, 800.0, 700.0], &mut tx);
        assert_eq!(s.messages_viewport_h, Some(700.0));
    }

    /// Long transcript (well taller than the pane) for scroller tests.
    fn long_transcript(prefix: &str, pairs: usize) -> Vec<Item> {
        let mut items = Vec::new();
        for i in 0..pairs {
            items.push(Item::User {
                key: format!("msg/{prefix}-u{i}"),
                turn: format!("{prefix}-u{i}"),
                text: format!("question {i} from {prefix}"),
                reactions: Vec::new(),
            });
            items.push(Item::Assistant {
                scan: AssistantScan::default(),
                key: format!("msg/{prefix}-a{i}"),
                turn: format!("{prefix}-a{i}"),
                text: format!(
                    "answer {i} from {prefix}: a reasonably long reply that wraps \
                     over a couple of lines so the transcript stands well taller \
                     than the viewport pane"
                ),
                worked_s: Some(3),
            });
        }
        items
    }

    fn scroll_frames(r: &mut Runtime<State>) {
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
    }

    fn scroll_y(r: &Runtime<State>, key: &str) -> (f64, f64) {
        let off = r.scroll_offset_f64(key).expect("scroller offset").1;
        let max = r.scroll_max_f64(key).expect("scroller max").1;
        (off, max)
    }

    /// Where the M-E1 stop guard lands a pinned load: the spacer's top
    /// (the real content's bottom) at the viewport's bottom edge, i.e.
    /// `max − spacer height − 16 pt` (the stream column's bottom padding
    /// sits below the spacer inside the scroll content).
    fn guard_landing(r: &Runtime<State>, key: &str) -> f64 {
        let (_, max) = scroll_y(r, key);
        max - f64::from(bottom_spacer_height(r.state.messages_viewport_h)) - 16.0
    }

    fn keyed_rect(r: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.rect)
    }

    fn has_key(r: &Runtime<State>, key: &str) -> bool {
        // `elements()` still lists a leaving element while it exits;
        // treat those as gone, matching `find` semantics.
        r.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some(key) && !e.exiting)
    }

    /// Wheel `dy` at the scroller centre `notches` times, settling frames
    /// after each (positive dy scrolls up, per the scroll-restore tests).
    fn wheel_settled(r: &mut Runtime<State>, key: &str, dy: f32, notches: usize) {
        for _ in 0..notches {
            let (cx, cy) = r.find(key).expect("scroller centre");
            r.wheel(cx, cy, dy);
            scroll_frames(r);
        }
    }

    /// Wheel down until the bottom spacer deflates (bounded), so tests
    /// never depend on one notch's glide distance.
    fn wheel_down_until_deflated(r: &mut Runtime<State>, key: &str) {
        for _ in 0..20 {
            if r.state.spacer_deflated {
                return;
            }
            wheel_settled(r, key, -800.0, 1);
        }
    }

    /// Long settle so the reflow spring on the spacer height lands.
    fn settle_frames(r: &mut Runtime<State>, n: usize) {
        for _ in 0..n {
            r.frame(1.0 / 60.0);
        }
    }

    fn spacer_h(r: &Runtime<State>) -> f32 {
        keyed_rect(r, BOTTOM_SPACER_KEY).expect("bottom spacer stays mounted")[3]
    }

    /// Load a transcript of `pairs` exchanges into demo-launch behind the
    /// client window (as `apply_snapshot` would leave it) and settle pinned.
    fn load_windowed_a(r: &mut Runtime<State>, pairs: usize) {
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.items = long_transcript("a", pairs);
                ses.visible_from = transcript_window_start(&ses.items, TRANSCRIPT_WINDOW_ITEMS);
                ses.approvals.clear();
                ses.secrets.clear();
                ses.status = "idle".into();
                ses.streaming_turn = None;
            }
            s.sel = Sel::Session("demo-launch".into());
        });
        scroll_frames(r);
    }

    fn push_live_delta(r: &Runtime<State>, seq: u64, event: serde_json::Value) {
        let inbox = r.state.inbox.clone();
        inbox.lock().unwrap().push_back(serde_json::json!({
            "type": "delta", "seq": seq, "session": "demo-launch", "event": event
        }));
    }

    /// Bug (A) reproduction/fix: a reader pinned at the guard landing
    /// is frozen there while streamed growth moves the real bottom
    /// away (the one-shot stop guard released stick-bottom). Before
    /// the fix the spacer stayed inflated after `assistant_message_done`
    /// and the reader's next wheel crossing deflated it and clamped
    /// them to the bottom then. Now the turn end itself lands them:
    /// spacer deflated, offset at the true (deflated) max, stick
    /// re-engaged — and a manual scroll up afterwards simply stays put.
    #[test]
    fn pinned_follower_locks_to_true_bottom_at_turn_end() {
        use serde_json::json;
        let mut r = rt();
        load_long_a(&mut r);
        let key = "messages/demo-launch";
        settle_frames(&mut r, 30);
        let (off0, _) = scroll_y(&r, key);
        let guard0 = guard_landing(&r, key);
        assert!(
            (off0 - guard0).abs() < 4.0,
            "pinned load at guard landing: off {off0}, guard {guard0}"
        );
        assert!(r.state.follow_tail, "pinned load follows the tail");
        assert!(!r.state.spacer_deflated, "spacer inflated on load");

        let big = "streamed reply text that keeps arriving token after token so the transcript \
             grows by a visible amount at the tail while the reader believes they are \
             pinned at the bottom following the tail"
            .repeat(4);
        push_live_delta(
            &r,
            5001,
            json!({"type": "assistant_text_delta", "turn": "live1", "text": big}),
        );
        scroll_frames(&mut r);
        let (off1, _) = scroll_y(&r, key);
        assert!(
            (off1 - off0).abs() < 2.0,
            "streaming froze the follower at the old guard landing: {off0} -> {off1}"
        );
        assert!(
            guard_landing(&r, key) > off1 + 20.0,
            "the real bottom moved away during streaming: off {off1}, guard {}",
            guard_landing(&r, key)
        );

        push_live_delta(
            &r,
            5002,
            json!({"type": "assistant_message_done", "turn": "live1"}),
        );
        // Bounded settle for the turn-end glide to the deflated bottom.
        let mut landed = false;
        for _ in 0..600 {
            r.frame(1.0 / 60.0);
            let (off, max) = scroll_y(&r, key);
            if (max - off).abs() < 4.0 && r.state.spacer_deflated {
                landed = true;
                break;
            }
        }
        assert!(landed, "turn end landed the follower at the true bottom");
        settle_frames(&mut r, 120);
        assert!(r.state.spacer_deflated, "spacer deflated at turn end");
        assert!(
            spacer_h(&r) < 1.0,
            "deflated spacer height 0: h {}",
            spacer_h(&r)
        );
        let (off2, max2) = scroll_y(&r, key);
        assert!(
            (max2 - off2).abs() < 4.0,
            "locked at the deflated max: off {off2}, max {max2}"
        );
        assert_eq!(
            r.scroll_pinned(key),
            Some(true),
            "stick-bottom re-engaged at the deflated max"
        );
        assert_eq!(r.state.tail_far_prev, Some(false));

        // A manual scroll up stays exactly where the reader puts it:
        // no inflated-spacer crossing remains to snap them back.
        wheel_settled(&mut r, key, 120.0, 1);
        settle_frames(&mut r, 30);
        let (off3, max3) = scroll_y(&r, key);
        assert!(
            max3 - off3 > 60.0 && (off3 - (max3 - 120.0)).abs() < 30.0,
            "wheel up stayed put: off {off3}, max {max3}"
        );
        // And wheeling back down returns to the same max, nothing jumps.
        wheel_settled(&mut r, key, -120.0, 1);
        settle_frames(&mut r, 30);
        let (off4, max4) = scroll_y(&r, key);
        assert!(
            (max4 - off4).abs() < 4.0,
            "wheel back down lands at the same max: off {off4}, max {max4}"
        );
    }

    /// Bug (A), reader side: a scrolled-up reader's offset is preserved
    /// across a turn completing and across further streaming appends —
    /// the turn-end landing must never yank them to the bottom.
    #[test]
    fn scrolled_up_reader_keeps_offset_across_turn_end_and_growth() {
        use serde_json::json;
        let mut r = rt();
        load_long_a(&mut r);
        let key = "messages/demo-launch";
        settle_frames(&mut r, 30);
        wheel_settled(&mut r, key, 400.0, 2);
        let (mid, _) = scroll_y(&r, key);
        let guard = guard_landing(&r, key);
        assert!(mid < guard - 100.0, "scrolled up: mid {mid}, guard {guard}");
        assert!(!r.state.follow_tail, "manual scroll up cleared tail-follow");

        let big = "a further streamed reply growing below the reader who scrolled up \
             to re-read earlier messages and must not be moved by it"
            .repeat(3);
        push_live_delta(
            &r,
            6001,
            json!({"type": "assistant_text_delta", "turn": "live2", "text": big}),
        );
        scroll_frames(&mut r);
        settle_frames(&mut r, 10);
        let (off1, _) = scroll_y(&r, key);
        assert!(
            (off1 - mid).abs() < 2.0,
            "streaming append preserved the reader offset: {mid} -> {off1}"
        );

        push_live_delta(
            &r,
            6002,
            json!({"type": "assistant_message_done", "turn": "live2"}),
        );
        scroll_frames(&mut r);
        settle_frames(&mut r, 30);
        let (off2, _) = scroll_y(&r, key);
        assert!(
            (off2 - mid).abs() < 2.0,
            "turn end preserved the reader offset: {mid} -> {off2}"
        );
        assert!(
            !r.state.spacer_deflated,
            "no landing for a scrolled-up reader"
        );
        assert!(!r.state.follow_tail);

        push_live_delta(
            &r,
            6003,
            json!({"type": "assistant_text_delta", "turn": "live3", "text": big}),
        );
        scroll_frames(&mut r);
        settle_frames(&mut r, 10);
        let (off3, _) = scroll_y(&r, key);
        assert!(
            (off3 - mid).abs() < 2.0,
            "further growth preserved the reader offset: {mid} -> {off3}"
        );
    }

    /// Bug (B): sending from a scrolled-up position never arms the
    /// anchor — no jump to the new user row, no spacer re-inflation,
    /// the reader offset is untouched. (The pinned+overflow case that
    /// does arm is covered by
    /// `send_anchor_releases_the_per_session_scroller_stick`.)
    #[test]
    fn send_from_scrolled_up_position_does_not_arm_anchor() {
        let mut r = rt();
        load_long_a(&mut r);
        let key = "messages/demo-launch";
        settle_frames(&mut r, 30);
        wheel_settled(&mut r, key, 400.0, 2);
        let (mid, _) = scroll_y(&r, key);
        let guard = guard_landing(&r, key);
        assert!(
            mid < guard - 100.0,
            "scrolled up before send: mid {mid}, guard {guard}"
        );

        r.update(|s, tx| {
            s.draft = TextEdit::new("brand new question");
            send_current(s, tx);
        });
        scroll_frames(&mut r);
        settle_frames(&mut r, 10);
        assert!(
            r.state.send_anchor.is_none(),
            "scrolled-up send did not arm the anchor"
        );
        assert!(
            !r.state.spacer_deflated,
            "spacer not re-inflated by an unarmed send (was inflated, stays inflated)"
        );
        let (off, _) = scroll_y(&r, key);
        assert!(
            (off - mid).abs() < 2.0,
            "send left the reader offset untouched: {mid} -> {off}"
        );
        assert_eq!(r.scroll_pinned(key), Some(false), "still detached, reading");
    }

    /// Bug (B): sending while pinned but the whole transcript fits the
    /// viewport (deflated `max` 0) never arms the anchor — the spacer
    /// is not re-inflated and the view stays at offset 0. (Arming here
    /// would re-inflate the spacer and jump the new row to the top of
    /// an otherwise still, fitting transcript.)
    #[test]
    fn send_when_content_fits_viewport_does_not_arm_anchor() {
        let mut r = rt();
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.items = vec![t_user("msg/only"), t_asst("msg/reply", "short answer")];
                ses.approvals.clear();
                ses.secrets.clear();
                ses.status = "idle".into();
                ses.streaming_turn = None;
            }
            s.sel = Sel::Session("demo-launch".into());
        });
        scroll_frames(&mut r);
        settle_frames(&mut r, 30);
        let key = "messages/demo-launch";
        wheel_down_until_deflated(&mut r, key);
        settle_frames(&mut r, 60);
        assert!(r.state.spacer_deflated, "deflated before send");
        assert!(
            spacer_h(&r) < 1.0,
            "deflated spacer height 0: h {}",
            spacer_h(&r)
        );
        let (off0, max0) = scroll_y(&r, key);
        assert!(
            off0 < 4.0 && max0 < 4.0,
            "fitting transcript at rest: off {off0}, max {max0}"
        );

        r.update(|s, tx| {
            s.draft = TextEdit::new("hello there");
            send_current(s, tx);
        });
        scroll_frames(&mut r);
        assert!(
            r.state.send_anchor.is_none(),
            "send on a fitting transcript did not arm the anchor"
        );
        assert!(
            r.state.spacer_deflated,
            "spacer not re-inflated by an unarmed send"
        );
        let (off1, _) = scroll_y(&r, key);
        assert!(
            (off1 - off0).abs() < 2.0,
            "send left the offset untouched: {off0} -> {off1}"
        );
    }

    /// Load the long transcript into demo-launch and settle pinned.
    fn load_long_a(r: &mut Runtime<State>) {
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.items = long_transcript("a", 24);
                ses.approvals.clear();
                ses.secrets.clear();
                ses.status = "idle".into();
                ses.streaming_turn = None;
            }
            s.sel = Sel::Session("demo-launch".into());
        });
        scroll_frames(r);
    }

    #[test]
    fn windowed_transcript_renders_sentinel_and_only_window_rows() {
        let mut r = rt();
        load_windowed_a(&mut r, 250); // 500 items; window starts at user u220
        assert_eq!(
            r.state
                .session("demo-launch")
                .expect("session")
                .visible_from,
            440
        );
        assert!(
            has_key(&r, "load-earlier/demo-launch"),
            "sentinel pill mounted above the window"
        );
        assert!(has_key(&r, "urow/msg/a-u220"), "first window row mounted");
        assert!(
            !has_key(&r, "urow/msg/a-u219"),
            "row just above the window is not built"
        );
        assert!(
            !has_key(&r, "urow/msg/a-u0"),
            "old rows are not built in the windowed view"
        );
        assert!(has_key(&r, "msg/a-a249"), "latest reply still mounted");

        // One expand step (the sentinel pill's `on_press` calls this same
        // `expand_earlier` with its Tx): the window walks back 60 items.
        r.update(expand_earlier);
        scroll_frames(&mut r);
        assert_eq!(
            r.state
                .session("demo-launch")
                .expect("session")
                .visible_from,
            380
        );
        assert!(has_key(&r, "urow/msg/a-u219"), "earlier row now built");
        assert!(has_key(&r, "urow/msg/a-u190"), "new first row built");
        assert!(!has_key(&r, "urow/msg/a-u189"), "still above the window");
        assert!(
            has_key(&r, "load-earlier/demo-launch"),
            "sentinel remains while earlier rows remain"
        );

        // Expanding to the top removes the sentinel and builds row zero.
        for _ in 0..12 {
            if r.state
                .session("demo-launch")
                .expect("session")
                .visible_from
                == 0
            {
                break;
            }
            r.update(expand_earlier);
            scroll_frames(&mut r);
        }
        assert_eq!(
            r.state
                .session("demo-launch")
                .expect("session")
                .visible_from,
            0
        );
        assert!(
            !has_key(&r, "load-earlier/demo-launch"),
            "sentinel absent at full transcript"
        );
        assert!(has_key(&r, "urow/msg/a-u0"), "first row built at full");
    }

    #[test]
    fn expand_earlier_anchors_first_old_row_when_scrolled_up() {
        let mut r = rt();
        load_windowed_a(&mut r, 60); // 120 items; window starts at user u30
        let key = "messages/demo-launch";
        settle_frames(&mut r, 30);
        assert_eq!(
            r.state
                .session("demo-launch")
                .expect("session")
                .visible_from,
            60
        );
        // Scroll up mid-transcript: stick detached, not at the bottom.
        wheel_settled(&mut r, key, 400.0, 2);
        let (mid, _) = scroll_y(&r, key);
        let guard = guard_landing(&r, key);
        assert!(
            mid < guard - 100.0,
            "scrolled up before expand: mid {mid}, guard {guard}"
        );
        let first_old = "urow/msg/a-u30";
        assert!(has_key(&r, first_old), "first window row mounted");

        r.update(expand_earlier);
        // Bounded settle for the anchor glide: the previously-first row
        // lands exactly the sentinel gap below the viewport top.
        let mut landed = false;
        for _ in 0..600 {
            r.frame(1.0 / 60.0);
            if let (Some(vp), Some(row)) = (keyed_rect(&r, key), keyed_rect(&r, first_old)) {
                if (row[1] - (vp[1] + LOAD_EARLIER_ANCHOR_GAP)).abs() < 1.5 {
                    landed = true;
                    break;
                }
            }
        }
        assert!(landed, "anchor glide landed the first-old row");
        let vp = keyed_rect(&r, key).expect("viewport");
        let row = keyed_rect(&r, first_old).expect("first-old row");
        assert!(
            (row[1] - (vp[1] + LOAD_EARLIER_ANCHOR_GAP)).abs() < 1.5,
            "first-old row preserved at viewport top + gap: row {row:?}, viewport {vp:?}"
        );
        assert_eq!(
            r.state
                .session("demo-launch")
                .expect("session")
                .visible_from,
            0,
            "one 60-step from 60 reaches the top"
        );
    }

    #[test]
    fn expand_earlier_at_pinned_bottom_does_not_yank_viewport() {
        let mut r = rt();
        load_windowed_a(&mut r, 60);
        let key = "messages/demo-launch";
        settle_frames(&mut r, 30);
        let (off0, _) = scroll_y(&r, key);
        let guard0 = guard_landing(&r, key);
        assert!(
            (off0 - guard0).abs() < 4.0,
            "pinned at the guard landing before expand: off {off0}, guard {guard0}"
        );

        r.update(expand_earlier);
        scroll_frames(&mut r);
        settle_frames(&mut r, 60);
        assert_eq!(
            r.state
                .session("demo-launch")
                .expect("session")
                .visible_from,
            0
        );
        let (off1, _) = scroll_y(&r, key);
        let guard1 = guard_landing(&r, key);
        assert!(
            (off1 - guard1).abs() < 4.0,
            "expansion at the bottom followed stick-bottom, no anchor yank: off {off1}, guard {guard1}"
        );
        let vp = keyed_rect(&r, key).expect("viewport");
        let last = keyed_rect(&r, "msg/a-a59").expect("latest reply");
        assert!(
            last[1] >= vp[1] - 1.0 && last[1] + last[3] <= vp[1] + vp[3] + 1.0,
            "latest reply still in viewport after pinned expand: last {last:?}, viewport {vp:?}"
        );
        let first_old = keyed_rect(&r, "urow/msg/a-u30").expect("formerly-first row");
        assert!(
            first_old[1] + first_old[3] <= vp[1] + 1.0,
            "formerly-first row stayed above the viewport (not anchored to top): row {first_old:?}, viewport {vp:?}"
        );
    }

    #[test]
    fn manual_scroll_to_top_auto_expands_window() {
        let mut r = rt();
        load_windowed_a(&mut r, 120); // 240 items; window starts at user u90
        let key = "messages/demo-launch";
        settle_frames(&mut r, 30);
        let initial = r
            .state
            .session("demo-launch")
            .expect("session")
            .visible_from;
        assert_eq!(initial, 180);
        // Wheel up toward the top (bounded): the manual near-top trigger
        // must expand at least one step without any pill press.
        let mut expanded = false;
        for _ in 0..60 {
            wheel_settled(&mut r, key, 400.0, 1);
            let now = r
                .state
                .session("demo-launch")
                .expect("session")
                .visible_from;
            if now < initial {
                expanded = true;
                break;
            }
        }
        assert!(expanded, "scrolling to the top auto-expanded the window");
        let now = r
            .state
            .session("demo-launch")
            .expect("session")
            .visible_from;
        assert_eq!(now, 120, "exactly one latched step per arrival at top");
    }

    #[test]
    fn windowed_element_count_stays_flat_as_transcript_grows() {
        fn counts(pairs: usize) -> (usize, usize) {
            let mut r = rt();
            load_windowed_a(&mut r, pairs);
            let elements = r.elements();
            let urows = elements
                .iter()
                .filter(|e| {
                    !e.exiting
                        && e.key
                            .as_deref()
                            .is_some_and(|k| k.starts_with("urow/msg/a-u"))
                })
                .count();
            (elements.len(), urows)
        }
        let (small_total, small_urows) = counts(250); // 500 items
        let (big_total, big_urows) = counts(1000); // 2000 items
        assert_eq!(small_urows, 30, "500-item session builds one window");
        assert_eq!(big_urows, 30, "2000-item session builds the same window");
        assert!(
            (big_total as i64 - small_total as i64).abs() < 300,
            "built element count stays ~constant as the transcript grows: \
             500 items -> {small_total} elements, 2000 items -> {big_total}"
        );
        assert!(
            big_total < 4_000,
            "2000-item session builds a window, not the transcript: {big_total} elements"
        );
    }

    #[test]
    fn switching_sessions_remounts_scroller_pinned_at_latest_message() {
        let mut r = rt();
        r.update(|s, _| {
            for (id, prefix) in [("demo-launch", "a"), ("demo-chat-1", "b")] {
                if let Some(ses) = s.session_mut(id) {
                    ses.items = long_transcript(prefix, 24);
                    ses.approvals.clear();
                    ses.secrets.clear();
                    ses.status = "idle".into();
                    ses.streaming_turn = None;
                }
            }
            s.sel = Sel::Session("demo-launch".into());
        });
        scroll_frames(&mut r);
        let key_a = "messages/demo-launch";
        let key_b = "messages/demo-chat-1";
        assert!(has_key(&r, key_a), "scroller keyed for demo-launch");
        assert!(!has_key(&r, "messages"), "no shared scroller key");
        let (off_a, _) = scroll_y(&r, key_a);
        let land_a = guard_landing(&r, key_a);
        assert!(
            (off_a - land_a).abs() < 4.0,
            "fresh load lands at the guard bottom: off {off_a}, landing {land_a}"
        );
        // Same session, more frames: key and offset are stable (no reset).
        scroll_frames(&mut r);
        assert!(has_key(&r, key_a));
        let (off_a2, _) = scroll_y(&r, key_a);
        assert!(
            (off_a2 - off_a).abs() < 1.0,
            "same-session rebuilds keep the offset: {off_a} -> {off_a2}"
        );

        // Scroll up to mid-transcript: stick detaches, offset drops well
        // below the guard landing.
        let (cx, cy) = r.find(key_a).expect("scroller centre");
        r.wheel(cx, cy, 400.0);
        scroll_frames(&mut r);
        let (mid_a, _) = scroll_y(&r, key_a);
        assert!(
            mid_a < land_a - 100.0,
            "wheel up detached mid-transcript: mid {mid_a}, landing {land_a}"
        );
        assert_eq!(r.scroll_pinned(key_a), Some(false));

        // Switch to B: its scroller is a fresh mount pinned at B's latest
        // message (guard landing), not A's mid offset.
        r.update(|s, _| open_session_by_id(s, "demo-chat-1"));
        scroll_frames(&mut r);
        assert!(has_key(&r, key_b), "scroller rekeyed for demo-chat-1");
        assert!(!has_key(&r, key_a));
        let (off_b, _) = scroll_y(&r, key_b);
        let land_b = guard_landing(&r, key_b);
        assert!(
            (off_b - land_b).abs() < 4.0,
            "B lands at its guard bottom: off {off_b}, landing {land_b}"
        );
        // B's last assistant row is visible inside B's viewport.
        let vp_b = keyed_rect(&r, key_b).expect("B viewport");
        let last_b = keyed_rect(&r, "msg/b-a23").expect("B last reply");
        assert!(
            last_b[1] >= vp_b[1] - 1.0 && last_b[1] + last_b[3] <= vp_b[1] + vp_b[3] + 1.0,
            "B last reply inside viewport: last {last_b:?}, viewport {vp_b:?}"
        );

        // Switch back to A: pinned at A's latest again, NOT the mid offset
        // the user scrolled to before leaving.
        r.update(|s, _| open_session_by_id(s, "demo-launch"));
        scroll_frames(&mut r);
        assert!(has_key(&r, key_a), "scroller rekeyed back for demo-launch");
        let (off_a3, _) = scroll_y(&r, key_a);
        let land_a3 = guard_landing(&r, key_a);
        assert!(
            (off_a3 - land_a3).abs() < 4.0,
            "returning to A repins at its guard bottom: off {off_a3}, landing {land_a3}"
        );
        assert!(
            (off_a3 - mid_a).abs() > 100.0,
            "A did not restore the mid offset {mid_a}: off {off_a3}"
        );
        let vp_a = keyed_rect(&r, key_a).expect("A viewport");
        let last_a = keyed_rect(&r, "msg/a-a23").expect("A last reply");
        assert!(
            last_a[1] >= vp_a[1] - 1.0 && last_a[1] + last_a[3] <= vp_a[1] + vp_a[3] + 1.0,
            "A last reply inside viewport: last {last_a:?}, viewport {vp_a:?}"
        );
    }

    #[test]
    fn draft_first_send_mounts_session_scroller_and_anchors_new_row() {
        let mut r = rt();
        r.update(|s, _| new_chat(s));
        scroll_frames(&mut r);
        assert!(has_key(&r, "messages"), "empty draft keeps the plain key");
        assert!(!has_key(&r, "messages/demo-chat-101"));

        r.update(|s, tx| {
            s.draft = TextEdit::new("first draft message");
            send_current(s, tx);
        });
        scroll_frames(&mut r);
        assert!(matches!(r.state.sel, Sel::Session(ref id) if id == "demo-chat-101"));
        assert!(
            r.state.send_anchor.is_none(),
            "anchor resolved on the new row"
        );
        assert!(
            has_key(&r, "messages/demo-chat-101"),
            "first send remounts as the new session's scroller"
        );
        assert!(
            !has_key(&r, "messages"),
            "draft column replaced by the scroller"
        );
        let vp = keyed_rect(&r, "messages/demo-chat-101").expect("viewport");
        let urow = keyed_rect(&r, "urow/msg/demo-101").expect("new user row");
        assert!(
            urow[1] >= vp[1] - 1.0 && urow[1] <= vp[1] + SEND_ANCHOR_GAP + 8.0,
            "new user row anchored at the transcript top: row {urow:?}, viewport {vp:?}"
        );
    }

    #[test]
    fn send_anchor_releases_the_per_session_scroller_stick() {
        let mut r = rt();
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.items = long_transcript("a", 24);
                ses.approvals.clear();
                ses.secrets.clear();
                ses.status = "idle".into();
                ses.streaming_turn = None;
            }
            s.sel = Sel::Session("demo-launch".into());
        });
        scroll_frames(&mut r);
        let key_a = "messages/demo-launch";
        assert!(has_key(&r, key_a));

        r.update(|s, tx| {
            s.draft = TextEdit::new("brand new question");
            send_current(s, tx);
        });
        scroll_frames(&mut r);
        assert!(r.state.send_anchor.is_none(), "demo anchor resolved");
        assert_eq!(
            r.scroll_pinned(key_a),
            Some(false),
            "anchor released this session's scroller stick"
        );
        let vp = keyed_rect(&r, key_a).expect("viewport");
        let urow = keyed_rect(&r, "urow/msg/demo-101").expect("new user row");
        assert!(
            (urow[1] - (vp[1] + SEND_ANCHOR_GAP)).abs() < 6.0,
            "new user row at viewport top + gap: row {urow:?}, viewport {vp:?}"
        );
        let (anchored, _) = scroll_y(&r, key_a);

        // Streaming growth below must not pull the anchored reader along:
        // the stick release targeted this session's scroller key.
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                for i in 0..6 {
                    ses.items.push(Item::Assistant {
                        scan: AssistantScan::default(),
                        key: format!("msg/g{i}"),
                        turn: format!("g{i}"),
                        text: "streaming reply growth that extends the transcript \
                               well past the anchored row so a following \
                               stick-bottom would visibly move the viewport"
                            .into(),
                        worked_s: None,
                    });
                }
            }
        });
        scroll_frames(&mut r);
        let (after, _) = scroll_y(&r, key_a);
        assert!(
            (after - anchored).abs() < 2.0,
            "growth did not drag the anchored viewport: {anchored} -> {after}"
        );
    }

    #[test]
    fn tail_gap_handler_deflates_only_on_downward_crossing_without_anchor() {
        let mut s = demo_state();
        // First report (far): records prev, deflates nothing, no rebuild.
        assert!(!on_messages_tail_gap(&mut s, true));
        assert_eq!(s.tail_far_prev, Some(true));
        assert!(!s.spacer_deflated);
        // Downward crossing true→false: deflates, reports the change.
        assert!(on_messages_tail_gap(&mut s, false));
        assert!(s.spacer_deflated);
        assert_eq!(s.tail_far_prev, Some(false));
        // Crossing again while already deflated: no view change reported.
        assert!(!on_messages_tail_gap(&mut s, true));
        assert!(!on_messages_tail_gap(&mut s, false));
        assert!(s.spacer_deflated);
        // Re-inflated (send arm) but anchor pending: crossing must not
        // deflate; prev still records so a later crossing can.
        s.spacer_deflated = false;
        s.send_anchor = Some((None, Some("demo-launch".to_string()), s.clock_t));
        assert!(!on_messages_tail_gap(&mut s, true));
        assert!(!on_messages_tail_gap(&mut s, false));
        assert!(!s.spacer_deflated, "anchor pending blocks deflation");
        s.send_anchor = None;
        assert!(!on_messages_tail_gap(&mut s, true));
        assert!(on_messages_tail_gap(&mut s, false));
        assert!(s.spacer_deflated, "crossing after anchor consumed deflates");
        // At-bottom backstop: no tail report yet (pinned-load transient)
        // must not deflate; a not-far tail report first, then reaching
        // the inflated max, deflates; a pending anchor blocks it.
        let mut s = demo_state();
        assert!(!on_messages_at_bottom(&mut s, true));
        assert!(!s.spacer_deflated, "load transient (prev None) ignored");
        assert!(!on_messages_tail_gap(&mut s, false));
        assert!(on_messages_at_bottom(&mut s, true));
        assert!(
            s.spacer_deflated,
            "at inflated max with not-far tail deflates"
        );
        let mut s = demo_state();
        s.send_anchor = Some((None, None, s.clock_t));
        assert!(!on_messages_tail_gap(&mut s, false));
        assert!(!on_messages_at_bottom(&mut s, true));
        assert!(!s.spacer_deflated, "anchor pending blocks the backstop too");
        assert!(!on_messages_at_bottom(&mut s, false));
        // Programmatic motion (anchor glide) suppresses both triggers;
        // manual motion records the crossing and deflates on the next.
        let mut s = demo_state();
        s.scroll_pos.lock().unwrap().source = rune::ScrollSource::Programmatic;
        assert!(!on_messages_tail_gap(&mut s, true));
        assert!(!on_messages_tail_gap(&mut s, false));
        assert!(!s.spacer_deflated, "glide crossing recorded, not deflated");
        assert!(!on_messages_at_bottom(&mut s, true));
        assert!(!s.spacer_deflated, "backstop also suppressed mid-glide");
        s.scroll_pos.lock().unwrap().source = rune::ScrollSource::Direct;
        assert!(!on_messages_tail_gap(&mut s, true));
        assert!(on_messages_tail_gap(&mut s, false));
        assert!(s.spacer_deflated, "manual crossing deflates");
    }

    #[test]
    fn wheel_down_past_last_message_deflates_spacer_and_caps_at_content_bottom() {
        let mut r = rt();
        load_long_a(&mut r);
        let key = "messages/demo-launch";
        let guard = guard_landing(&r, key);
        let (off0, max0) = scroll_y(&r, key);
        assert!(
            (off0 - guard).abs() < 4.0,
            "pinned load at guard landing: off {off0}, guard {guard}, max {max0}"
        );
        assert!(
            spacer_h(&r) > 100.0,
            "spacer inflated on load: h {}",
            spacer_h(&r)
        );
        assert_eq!(
            r.state.tail_far_prev,
            Some(true),
            "pinned inflated landing reports far (end−offset = spacer + 16 > margin)"
        );

        wheel_down_until_deflated(&mut r, key);
        assert!(
            r.state.spacer_deflated,
            "wheel down past the last message deflated the spacer"
        );
        settle_frames(&mut r, 120);
        assert!(
            has_key(&r, BOTTOM_SPACER_KEY),
            "spacer element stays mounted while deflated"
        );
        assert!(
            spacer_h(&r) < 1.0,
            "deflated spacer height 0: h {}",
            spacer_h(&r)
        );
        let (off1, max1) = scroll_y(&r, key);
        // Deflated max = inflated max − spacer height = guard + 16 pt
        // bottom padding, and the offset sits at that max: the content
        // bottom, never a blank viewport into the spacer.
        assert!(
            (max1 - off1).abs() < 4.0,
            "deflated offset at max: off {off1}, max {max1} (inflated max {max0})"
        );
        assert!(
            off1 >= guard - 4.0 && off1 <= guard + 24.0,
            "deflated stop at guard landing (+16 padding): off {off1}, guard {guard}"
        );

        // Further wheel-downs cannot move past the content bottom.
        wheel_settled(&mut r, key, -800.0, 6);
        let (off2, max2) = scroll_y(&r, key);
        assert!(
            (off2 - off1).abs() < 2.0 && (max2 - max1).abs() < 2.0,
            "extra wheel-downs stay capped: off {off1}->{off2}, max {max1}->{max2}"
        );
        // The latest message is still on screen (no blank viewport).
        let vp = keyed_rect(&r, key).expect("viewport");
        let last = keyed_rect(&r, "msg/a-a23").expect("last reply");
        assert!(
            last[1] >= vp[1] - 1.0 && last[1] + last[3] <= vp[1] + vp[3] + 1.0,
            "last reply inside viewport: last {last:?}, viewport {vp:?}"
        );
    }

    #[test]
    fn scroll_up_mid_then_wheel_down_stops_at_content_bottom_not_blank() {
        let mut r = rt();
        load_long_a(&mut r);
        let key = "messages/demo-launch";
        let guard = guard_landing(&r, key);

        wheel_settled(&mut r, key, 400.0, 2);
        let (mid, _) = scroll_y(&r, key);
        assert!(
            mid < guard - 100.0,
            "scrolled up mid-transcript: mid {mid}, guard {guard}"
        );
        assert!(!r.state.spacer_deflated, "still inflated mid-transcript");
        assert_eq!(r.state.tail_far_prev, Some(true));

        wheel_down_until_deflated(&mut r, key);
        wheel_settled(&mut r, key, -800.0, 4);
        settle_frames(&mut r, 120);
        let (off, max) = scroll_y(&r, key);
        assert!(r.state.spacer_deflated, "deflated after crossing down");
        assert!(
            spacer_h(&r) < 1.0,
            "spacer height 0 at bottom: h {}",
            spacer_h(&r)
        );
        assert!(
            (max - off).abs() < 4.0 && off >= guard - 4.0 && off <= guard + 24.0,
            "stopped at content bottom: off {off}, max {max}, guard {guard}"
        );
        let vp = keyed_rect(&r, key).expect("viewport");
        let last = keyed_rect(&r, "msg/a-a23").expect("last reply");
        assert!(
            last[1] >= vp[1] - 1.0 && last[1] + last[3] <= vp[1] + vp[3] + 1.0,
            "last reply inside viewport: last {last:?}, viewport {vp:?}"
        );
    }

    #[test]
    fn send_from_deflated_state_reinflates_anchors_and_deflates_again() {
        let mut r = rt();
        load_long_a(&mut r);
        let key = "messages/demo-launch";
        wheel_down_until_deflated(&mut r, key);
        assert!(r.state.spacer_deflated, "deflated before send");

        r.update(|s, tx| {
            s.draft = TextEdit::new("brand new question");
            send_current(s, tx);
        });
        scroll_frames(&mut r);
        assert!(r.state.send_anchor.is_none(), "demo anchor resolved");
        assert!(
            !r.state.spacer_deflated,
            "send arm re-inflated the spacer (consuming the anchor did not deflate)"
        );
        assert!(
            spacer_h(&r) > 100.0,
            "spacer inflated again after send: h {}",
            spacer_h(&r)
        );
        let vp = keyed_rect(&r, key).expect("viewport");
        let urow = keyed_rect(&r, "urow/msg/demo-101").expect("new user row");
        assert!(
            (urow[1] - (vp[1] + SEND_ANCHOR_GAP)).abs() < 6.0,
            "anchor landed new row at top + gap: row {urow:?}, viewport {vp:?}"
        );

        // Scrolling to the (new) bottom deflates again. Settle first so
        // the spacer's reinflation spring (and any reply growth) lands
        // before capturing the guard offset.
        settle_frames(&mut r, 120);
        let guard = guard_landing(&r, key);
        wheel_down_until_deflated(&mut r, key);
        wheel_settled(&mut r, key, -800.0, 4);
        settle_frames(&mut r, 120);
        let (off, max) = scroll_y(&r, key);
        assert!(r.state.spacer_deflated, "deflated again at the new bottom");
        assert!(
            (max - off).abs() < 4.0 && off >= guard - 4.0 && off <= guard + 24.0,
            "new bottom cap: off {off}, max {max}, guard {guard}"
        );
    }

    #[test]
    fn session_switch_from_deflated_state_lands_at_latest_message() {
        let mut r = rt();
        r.update(|s, _| {
            for (id, prefix) in [("demo-launch", "a"), ("demo-chat-1", "b")] {
                if let Some(ses) = s.session_mut(id) {
                    ses.items = long_transcript(prefix, 24);
                    ses.approvals.clear();
                    ses.secrets.clear();
                    ses.status = "idle".into();
                    ses.streaming_turn = None;
                }
            }
            s.sel = Sel::Session("demo-launch".into());
        });
        scroll_frames(&mut r);
        let key_a = "messages/demo-launch";
        let key_b = "messages/demo-chat-1";
        wheel_down_until_deflated(&mut r, key_a);
        assert!(r.state.spacer_deflated, "A deflated before switch");

        r.update(|s, _| open_session_by_id(s, "demo-chat-1"));
        scroll_frames(&mut r);
        let (off_b, _) = scroll_y(&r, key_b);
        let land_b = guard_landing(&r, key_b);
        assert!(
            !r.state.spacer_deflated,
            "session change re-inflated the spacer"
        );
        assert!(
            spacer_h(&r) > 100.0,
            "B spacer inflated: h {}",
            spacer_h(&r)
        );
        assert!(
            (off_b - land_b).abs() < 4.0,
            "B lands at its latest message: off {off_b}, landing {land_b}"
        );
        let vp_b = keyed_rect(&r, key_b).expect("B viewport");
        let last_b = keyed_rect(&r, "msg/b-a23").expect("B last reply");
        assert!(
            last_b[1] >= vp_b[1] - 1.0 && last_b[1] + last_b[3] <= vp_b[1] + vp_b[3] + 1.0,
            "B last reply inside viewport: last {last_b:?}, viewport {vp_b:?}"
        );
    }

    #[test]
    fn deflated_bottom_follows_streaming_growth() {
        let mut r = rt();
        load_long_a(&mut r);
        let key = "messages/demo-launch";
        wheel_down_until_deflated(&mut r, key);
        assert!(r.state.spacer_deflated, "deflated at bottom");
        let (off0, max0) = scroll_y(&r, key);

        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.status = "running".into();
                for i in 0..6 {
                    ses.items.push(Item::Assistant {
                        scan: AssistantScan::default(),
                        key: format!("msg/g{i}"),
                        turn: format!("g{i}"),
                        text: "streaming reply growth that extends the transcript \
                               well past the previous bottom so a following \
                               stick-bottom would visibly move the viewport"
                            .into(),
                        worked_s: None,
                    });
                }
            }
        });
        scroll_frames(&mut r);
        scroll_frames(&mut r);
        let (off1, max1) = scroll_y(&r, key);
        assert!(
            off1 > off0 + 50.0,
            "growth followed at deflated bottom: off {off0}->{off1}, max {max0}->{max1}"
        );
        assert!(
            (max1 - off1).abs() < 4.0,
            "still at the (new) bottom after growth: off {off1}, max {max1}"
        );
        let vp = keyed_rect(&r, key).expect("viewport");
        let last = keyed_rect(&r, "msg/g5").expect("latest growth row");
        assert!(
            last[1] >= vp[1] - 1.0 && last[1] + last[3] <= vp[1] + vp[3] + 1.0,
            "latest growth inside viewport: last {last:?}, viewport {vp:?}"
        );
    }

    #[test]
    fn short_transcript_wheel_down_stays_bounded_with_content_visible() {
        let mut r = rt();
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.items = vec![t_user("msg/only")];
                ses.approvals.clear();
                ses.secrets.clear();
                ses.status = "idle".into();
                ses.streaming_turn = None;
            }
            s.sel = Sel::Session("demo-launch".into());
        });
        scroll_frames(&mut r);
        let key = "messages/demo-launch";
        let (off0, max0) = scroll_y(&r, key);
        wheel_settled(&mut r, key, -800.0, 6);
        let (off1, max1) = scroll_y(&r, key);
        assert!(
            off1 <= max0 + 1.0 && max1 <= max0 + 1.0,
            "wheel down never exceeds the short transcript's range: \
             off {off0}->{off1}, max {max0}->{max1}, deflated {}",
            r.state.spacer_deflated
        );
        let vp = keyed_rect(&r, key).expect("viewport");
        let only = keyed_rect(&r, "urow/msg/only").expect("only row");
        assert!(
            only[1] + only[3] > vp[1] && only[1] < vp[1] + vp[3],
            "only row intersects viewport (not scrolled away into blank): \
             row {only:?}, viewport {vp:?}"
        );
    }

    /// Jump-to-latest button paint state (opacity, scale) from the
    /// laid-out element list; the button stays mounted always and
    /// fades/scales instead (hidden = inert, see the overlay assembly).
    fn jump_btn_paint(r: &Runtime<State>) -> (f32, f32) {
        let e = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("jump-latest-btn") && !e.exiting)
            .expect("jump-to-latest button mounted");
        (e.opacity, e.scale)
    }

    fn jump_btn_centre(r: &Runtime<State>) -> (f32, f32) {
        let rect = keyed_rect(r, "jump-latest-btn").expect("jump button rect");
        (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0)
    }

    #[test]
    fn jump_latest_button_shows_on_scroll_up_jumps_and_reattaches_stick() {
        let mut r = rt();
        load_long_a(&mut r);
        let key = "messages/demo-launch";
        settle_frames(&mut r, 30);
        // Pinned at the guard landing: hidden, even though the
        // tail-gap report there is `far` (spacer + 16 > margin).
        assert_eq!(
            r.state.tail_far_prev,
            Some(true),
            "pinned landing reports far (the guard-landing offset term hides the button)"
        );
        let (opacity, scale) = jump_btn_paint(&r);
        assert!(
            opacity.abs() < 0.005 && (scale - 0.8).abs() < 0.005,
            "button hidden at pinned bottom: opacity {opacity}, scale {scale}"
        );
        // A press at the hidden button's centre passes through to the
        // transcript: the pending jump must not fire.
        let (x, y) = jump_btn_centre(&r);
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            !r.state.jump_latest_pending,
            "hidden (inert) button does not intercept the press"
        );

        // Scroll up: the button fades/scales in on SNAP.
        wheel_settled(&mut r, key, 400.0, 2);
        let (mid, _) = scroll_y(&r, key);
        let guard = guard_landing(&r, key);
        assert!(mid < guard - 100.0, "scrolled up: mid {mid}, guard {guard}");
        settle_frames(&mut r, 90);
        let (opacity, scale) = jump_btn_paint(&r);
        assert!(
            (opacity - 1.0).abs() < 0.005 && (scale - 1.0).abs() < 0.005,
            "button visible after wheel up: opacity {opacity}, scale {scale}"
        );

        // Press it: poll consumes the pending flag, deflates first,
        // then glides to the (deflated) bottom.
        let (x, y) = jump_btn_centre(&r);
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            !r.state.jump_latest_pending,
            "poll consumed the jump press on the next frame"
        );
        assert!(
            r.state.spacer_deflated,
            "jump deflated the spacer before the glide"
        );
        // Bounded settle for the glide spring.
        let mut settled = false;
        for _ in 0..600 {
            r.frame(1.0 / 60.0);
            let (off, max) = scroll_y(&r, key);
            if (max - off).abs() < 4.0 {
                settled = true;
                break;
            }
        }
        assert!(settled, "glide landed at the deflated max");
        let (off, max) = scroll_y(&r, key);
        assert!(
            (max - off).abs() < 4.0,
            "jump landed at scroll max (deflated guard): off {off}, max {max}"
        );
        assert!(spacer_h(&r) < 1.0, "spacer deflated after jump");
        // The pinned flag itself may flip a few frames after the
        // glide's last pixels land; the growth-follow assert below is
        // the functional proof either way.
        let mut pinned = false;
        for _ in 0..180 {
            r.frame(1.0 / 60.0);
            if r.scroll_pinned(key) == Some(true) {
                pinned = true;
                break;
            }
        }
        assert!(pinned, "landing at max re-attached stick-bottom");
        settle_frames(&mut r, 90);
        let (opacity, scale) = jump_btn_paint(&r);
        assert!(
            opacity.abs() < 0.005 && (scale - 0.8).abs() < 0.005,
            "button hidden again at the bottom: opacity {opacity}, scale {scale}"
        );

        // Stick re-attached: streaming growth is followed to the new
        // bottom without the button reappearing.
        let (off0, _) = scroll_y(&r, key);
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.status = "running".into();
                for i in 0..6 {
                    ses.items.push(Item::Assistant {
                        scan: AssistantScan::default(),
                        key: format!("msg/j{i}"),
                        turn: format!("j{i}"),
                        text: "reply growth after the jump that extends the \
                               transcript past the previous bottom so a \
                               following stick-bottom visibly moves"
                            .into(),
                        worked_s: None,
                    });
                }
            }
        });
        scroll_frames(&mut r);
        scroll_frames(&mut r);
        let (off1, max1) = scroll_y(&r, key);
        assert!(
            off1 > off0 + 50.0 && (max1 - off1).abs() < 4.0,
            "growth followed after jump: off {off0}->{off1}, max {max1}"
        );
        settle_frames(&mut r, 30);
        assert!(
            jump_btn_paint(&r).0.abs() < 0.005,
            "button stays hidden while following growth"
        );
    }

    #[test]
    fn jump_latest_button_never_shows_when_transcript_fits_viewport() {
        let mut r = rt();
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.items = vec![t_user("msg/only")];
                ses.approvals.clear();
                ses.secrets.clear();
                ses.status = "idle".into();
                ses.streaming_turn = None;
            }
            s.sel = Sel::Session("demo-launch".into());
        });
        scroll_frames(&mut r);
        let key = "messages/demo-launch";
        settle_frames(&mut r, 30);
        assert!(
            jump_btn_paint(&r).0.abs() < 0.005,
            "short transcript: button hidden on load"
        );
        wheel_settled(&mut r, key, 400.0, 3);
        wheel_settled(&mut r, key, -800.0, 3);
        settle_frames(&mut r, 90);
        let (opacity, scale) = jump_btn_paint(&r);
        assert!(
            opacity.abs() < 0.005 && (scale - 0.8).abs() < 0.005,
            "short transcript: button never visible: opacity {opacity}, scale {scale}"
        );
        assert!(!r.state.jump_latest_pending, "no jump ever armed");
    }

    #[test]
    fn latest_run_detection() {
        let items = vec![
            t_user("msg/u1"),
            t_asst("msg/a1", "old"),
            t_user("msg/u2"),
            t_tool("tool/1", "read {}", Some(true)),
            t_asst("msg/a2", "one"),
            t_asst("msg/a3", "two"),
        ];
        assert_eq!(latest_run_start(&items), Some(3));
        let texts = latest_run_texts(&items);
        assert_eq!(texts.len(), 2);
        assert_eq!(texts[1].0, "msg/a3");
        assert_eq!(latest_run_start(&items[..3]), None, "nothing answered yet");
        assert_eq!(latest_run_start(&[]), None);
    }

    #[test]
    fn relative_time_words() {
        let now = 10_000_000_000;
        assert_eq!(rel_time(0, now), None);
        assert_eq!(rel_time(now - 5_000, now).as_deref(), Some("Just now"));
        assert_eq!(rel_time(now + 5_000, now).as_deref(), Some("Just now"));
        assert_eq!(rel_time(now - 120_000, now).as_deref(), Some("2m ago"));
        assert_eq!(
            rel_time(now - 3 * 3_600_000, now).as_deref(),
            Some("3h ago")
        );
        assert_eq!(
            rel_time(now - 2 * 86_400_000, now).as_deref(),
            Some("2d ago")
        );
    }

    #[test]
    fn like_dislike_are_exclusive_toggles() {
        let mut set = HashSet::new();
        toggle_reaction(&mut set, "msg/a", true);
        assert!(set.contains("like/msg/a"));
        toggle_reaction(&mut set, "msg/a", false);
        assert!(set.contains("dislike/msg/a") && !set.contains("like/msg/a"));
        toggle_reaction(&mut set, "msg/a", false);
        assert!(set.is_empty());
    }

    #[test]
    fn chats_sort_most_recent_first_with_id_tiebreak() {
        fn chat(id: &str, updated_at_ms: i64) -> Session {
            let mut ses = Session::default();
            ses.id = id.into();
            ses.kind = Some("chat".into());
            ses.updated_at_ms = updated_at_ms;
            ses
        }
        let sessions = [
            chat("chat-old", 100),
            chat("chat-tie-a", 200),
            chat("chat-new", 300),
            chat("chat-tie-b", 200),
        ];
        let mut chats: Vec<&Session> = sessions.iter().collect();
        sort_chats_by_recency(&mut chats);
        let ids: Vec<&str> = chats.iter().map(|c| c.id.as_str()).collect();
        // Newest first; the 200 ms tie goes to the larger id first
        // (mirrors the daemon's `updated_ms DESC, id DESC` list order).
        assert_eq!(ids, ["chat-new", "chat-tie-b", "chat-tie-a", "chat-old"]);
    }

    #[test]
    fn sessions_fold_and_delta_bump_recency() {
        use serde_json::json;
        let mut s = demo_state();
        s.demo = false;
        let fold = |s: &mut State, v: serde_json::Value| {
            apply_sessions(s, v.as_array().expect("sessions array"));
        };
        fold(
            &mut s,
            json!([
                { "id": "chat-a", "bot": "launch-bot", "status": "idle", "kind": "chat", "title": "A", "updated_at_ms": 100 },
                { "id": "chat-b", "bot": "launch-bot", "status": "idle", "kind": "chat", "title": "B", "updated_at_ms": 200 },
            ]),
        );
        assert_eq!(s.session("chat-a").unwrap().updated_at_ms, 100);
        assert_eq!(s.session("chat-b").unwrap().updated_at_ms, 200);
        // A relist from an older daemon without the field (0) must not
        // wipe a known/local activity stamp.
        fold(
            &mut s,
            json!([
                { "id": "chat-a", "bot": "launch-bot", "status": "idle", "kind": "chat", "title": "A" },
                { "id": "chat-b", "bot": "launch-bot", "status": "idle", "kind": "chat", "title": "B" },
            ]),
        );
        assert_eq!(s.session("chat-b").unwrap().updated_at_ms, 200);
        // A live delta stamps its event ts; a deduped replay does not bump.
        apply_delta(
            &mut s,
            &json!({ "type": "delta", "seq": 1, "session": "chat-a",
                     "event": { "type": "user_message", "turn": "t1", "text": "hi", "ts_ms": 500 } }),
        );
        assert_eq!(s.session("chat-a").unwrap().updated_at_ms, 500);
        apply_delta(
            &mut s,
            &json!({ "type": "delta", "seq": 1, "session": "chat-a",
                     "event": { "type": "user_message", "turn": "t1", "text": "hi", "ts_ms": 900 } }),
        );
        assert_eq!(s.session("chat-a").unwrap().updated_at_ms, 500);
    }

    #[test]
    fn open_bot_prefers_awaiting_approval_then_newest_main() {
        use serde_json::json;
        let mut s = demo_state();
        s.demo = false;
        let v = json!([
            { "id": "main-old", "bot": "data-bot", "status": "idle", "updated_at_ms": 100 },
            { "id": "main-new", "bot": "data-bot", "status": "idle", "peer": null, "updated_at_ms": 300 },
            { "id": "peer-legacy", "bot": "data-bot", "status": "awaiting_approval", "peer": "launch-bot", "updated_at_ms": 200 },
            { "id": "chat-newest", "bot": "data-bot", "status": "idle", "kind": "chat", "updated_at_ms": 900 },
            { "id": "run-newest", "bot": "data-bot", "status": "awaiting_approval", "kind": "sub", "updated_at_ms": 1000 },
        ]);
        apply_sessions(&mut s, v.as_array().expect("sessions array"));
        // `peer` folds in from the summary; mains have none.
        assert_eq!(
            s.session("peer-legacy").unwrap().peer.as_deref(),
            Some("launch-bot")
        );
        assert_eq!(s.session("main-new").unwrap().peer, None);
        // Runs are not chats: the sub session was not folded in at all.
        assert!(s.session("run-newest").is_none());

        // Awaiting approval wins — even a legacy peer session, even over a
        // newer main and the newest chat.
        open_bot(&mut s, "data-bot");
        assert_eq!(s.sel, Sel::Session("peer-legacy".into()));

        // Paused-for-approval counts as awaiting too.
        {
            let ses = s.session_mut("peer-legacy").unwrap();
            ses.status = "paused".into();
            ses.paused_reason = Some("needs_approval".into());
        }
        open_bot(&mut s, "data-bot");
        assert_eq!(s.sel, Sel::Session("peer-legacy".into()));

        // Once answered, the newest non-peer main wins (not the peer, not
        // the newer chat).
        {
            let ses = s.session_mut("peer-legacy").unwrap();
            ses.status = "idle".into();
            ses.paused_reason = None;
        }
        open_bot(&mut s, "data-bot");
        assert_eq!(s.sel, Sel::Session("main-new".into()));
    }

    #[test]
    fn open_bot_without_main_marks_persistent_draft_and_created_session_sends_stash() {
        use serde_json::json;
        let mut s = demo_state();
        s.demo = false;
        // data-bot has no main session in the seed: clicking its row
        // lands in a persistent draft (first send creates the main),
        // while "+ New chat" is always a quick-chat draft.
        open_bot(&mut s, "data-bot");
        assert_eq!(s.sel, Sel::Draft);
        assert!(
            s.draft_persistent,
            "wot-row draft creates the persistent main on send"
        );
        new_chat(&mut s);
        assert_eq!(s.sel, Sel::Draft);
        assert!(!s.draft_persistent, "new-chat draft stays a quick chat");
        // launch-bot has demo-launch (kind-less): no draft, no flag.
        open_bot(&mut s, "launch-bot");
        assert_eq!(s.sel, Sel::Session("demo-launch".into()));
        assert!(!s.draft_persistent);

        // The create reply lands: a kind-less session shell is made,
        // selected, and the stashed first message is consumed for the
        // follow-up send.
        open_bot(&mut s, "data-bot");
        s.pending
            .insert("rx".into(), ("create_persistent".into(), "data-bot".into()));
        s.pending_persistent_send = Some(("hello main".into(), json!({})));
        apply_message(
            &mut s,
            &json!({ "type": "session_created", "req_id": "rx", "session": "main-1" }),
        );
        let ses = s.session("main-1").expect("persistent shell created");
        assert_eq!(ses.kind, None, "persistent main is kind-less, not a chat");
        assert_eq!(ses.bot, "data-bot");
        assert_eq!(s.sel, Sel::Session("main-1".into()));
        assert!(!s.draft_persistent);
        assert!(
            s.pending_persistent_send.is_none(),
            "stash consumed by the follow-up send"
        );
        // And now open_bot finds it: clicking away and back reopens
        // the same persistent chat instead of a fresh draft.
        new_chat(&mut s);
        open_bot(&mut s, "data-bot");
        assert_eq!(s.sel, Sel::Session("main-1".into()));
    }

    #[test]
    fn bot_row_selected_only_for_persistent_sessions_not_quick_chats() {
        let mut s = demo_state();
        // demo-launch is launch-bot's kind-less main, currently selected.
        assert!(bot_row_selected(&s, "launch-bot"));
        assert!(!bot_row_selected(&s, "data-bot"));
        // A quick chat of launch-bot selected from Chats: no wot-row
        // highlight (the chat row carries the selection).
        let mut chat = Session::default();
        chat.id = "quick-1".into();
        chat.bot = "launch-bot".into();
        chat.kind = Some("chat".into());
        s.sessions.push(chat);
        s.sel = Sel::Session("quick-1".into());
        assert!(
            !bot_row_selected(&s, "launch-bot"),
            "quick chat selection must not highlight the wot row"
        );
        // Draft (new chat composer) highlights neither.
        s.sel = Sel::Draft;
        s.draft_bot = "launch-bot".into();
        assert!(!bot_row_selected(&s, "launch-bot"));
    }

    #[test]
    fn error_note_banner_expires_and_clears_on_switch() {
        // Regression: the red chat error banner (e.g. the wipe's
        // "Everything deleted. Fresh start.") rendered forever until
        // some later error replaced it. It now retires after the TTL
        // and clears immediately on session switch.
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| set_error_note(s, "Everything deleted. Fresh start."));
        r.frame(1.0 / 60.0);
        assert!(r.find("error-note").is_some(), "banner shows once");
        for _ in 0..400 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.find("error-note").is_none(),
            "banner retired after the TTL"
        );
        assert!(r.state.error_note.is_empty());
        // A fresh note also clears at once on session switch.
        r.update(|s, _| set_error_note(s, "boom"));
        assert!(!r.state.error_note.is_empty());
        r.update(|s, _| open_bot(s, "data-bot"));
        assert!(r.state.error_note.is_empty(), "switch clears the banner");
    }

    #[test]
    fn secret_card_long_description_wraps_inside_the_card() {
        // Regression (screenshot): the description was a plain text()
        // with no wrap constraint, so one long line ran straight
        // across/over the card edge. It renders via wrap_text now.
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.secrets.push(SecretReq {
                    id: "sec1".into(),
                    name: "TEST_API_KEY".into(),
                    description: "A throwaway test key, to verify the vault works end to end. Type any dummy value — it is stored privately and I can use it but never read it back. Nothing will be shown here.".into(),
                    hosts: vec!["api.example.com".into()],
                });
            }
            s.secret_drafts
                .push(("sec1".into(), TextEdit::new("")));
        });
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert!(
            r.find("secret-desc/sec1").is_some(),
            "description renders through the wrapping path"
        );
        let els = r.elements();
        assert!(
            !els.iter().any(|e| e
                .text
                .as_deref()
                .is_some_and(|t| t.starts_with("A throwaway test key, to verify"))
                && e.text.as_deref().is_some_and(|t| t.chars().count() > 60)),
            "description is not one overflowing line"
        );
        let joined: String = els
            .iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text.as_deref())
            .collect::<Vec<_>>()
            .concat();
        assert!(
            joined.contains("Nothing will be shown here"),
            "full description still renders (wrapped)"
        );
    }

    #[test]
    fn secret_requested_delta_shows_card_same_frame() {
        // Regression (user report: the secret input took "way too much
        // time" to appear): the live `secret_requested` delta pushed the
        // SecretReq but never created its draft, and the view skips cards
        // without a draft — so the card stayed hidden until some later
        // snapshot fold. The draft must exist right after the fold, and
        // the input must render on the next frame.
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            apply_message(
                s,
                &serde_json::json!({
                    "type": "delta", "session": "demo-launch", "seq": 4242,
                    "event": { "type": "secret_requested", "request": {
                        "id": "sec-live", "name": "TEST_API_KEY",
                        "description": "need it", "hosts": ["api.example.com"]
                    } }
                }),
            );
        });
        assert!(
            r.state.secret_drafts.iter().any(|(k, _)| k == "sec-live"),
            "live delta fold creates the secret draft immediately"
        );
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert!(
            r.find("secret-input/sec-live").is_some(),
            "secret input renders in the frame after the live delta"
        );
    }

    #[test]
    fn pending_secret_without_draft_gets_one_at_poll() {
        // Belt: any pending secret that reaches state without a draft
        // (a missed fold path) gets one at poll time, before the view,
        // so no path can strand the card.
        let mut r = rt();
        r.frame(0.0);
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("demo-launch") {
                ses.secrets.push(SecretReq {
                    id: "sec-orphan".into(),
                    name: "TEST_API_KEY".into(),
                    description: "need it".into(),
                    hosts: vec!["api.example.com".into()],
                });
            }
        });
        assert!(
            !r.state.secret_drafts.iter().any(|(k, _)| k == "sec-orphan"),
            "setup: no draft exists yet"
        );
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert!(
            r.state.secret_drafts.iter().any(|(k, _)| k == "sec-orphan"),
            "poll backfills the missing draft"
        );
        assert!(
            r.find("secret-input/sec-orphan").is_some(),
            "secret input renders for the backfilled draft"
        );
    }

    #[test]
    fn sending_in_bottom_chat_bumps_it_to_top_of_chats() {
        fn row_y(r: &Runtime<State>, key: &str) -> f32 {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect[1])
                .unwrap_or_else(|| panic!("element {key} present"))
        }
        let mut r = rt();
        r.update(|s, _| {
            let mut newer = Session::default();
            newer.id = "demo-chat-newer".into();
            newer.bot = "launch-bot".into();
            newer.kind = Some("chat".into());
            newer.title = Some("Newer chat".into());
            newer.status = "idle".into();
            newer.updated_at_ms = 2_000;
            s.sessions.push(newer);
            if let Some(ses) = s.session_mut("demo-chat-1") {
                ses.updated_at_ms = 1_000;
            }
            s.sel = Sel::Session("demo-chat-1".into());
            s.draft = TextEdit::new("bump me");
        });
        r.frame(0.0);
        assert!(
            row_y(&r, "chat/demo-chat-newer") < row_y(&r, "chat/demo-chat-1"),
            "newer chat starts on top"
        );
        r.update(send_current);
        // Let the row's SNAP motion settle at its new layout position.
        for _ in 0..60 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.state.session("demo-chat-1").unwrap().updated_at_ms > 2_000,
            "send stamps the chat's activity"
        );
        let sent_y = row_y(&r, "chat/demo-chat-1");
        let newer_y = row_y(&r, "chat/demo-chat-newer");
        assert!(
            sent_y < newer_y,
            "sent chat bumps to the top of Chats: sent {sent_y}, newer {newer_y}"
        );
    }

    /// Seed `n` chats (`seed-chat-00000` newest … last oldest) plus the
    /// demo launch session, selected, so no chat starts selected (which
    /// would reveal-scroll the list on first mount).
    fn seed_chats(r: &mut Runtime<State>, n: usize) {
        r.update(|s, _| {
            s.sessions.retain(|x| x.id == "demo-launch");
            for i in 0..n {
                let mut ses = Session::default();
                ses.id = format!("seed-chat-{i:05}");
                ses.bot = "launch-bot".into();
                ses.kind = Some("chat".into());
                ses.title = Some(format!("Seed chat {i}"));
                ses.status = "idle".into();
                ses.updated_at_ms = 10_000_000 - (i as i64) * 1_000;
                s.sessions.push(ses);
            }
            s.sel = Sel::Session("demo-launch".into());
        });
    }

    fn mounted_chat_rows(r: &Runtime<State>) -> usize {
        r.elements()
            .iter()
            .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("chat/")))
            .count()
    }

    #[test]
    fn sidebar_chats_virtualize_to_the_viewport() {
        let mut counts = Vec::new();
        for n in [2_000usize, 5_000] {
            let mut r = rt();
            seed_chats(&mut r, n);
            settle_frames(&mut r, 120);
            let mounted = mounted_chat_rows(&r);
            assert!(
                mounted > 0 && mounted <= 150,
                "{n} chats mount {mounted} rows (viewport + overscan only)"
            );
            assert!(has_key(&r, "chat/seed-chat-00000"), "top row mounted");
            assert!(
                !has_key(&r, &format!("chat/seed-chat-{:05}", n / 2)),
                "mid-list row is not built"
            );
            counts.push(mounted);
        }
        assert!(
            (counts[0] as i64 - counts[1] as i64).abs() <= 8,
            "mounted rows are invariant in the seed size: {counts:?}"
        );
    }

    #[test]
    fn bumping_an_offscreen_chat_does_not_move_the_sidebar_anchor() {
        let mut r = rt();
        seed_chats(&mut r, 500);
        settle_frames(&mut r, 60);
        r.update(|_, tx| tx.scroll_to_instant("sidebar-scroll", 0.0, 6_000.0));
        settle_frames(&mut r, 60);
        let scroller = keyed_rect(&r, "sidebar-scroll").expect("sidebar scroller");
        let mut rows: Vec<(String, [f32; 4])> = r
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("chat/")))
            .map(|e| (e.key.expect("chat row key"), e.rect))
            .collect();
        rows.sort_by(|a, b| a.1[1].partial_cmp(&b.1[1]).expect("row y order"));
        let (anchor_key, anchor_rect) = rows
            .iter()
            .find(|(_, rect)| rect[1] >= scroller[1] && rect[1] < scroller[1] + scroller[3])
            .expect("a chat row fully in the viewport to anchor on")
            .clone();
        let anchor_y = anchor_rect[1];
        // Bump the bottom chat to the top: a prepend above the anchor.
        let bottom_id = r.state.chat_order.last().expect("chats seeded").clone();
        r.update(|s, _| {
            s.session_mut(&bottom_id)
                .expect("bottom chat")
                .updated_at_ms = 99_000_000;
        });
        settle_frames(&mut r, 90);
        assert_eq!(r.state.chat_order[0], bottom_id, "bump reached the top");
        let after_y = keyed_rect(&r, &anchor_key).expect("anchor row still mounted")[1];
        assert!(
            (after_y - anchor_y).abs() < 1.0,
            "anchor {anchor_key} held its y across the prepend: {anchor_y} -> {after_y}"
        );
        // A brand-new chat inserted at the top (count grows) must hold
        // the anchor too — neither mechanism may compensate twice.
        r.update(|s, _| {
            let mut ses = Session::default();
            ses.id = "seed-chat-new".into();
            ses.bot = "launch-bot".into();
            ses.kind = Some("chat".into());
            ses.title = Some("Brand new".into());
            ses.status = "idle".into();
            ses.updated_at_ms = 100_000_000;
            s.sessions.push(ses);
        });
        settle_frames(&mut r, 90);
        assert_eq!(r.state.chat_order[0], "seed-chat-new");
        let after_insert_y = keyed_rect(&r, &anchor_key).expect("anchor row still mounted")[1];
        assert!(
            (after_insert_y - anchor_y).abs() < 1.0,
            "anchor {anchor_key} held its y across the insert: {anchor_y} -> {after_insert_y}"
        );
    }

    #[test]
    fn selecting_a_deep_chat_reveals_its_sidebar_row() {
        let mut r = rt();
        seed_chats(&mut r, 2_000);
        settle_frames(&mut r, 60);
        assert!(
            !has_key(&r, "chat/seed-chat-01500"),
            "deep row starts unmounted"
        );
        r.update(|s, _| s.sel = Sel::Session("seed-chat-01500".into()));
        let mut shown = false;
        for _ in 0..300 {
            r.frame(1.0 / 60.0);
            if let (Some(rect), Some(sc)) = (
                keyed_rect(&r, "chat/seed-chat-01500"),
                keyed_rect(&r, "sidebar-scroll"),
            ) && rect[1] >= sc[1] - 0.5
                && rect[1] + rect[3] <= sc[1] + sc[3] + 0.5
            {
                shown = true;
                break;
            }
        }
        assert!(shown, "selected deep chat row revealed and mounted");
    }

    #[test]
    fn sidebar_search_narrows_the_virtual_chats() {
        let mut r = rt();
        seed_chats(&mut r, 300);
        settle_frames(&mut r, 30);
        r.update(|s, _| {
            if let Some(ses) = s.session_mut("seed-chat-00123") {
                ses.title = Some("needle in a haystack".into());
            }
            s.search_open = true;
            s.search = TextEdit::new("needle");
        });
        settle_frames(&mut r, 60);
        assert_eq!(
            r.state.chat_order,
            vec!["seed-chat-00123".to_string()],
            "search narrows the order poll feeds the virtual list"
        );
        assert_eq!(mounted_chat_rows(&r), 1, "only the match mounts");
        assert!(has_key(&r, "chat/seed-chat-00123"));
        let gen_before = r.state.chat_order_gen;
        r.update(|s, _| s.search = TextEdit::new(""));
        settle_frames(&mut r, 60);
        assert_eq!(r.state.chat_order.len(), 300, "clearing restores all chats");
        assert!(
            r.state.chat_order_gen > gen_before,
            "gen bumps again when the narrowed order reverts"
        );
    }

    #[test]
    fn clicking_a_reordered_chat_row_opens_that_chat() {
        let mut r = rt();
        seed_chats(&mut r, 12);
        settle_frames(&mut r, 30);
        let bottom_id = r.state.chat_order.last().expect("chats seeded").clone();
        r.update(|s, _| {
            s.session_mut(&bottom_id)
                .expect("bottom chat")
                .updated_at_ms = 99_000_000;
        });
        settle_frames(&mut r, 60);
        assert_eq!(r.state.chat_order[0], bottom_id, "bump reached the top");
        let (x, y) = r
            .find(&format!("chat/{bottom_id}"))
            .expect("bumped row mounted at the top");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert_eq!(
            r.state.sel,
            Sel::Session(bottom_id),
            "click opens the chat the row now shows, not its old index"
        );
    }

    #[test]
    fn pending_delete_mounts_the_undo_strip_in_the_virtual_list() {
        let mut r = rt();
        seed_chats(&mut r, 12);
        settle_frames(&mut r, 30);
        let target = r.state.chat_order[1].clone();
        r.update(|s, _| {
            s.pending_delete_chats.insert(target.clone(), 1.0e9);
        });
        settle_frames(&mut r, 30);
        let btn_key = format!("chat-undo-btn/{target}");
        let (x, y) = r
            .find(&btn_key)
            .unwrap_or_else(|| panic!("undo strip mounted for {target}"));
        assert!(
            !has_key(&r, &format!("chat-del/{target}")),
            "no delete button while pending"
        );
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        assert!(
            !r.state.pending_delete_chats.contains_key(&target),
            "undo press cancels the pending delete"
        );
        settle_frames(&mut r, 30);
        assert!(
            r.find(&btn_key).is_none(),
            "undo strip gone once the row is restored"
        );
    }

    #[test]
    fn sidebar_chats_empty_state_stays_outside_the_virtual_list() {
        let mut r = rt();
        r.update(|s, _| {
            s.sessions.retain(|x| x.kind.as_deref() != Some("chat"));
        });
        settle_frames(&mut r, 30);
        assert!(r.state.chat_order.is_empty());
        assert!(has_key(&r, "chats-label"), "Chats header always renders");
        assert!(has_key(&r, "chats-empty"), "empty guide renders");
        assert_eq!(mounted_chat_rows(&r), 0, "no chat rows mount");
    }

    #[test]
    fn chat_order_gen_bumps_only_when_the_order_changes() {
        let mut s = demo_state();
        let gen_before = s.chat_order_gen;
        assert!(!refresh_chat_order(&mut s), "steady state: no change");
        assert_eq!(s.chat_order_gen, gen_before);
        // Search text that matches the same set keeps the order (and gen).
        s.search = TextEdit::new("Launch");
        assert!(
            !refresh_chat_order(&mut s),
            "same resulting order: no bump (demo chat title matches)"
        );
        assert_eq!(s.chat_order_gen, gen_before);
        // A recency bump reorders: bump + gen advance.
        s.search = TextEdit::new("");
        s.sessions.push({
            let mut ses = Session::default();
            ses.id = "chat-bumped".into();
            ses.bot = "launch-bot".into();
            ses.kind = Some("chat".into());
            ses.title = Some("Bumped".into());
            ses.status = "idle".into();
            ses.updated_at_ms = i64::MAX - 1;
            ses
        });
        assert!(refresh_chat_order(&mut s), "new top chat: order changed");
        assert_eq!(s.chat_order_gen, gen_before + 1);
        assert_eq!(s.chat_order[0], "chat-bumped");
    }

    #[test]
    fn sidebar_activity_only_from_real_state() {
        let mut ses = Session::default();
        ses.bot = "b".into();
        ses.status = "idle".into();
        assert_eq!(bot_activity("idle", &[&ses]), None, "idle stays static");
        assert_eq!(bot_activity("", &[]), None);
        ses.status = "running".into();
        assert_eq!(
            bot_activity("running", &[&ses]),
            Some((BotActivity::Thinking, Some("Thinking…".into())))
        );
        ses.items
            .push(t_tool("tool/1", "grep {\"pattern\":\"x\"}", None));
        assert_eq!(
            bot_activity("running", &[&ses]),
            Some((BotActivity::Tool, Some("Searching folders…".into())))
        );
        // Calls of one step run in order: the oldest pending one is the
        // one executing, so the face/verb moves on as each finishes.
        ses.items
            .push(t_tool("tool/2", "edit {\"path\":\"a.rs\"}", None));
        assert_eq!(
            bot_activity("running", &[&ses]).map(|a| a.0),
            Some(BotActivity::Tool),
            "grep still executing, edit queued"
        );
        ses.items[0] = t_tool("tool/1", "grep {\"pattern\":\"x\"}", Some(true));
        assert_eq!(
            bot_activity("running", &[&ses]).map(|a| a.0),
            Some(BotActivity::Editing)
        );
        ses.items[1] = t_tool("tool/2", "edit {\"path\":\"a.rs\"}", Some(true));
        ses.items.push(t_tool("tool/3", "memory {}", None));
        assert_eq!(
            bot_activity("running", &[&ses]),
            Some((BotActivity::Memory, Some("Recalling memory…".into())))
        );
        ses.status = "paused".into();
        ses.paused_reason = Some("needs_approval".into());
        assert_eq!(
            bot_activity("paused", &[&ses]).map(|a| a.0),
            Some(BotActivity::NeedsApproval)
        );
        ses.paused_reason = Some("stuck".into());
        assert_eq!(
            bot_activity("paused", &[&ses]),
            Some((BotActivity::Error, None))
        );
        // Unloaded sessions: only the daemon's aggregated status, no invented verb detail.
        assert_eq!(
            bot_activity("running", &[]),
            Some((BotActivity::Thinking, Some("Working…".into())))
        );
    }

    #[test]
    fn bot_activity_precompute_matches_derivation() {
        // MED 5: the poll-precomputed map must equal the old per-view
        // derivation for every bot, incl. NeedsApproval, and the
        // generation must not move when nothing changed.
        let mut s = demo_state();
        let mk = |id: &str, bot: &str, status: &str| {
            let mut ses = Session::default();
            ses.id = id.into();
            ses.bot = bot.into();
            ses.status = status.into();
            ses
        };
        let mut running = mk("s-run", "data-bot", "running");
        running
            .items
            .push(t_tool("tool/1", "edit {\"path\":\"a.rs\"}", None));
        running.settle_gen = 3;
        let mut awaiting = mk("s-await", "media-bot", "awaiting_approval");
        awaiting.approvals.push(Approval {
            id: "a1".into(),
            call: "c1".into(),
            tool: "bash".into(),
            summary: "run it".into(),
            primary: None,
            secondary: None,
            session_approvable: true,
            session_pattern: None,
        });
        let mut paused = mk("s-pause", "design-bot", "paused");
        paused.paused_reason = Some("needs_approval: secret".into());
        let mut streaming = mk("s-stream", "copy-bot", "running");
        streaming.streaming_turn = Some("t9".into());
        s.sessions = vec![
            running,
            awaiting,
            paused,
            streaming,
            mk("s-idle", "launch-bot", "idle"),
        ];
        for (id, st) in [
            ("data-bot", "running"),
            ("media-bot", "awaiting_approval"),
            ("design-bot", "paused"),
            ("copy-bot", "running"),
            ("launch-bot", "idle"),
            ("expense-bot", "idle"),
        ] {
            if let Some(b) = s.bots.iter_mut().find(|b| b.id == id) {
                b.status = st.into();
            }
        }
        ensure_bot_activity(&mut s);
        let gen0 = s.bot_activity_gen;
        assert!(gen0 > 0, "first build bumps the generation");
        for b in &s.bots {
            let mine: Vec<&Session> = s.sessions.iter().filter(|x| x.bot == b.id).collect();
            let p = s
                .bot_activity_map
                .get(&b.id)
                .unwrap_or_else(|| panic!("precomputed entry for {}", b.id));
            assert_eq!(
                p.activity,
                bot_activity(&b.status, &mine),
                "{} activity",
                b.id
            );
            assert_eq!(p.expr, activity_expr(&b.status, &mine), "{} expr", b.id);
            assert_eq!(p.settle_gen, bot_settle_gen(&mine), "{} settle", b.id);
        }
        assert_eq!(
            s.bot_activity_map["media-bot"].activity,
            Some((BotActivity::NeedsApproval, Some("Needs approval".into())))
        );
        assert_eq!(
            s.bot_activity_map["design-bot"]
                .activity
                .as_ref()
                .map(|a| a.0),
            Some(BotActivity::NeedsApproval)
        );
        assert_eq!(
            s.bot_activity_map["data-bot"].activity,
            Some((BotActivity::Editing, Some("Editing file…".into())))
        );
        // No change -> no recompute.
        ensure_bot_activity(&mut s);
        assert_eq!(s.bot_activity_gen, gen0, "unchanged fingerprint is free");
        // A fold-like mutation (status) -> exactly one recompute.
        s.session_mut("s-stream").unwrap().status = "paused".into();
        s.session_mut("s-stream").unwrap().paused_reason = Some("stuck".into());
        ensure_bot_activity(&mut s);
        assert_eq!(s.bot_activity_gen, gen0 + 1);
        assert_eq!(
            s.bot_activity_map["copy-bot"]
                .activity
                .as_ref()
                .map(|a| a.0),
            Some(BotActivity::Error)
        );
    }

    #[test]
    fn roster_index_follows_apply_bots_reorder() {
        use serde_json::json;
        let mut s = demo_state();
        assert_eq!(s.bot_idx("launch-bot"), 0);
        assert_eq!(s.bot_idx("data-bot"), 1);
        let bots = |ids: &[&str]| -> Vec<serde_json::Value> {
            ids.iter()
                .map(|id| json!({ "id": id, "is_default": *id == "data-bot", "agents_md": "" }))
                .collect()
        };
        apply_bots(&mut s, &bots(&["data-bot", "launch-bot"]));
        assert_eq!(s.bot_idx("data-bot"), 0, "index rebuilt on reorder");
        assert_eq!(s.bot_idx("launch-bot"), 1);
        assert_eq!(s.bot_idx("nope"), 0, "unknown falls back to 0");
        apply_bots(&mut s, &bots(&["launch-bot", "data-bot"]));
        assert_eq!(s.bot_idx("launch-bot"), 0);
        assert_eq!(s.bot_idx("data-bot"), 1);
    }

    #[test]
    fn chat_poll_does_no_memory_skills_fingerprint_work() {
        // F2: at streaming poll rates the Chat page must not hash
        // every fact/skill to maintain caches no Chat view reads.
        let mut s = demo_state();
        s.page = Page::Chat;
        s.library.memory.facts = (1..=2000)
            .map(|id| library::MemoryFact {
                id,
                kind: "fact".into(),
                text: format!("fact {id}"),
                ..Default::default()
            })
            .collect();
        s.library.skills.skills = (0..500)
            .map(|i| library::SkillInfo {
                name: format!("skill-{i}"),
                description: format!("description {i}"),
                ..Default::default()
            })
            .collect();
        let mem_c0 = library::MEMORY_FILTER_RECOMPUTES.load(std::sync::atomic::Ordering::Relaxed);
        let skill_c0 = library::SKILLS_FILTER_RECOMPUTES.load(std::sync::atomic::Ordering::Relaxed);
        let mut tx = Tx::default();
        poll(&mut s, 1.0, &mut tx);
        let mem_gen = s.library.memory.filtered_gen;
        let skill_gen = s.library.skills.visible_gen;
        for i in 0..1000 {
            poll(&mut s, 2.0 + i as f64 * 0.033, &mut tx);
        }
        assert_eq!(
            s.library.memory.filtered_gen, mem_gen,
            "no memory refilter across 1000 Chat polls"
        );
        assert_eq!(
            s.library.skills.visible_gen, skill_gen,
            "no skills refilter across 1000 Chat polls"
        );
        assert!(!s.library.memory.filtered_fresh, "memory ensure never ran");
        assert!(!s.library.skills.visible_fresh, "skills ensure never ran");
        // Loose global-counter bound (parallel tests may recompute a
        // handful): per-poll hashing would add ~1000.
        let mem_delta =
            library::MEMORY_FILTER_RECOMPUTES.load(std::sync::atomic::Ordering::Relaxed) - mem_c0;
        let skill_delta =
            library::SKILLS_FILTER_RECOMPUTES.load(std::sync::atomic::Ordering::Relaxed) - skill_c0;
        assert!(
            mem_delta < 100,
            "memory recomputes during Chat polls: {mem_delta}"
        );
        assert!(
            skill_delta < 100,
            "skills recomputes during Chat polls: {skill_delta}"
        );
        // On the Memory page itself the generation-keyed ensure
        // computes once, then steady calls are free.
        library::ensure_memory_filtered(&mut s);
        let g = s.library.memory.filtered_gen;
        library::ensure_memory_filtered(&mut s);
        library::ensure_memory_filtered(&mut s);
        assert_eq!(s.library.memory.filtered_gen, g, "steady ensure is a hit");
        assert!(s.library.memory.filtered_fresh);
    }

    #[test]
    fn identical_relist_replies_skip_rebuilds() {
        // F6: an identical 3s relist must not rebuild the roster or
        // re-fold sessions (hash-skip), while a changed reply applies
        // with the max-recency rule intact.
        use serde_json::json;
        let mut s = demo_state();
        let bots_arr = vec![
            json!({ "id": "launch-bot", "is_default": true, "agents_md": "" }),
            json!({ "id": "data-bot", "is_default": false, "agents_md": "" }),
        ];
        assert!(
            apply_bots(&mut s, &bots_arr),
            "first apply swaps demo roster"
        );
        assert_eq!(s.bots.len(), 2);
        // A full re-apply would restore data-bot from the reply; the
        // hash-skip leaves the (locally shrunk) roster untouched.
        s.bots.retain(|b| b.id != "data-bot");
        let c0 = BOTS_APPLY_COUNT.load(Ordering::Relaxed);
        assert!(!apply_bots(&mut s, &bots_arr), "identical reply: unchanged");
        assert_eq!(s.bots.len(), 1, "hash-skip did not rebuild the roster");
        let delta = BOTS_APPLY_COUNT.load(Ordering::Relaxed) - c0;
        assert!(delta < 100, "bots rebuilt during identical relist: {delta}");
        // A changed reply applies again.
        let bots2 = vec![
            json!({ "id": "launch-bot", "is_default": true, "agents_md": "" }),
            json!({ "id": "data-bot", "is_default": false, "agents_md": "" }),
            json!({ "id": "media-bot", "is_default": false, "agents_md": "" }),
        ];
        assert!(apply_bots(&mut s, &bots2), "changed reply applies");
        assert_eq!(s.bots.len(), 3);
        // Sessions: identical reply keeps a session that only exists
        // locally (a full apply would retain-remove it).
        let sess = || {
            vec![json!({
                "id": "c1", "bot": "launch-bot", "kind": "chat",
                "title": "One", "status": "idle", "updated_at_ms": 100
            })]
        };
        apply_sessions(&mut s, &sess());
        let mut local = Session::default();
        local.id = "local-1".into();
        local.bot = "launch-bot".into();
        local.kind = Some("chat".into());
        s.sessions.push(local);
        let c0 = SESSIONS_APPLY_COUNT.load(Ordering::Relaxed);
        assert!(
            !apply_sessions(&mut s, &sess()),
            "identical reply: unchanged"
        );
        assert!(
            s.session("local-1").is_some(),
            "hash-skip kept the local-only session"
        );
        let delta = SESSIONS_APPLY_COUNT.load(Ordering::Relaxed) - c0;
        assert!(
            delta < 100,
            "sessions rebuilt during identical relist: {delta}"
        );
        // Changed reply (older stamp): applies, max-recency keeps 100.
        let older = vec![json!({
            "id": "c1", "bot": "launch-bot", "kind": "chat",
            "title": "One", "status": "idle", "updated_at_ms": 50
        })];
        apply_sessions(&mut s, &older);
        assert_eq!(
            s.session("c1").expect("c1").updated_at_ms,
            100,
            "max recency preserved across relists"
        );
    }

    #[test]
    fn chat_order_cache_skips_recompute_on_identical_poll() {
        // F6: unchanged (sessions fingerprint, query) polls skip the
        // collect+sort and leave `chat_order_gen` put; a recency
        // change recomputes and bumps exactly once.
        let mut s = demo_state();
        // ≥2 chats with distinct stamps (the demo seed holds one).
        for (id, updated) in [("c-a", 1_000i64), ("c-b", 2_000), ("c-c", 3_000)] {
            let mut ses = Session::default();
            ses.id = id.into();
            ses.bot = "launch-bot".into();
            ses.kind = Some("chat".into());
            ses.status = "idle".into();
            ses.updated_at_ms = updated;
            s.sessions.push(ses);
        }
        assert!(refresh_chat_order(&mut s));
        let gen0 = s.chat_order_gen;
        let c0 = CHAT_ORDER_RECOMPUTES.load(Ordering::Relaxed);
        for _ in 0..100 {
            assert!(!refresh_chat_order(&mut s), "steady poll: no order change");
        }
        assert_eq!(s.chat_order_gen, gen0);
        let delta = CHAT_ORDER_RECOMPUTES.load(Ordering::Relaxed) - c0;
        assert!(
            delta < 100,
            "chat order recomputed {delta} times on identical polls"
        );
        // A direct recency write (the shape local sends/deltas make)
        // is picked up by the fingerprint and bumps the gen once:
        // stamp the currently-last chat newest.
        let last = s.chat_order.last().expect("a chat").clone();
        s.session_mut(&last).unwrap().updated_at_ms = i64::MAX - 1;
        assert!(refresh_chat_order(&mut s), "recency change reorders");
        assert_eq!(s.chat_order_gen, gen0 + 1);
        assert_eq!(s.chat_order[0], last);
    }

    #[test]
    fn eviction_prunes_fold_indexes_and_rebases_window() {
        // F9: dropping head items rebases `visible_from` and rebuilds
        // the fold indexes — no stale entries, no unbounded maps.
        let mut s = demo_state();
        let mut ses = Session::default();
        ses.id = "s-evict".into();
        ses.bot = "data-bot".into();
        ses.kind = Some("chat".into());
        ses.status = "idle".into();
        ses.items = (0..1000)
            .map(|i| {
                if i % 2 == 0 {
                    Item::User {
                        key: format!("u/{i}"),
                        turn: format!("u{i}"),
                        text: format!("user {i}"),
                        reactions: Vec::new(),
                    }
                } else {
                    Item::Tool {
                        key: format!("t/{i}"),
                        call: format!("c{i}"),
                        label: format!("tool {i}"),
                        ok: Some(true),
                        output: String::new(),
                        guardian: None,
                        phrase: String::new(),
                        intent: String::new(),
                    }
                }
            })
            .collect();
        ses.visible_from = 900;
        ses.rebuild_item_index();
        assert_eq!(ses.turn_index.len(), 500);
        s.sessions.push(ses);
        enforce_retained_item_caps(&mut s);
        let ses = s.session("s-evict").unwrap();
        assert_eq!(ses.items.len(), MAX_ITEMS_PER_IDLE_SESSION, "capped at 300");
        assert_eq!(
            ses.visible_from, 200,
            "window rebased by the 700 dropped head items"
        );
        assert!(
            ses.turn_index.len() <= ses.items.len(),
            "turn index pruned to kept items: {} > {}",
            ses.turn_index.len(),
            ses.items.len()
        );
        assert!(ses.tool_index.len() <= ses.items.len());
        assert_eq!(ses.turn_index.len(), 150, "only kept user turns indexed");
        assert_eq!(ses.tool_index.len(), 150, "only kept tool calls indexed");
        // Kept entries point at the right (shifted) items; dropped
        // turns are gone (no stale self-heal entries either).
        let ses = s.session_mut("s-evict").unwrap();
        assert_eq!(ses.user_item_idx("u998"), Some(298));
        assert_eq!(ses.tool_item_idx("c999"), Some(299));
        assert_eq!(ses.user_item_idx("u0"), None, "dropped turn not indexed");
        assert_eq!(ses.turn_index.len(), 150, "lookup added no stale entry");
    }

    #[test]
    fn settings_closed_dropdowns_build_no_menu_and_cache_options() {
        // F10: with every dropdown closed, no menu elements mount,
        // and the model-options cache is a hit across steady polls.
        let mut s = demo_state();
        s.page = Page::Settings;
        s.last_page = Page::Settings;
        let bot = s.display_bot();
        s.last_page_bot = bot;
        s.models = vec![ModelEntry {
            id: "m1".into(),
            ..Default::default()
        }];
        let mut r = Runtime::new(
            s,
            view,
            (1280.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert!(
            r.find("settings-val-model").is_some(),
            "model pill mounted (Basics/General field rendered)"
        );
        for menu in [
            "settings-model-menu",
            "settings-wot-menu",
            "settings-web-search-menu",
            "settings-effort-menu",
        ] {
            assert!(r.find(menu).is_none(), "closed dropdown builds no {menu}");
        }
        assert!(r.state.settings.model_opts_valid, "options cache computed");
        let g = r.state.settings.model_opts_cache_gen;
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(
            r.state.settings.model_opts_cache_gen, g,
            "steady Settings polls hit the model-options cache"
        );
    }

    #[test]
    fn retained_item_caps_evict_idle_and_refetch_restores() {
        use serde_json::json;
        use std::io::Read;
        let mut s = demo_state();
        s.connected = true;
        // Current session (sel = demo-launch) is exempt; an idle
        // neighbour sheds history but keeps pending fields; an
        // awaiting-approval session is never touched.
        let mut old = Session::default();
        old.id = "s-old".into();
        old.bot = "data-bot".into();
        old.kind = Some("chat".into());
        old.status = "idle".into();
        old.items = (0..1000)
            .map(|i| Item::Assistant {
                scan: AssistantScan::default(),
                key: format!("msg/old-{i}"),
                turn: format!("old-{i}"),
                text: format!("reply {i}"),
                worked_s: None,
            })
            .collect();
        old.queue = vec![QueuedMsg {
            id: "q1".into(),
            text: "later".into(),
        }];
        let mut guarded = Session::default();
        guarded.id = "s-guard".into();
        guarded.bot = "media-bot".into();
        guarded.status = "awaiting_approval".into();
        guarded.items = old.items.clone();
        guarded.approvals.push(Approval {
            id: "a1".into(),
            call: "c1".into(),
            tool: "bash".into(),
            summary: "run".into(),
            primary: None,
            secondary: None,
            session_approvable: true,
            session_pattern: None,
        });
        s.sessions.push(old);
        s.sessions.push(guarded);
        enforce_retained_item_caps(&mut s);
        let old = s.session("s-old").unwrap();
        assert_eq!(old.items.len(), MAX_ITEMS_PER_IDLE_SESSION, "capped");
        assert!(old.items_evicted, "eviction flagged for refetch-on-open");
        assert_eq!(old.queue.len(), 1, "pending queue survives eviction");
        assert_eq!(old.status, "idle");
        let guarded = s.session("s-guard").unwrap();
        assert_eq!(guarded.items.len(), 1000, "approval session exempt");
        assert_eq!(guarded.approvals.len(), 1, "badge source intact");
        assert!(!guarded.items_evicted);
        // Precomputed badge still reports NeedsApproval for media-bot.
        ensure_bot_activity(&mut s);
        assert_eq!(
            s.bot_activity_map["media-bot"]
                .activity
                .as_ref()
                .map(|a| a.0),
            Some(BotActivity::NeedsApproval)
        );
        // Reopen: a subscribe goes out on the wire (socket pair) even
        // though the session is already in the subscribed set — that
        // re-subscribe is the eviction refetch, not the first subscribe.
        s.subscribed.insert("s-old".into());
        let (mut rd, wr) = std::os::unix::net::UnixStream::pair().unwrap();
        *s.writer.lock().unwrap() = Some(wr);
        rd.set_nonblocking(true).unwrap();
        open_session_by_id(&mut s, "s-old");
        let mut raw = [0u8; 8192];
        let n = rd.read(&mut raw).unwrap_or(0);
        let buf = String::from_utf8_lossy(&raw[..n]).to_string();
        assert!(
            buf.contains("\"subscribe\"") && buf.contains("s-old"),
            "refetch subscribe on open, got: {buf}"
        );
        *s.writer.lock().unwrap() = None;
        // The snapshot refills history and clears the flag (owned path).
        let messages: Vec<serde_json::Value> = (1..=5)
            .map(|i| {
                json!({
                    "role": if i % 2 == 0 { "assistant" } else { "user" },
                    "turn": format!("t{i}"), "text": format!("m{i}"), "ts_ms": i,
                })
            })
            .collect();
        let snap = json!({
            "id": "s-old", "bot": "data-bot", "status": "idle",
            "messages": messages,
            "notices": [], "pending_approvals": [], "pending_secrets": [], "queue": [],
        });
        apply_snapshot_owned(&mut s, snap);
        let old = s.session("s-old").unwrap();
        assert_eq!(old.items.len(), 5, "snapshot restored full history");
        assert!(!old.items_evicted);
    }

    #[test]
    fn popup_cache_keyed_by_draft() {
        let mut s = demo_state();
        s.draft = TextEdit::new("/mo");
        ensure_popup_cache(&mut s);
        let key1 = s.popup_cache_key;
        let a = popup_open(&s).expect("slash popup");
        assert_eq!(a.query, "mo");
        assert!(
            a.items.iter().any(|i| matches!(i, PopupItem::Command(_))),
            "models command listed"
        );
        // Same draft -> same computed model, fingerprint unchanged.
        ensure_popup_cache(&mut s);
        assert_eq!(s.popup_cache_key, key1);
        let b = popup_open(&s).expect("slash popup cached");
        assert_eq!(a.items, b.items);
        assert_eq!(a.skill_matched, b.skill_matched);
        // Slash skills section rode along in the same compute.
        assert_eq!(
            s.popup_cache.as_ref().unwrap().skill_matched,
            slash_skill_section(&s, "mo").matched.len()
        );
        // Changed draft -> recompute with a new key.
        s.draft = TextEdit::new("/mod");
        ensure_popup_cache(&mut s);
        assert_ne!(s.popup_cache_key, key1, "changed draft recomputes");
        let c = popup_open(&s).expect("slash popup recomputed");
        assert_eq!(c.query, "mod");
    }

    #[test]
    fn expression_follows_tool_labels() {
        let cases = [
            ("read {\"path\":\"a.rs\"}", Expr::Reading),
            ("grep {\"pattern\":\"x\"}", Expr::Reading),
            ("glob {\"pattern\":\"*.rs\"}", Expr::Reading),
            ("write {\"path\":\"a.rs\"}", Expr::Editing),
            ("edit {\"path\":\"a.rs\"}", Expr::Editing),
            ("bash {\"command\":\"ls\"}", Expr::Command),
            ("frobnicate {}", Expr::Command),
            ("http {\"url\":\"https://x.dev\"}", Expr::Web),
            ("fetch {\"url\":\"https://x.dev\"}", Expr::Web),
            ("websearch {\"query\":\"rust\"}", Expr::Search),
            ("web_search {\"query\":\"rust\"}", Expr::Search),
            ("search {\"pattern\":\"x\"}", Expr::Reading),
            ("mcp__gh__issues {}", Expr::Mcp),
            ("delegate {\"task\":\"x\"}", Expr::Delegate),
            ("job {\"action\":\"list\"}", Expr::Delegate),
            ("secret {\"action\":\"request\"}", Expr::Secret),
            (
                "memory {\"action\":\"recall\",\"query\":\"x\"}",
                Expr::MemoryRecall,
            ),
            ("memory {}", Expr::MemoryRecall),
            (
                "memory {\"action\":\"remember\",\"text\":\"x\"}",
                Expr::MemorySave,
            ),
            ("memory {\"action\":\"forget\",\"id\":3}", Expr::MemorySave),
            (
                "memory {\"action\":\"block\",\"block\":\"user\"}",
                Expr::MemorySave,
            ),
            ("skill {\"action\":\"load\"}", Expr::Skill),
        ];
        for (label, want) in cases {
            assert_eq!(tool_expr(label), want, "{label}");
        }
    }

    #[test]
    fn expression_only_from_real_state() {
        let mut ses = Session::default();
        ses.bot = "b".into();
        ses.status = "idle".into();
        assert_eq!(activity_expr("idle", &[&ses]), Expr::Idle);
        assert_eq!(session_expr(&ses), Expr::Idle);
        ses.status = "running".into();
        assert_eq!(activity_expr("running", &[&ses]), Expr::Thinking);
        ses.streaming_turn = Some("t".into());
        assert_eq!(session_expr(&ses), Expr::Replying);
        assert_eq!(activity_expr("running", &[&ses]), Expr::Replying);
        ses.items.push(t_tool(
            "tool/1",
            "memory {\"action\":\"remember\",\"text\":\"x\"}",
            None,
        ));
        assert_eq!(session_expr(&ses), Expr::MemorySave, "tool beats text");
        assert_eq!(
            bot_activity("running", &[&ses]).and_then(|a| a.1),
            Some("Saving memory…".into())
        );
        // A finished tool no longer drives the face.
        ses.items = vec![t_tool("tool/2", "bash {}", Some(true))];
        ses.streaming_turn = None;
        assert_eq!(session_expr(&ses), Expr::Thinking);
        ses.status = "paused".into();
        ses.paused_reason = Some("stuck".into());
        assert_eq!(session_expr(&ses), Expr::Error);
        assert_eq!(activity_expr("paused", &[&ses]), Expr::Error);
        ses.paused_reason = Some("needs_approval".into());
        assert_eq!(session_expr(&ses), Expr::NeedsApproval);
        // Unloaded sessions: status-only Thinking, never a guessed tool.
        assert_eq!(activity_expr("running", &[]), Expr::Thinking);
        assert_eq!(activity_expr("idle", &[]), Expr::Idle);
    }

    /// Live prop roots of `bot`'s faces, as decoded paths (`/` inside
    /// keys is percent-encoded in element paths).
    fn prop_paths(r: &Runtime<State>, bot: &str) -> Vec<String> {
        let needle = format!("#!avatar-prop%2F{bot}%2F");
        r.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter(|e| {
                e.path.rsplit('/').next().is_some_and(|last| {
                    last.starts_with(&needle) && !last[needle.len()..].contains("%2F")
                })
            })
            .map(|e| e.path.replace("%2F", "/"))
            .collect()
    }

    #[test]
    fn sidebar_and_chat_faces_act_out_activity() {
        let mut r = rt();
        expressions_scene(&mut r.state, None);
        r.frame(0.0);
        r.frame(0.5);
        for (bot, slug) in [
            ("data-bot", "reading"),
            ("media-bot", "editing"),
            ("design-bot", "memory-save"),
            ("copy-bot", "command"),
            ("expense-bot", "skill"),
        ] {
            let props = prop_paths(&r, bot);
            assert_eq!(props.len(), 1, "{bot}: one prop in its sidebar row");
            assert!(props[0].contains(&format!("botrow/{bot}")), "{props:?}");
            assert!(props[0].ends_with(&format!("avatar-prop/{bot}/{slug}")));
        }
        // Launch: sidebar + chat latest face both think.
        let launch = prop_paths(&r, "launch-bot");
        assert_eq!(launch.len(), 2, "{launch:?}");
        assert!(launch.iter().all(|p| p.ends_with("/thinking")));
        assert!(launch.iter().any(|p| p.contains("latest-face")));
        // Streaming text: the chat face switches to the pen.
        r.update(|st, _| {
            if let Some(x) = st.cur_mut() {
                x.streaming_turn = Some("t5".into());
            }
        });
        r.frame(1.0);
        r.frame(2.0);
        let launch = prop_paths(&r, "launch-bot");
        assert!(
            launch
                .iter()
                .any(|p| p.contains("latest-face") && p.ends_with("/replying")),
            "{launch:?}"
        );
        // Idle wots and plain call sites (chips, headers) carry no prop.
        r.update(|st, _| {
            for b in st.bots.iter_mut() {
                b.status = "idle".into();
            }
            st.sessions.retain(|x| !x.id.starts_with("demo-expr-"));
            if let Some(x) = st.cur_mut() {
                x.status = "idle".into();
                x.streaming_turn = None;
            }
        });
        r.frame(3.0);
        r.frame(4.0);
        assert!(prop_paths(&r, "data-bot").is_empty());
        assert!(prop_paths(&r, "launch-bot").is_empty());
    }

    /// Loop phase of the first live element whose path ends with `suffix`.
    fn loop_phase_of(r: &Runtime<State>, suffix: &str) -> Option<f64> {
        r.elements()
            .into_iter()
            .find(|e| !e.exiting && e.path.ends_with(suffix))
            .and_then(|e| e.loop_phase)
    }

    /// Phase step between two samples of a periodic loop, wrapped to [0, 1).
    fn phase_step(a: f64, b: f64) -> f64 {
        (b - a).rem_euclid(1.0)
    }

    fn start_running(r: &mut Runtime<State>) {
        if let Some(x) = r.state.cur_mut() {
            x.approvals.clear();
            x.status = "running".into();
        }
    }

    /// Engine proof for the frozen-loop report: with a daemon delta folded
    /// on every frame (a rebuild each frame), the blob loops keep advancing
    /// at their own period (phase survives rebuilds) and the renderer keeps
    /// a paced wake scheduled (no dependence on incoming events).
    #[test]
    fn blob_loops_advance_and_wake_while_streaming() {
        use serde_json::json;
        let mut r = rt();
        start_running(&mut r);
        r.frame(0.0);
        let sid = r.state.cur().unwrap().id.clone();
        let inbox = r.state.inbox.clone();
        // F4: the latest face breathes on the avatar element itself
        // (the duplicate wrapper loop is gone).
        let face = "latest-face/#!avatar%2Flaunch-bot%2F28";
        let row_face = "botrow%2Flaunch-bot/botrow-face-breathe";
        let mut seq = 1000u64;
        let mut stream = |r: &mut Runtime<State>, frames: usize| {
            for _ in 0..frames {
                seq += 1;
                inbox
                    .lock()
                    .unwrap()
                    .push_back(json!({"type": "delta", "seq": seq,
                    "session": sid, "event": {"type": "assistant_text_delta",
                    "turn": "live", "text": "word "}}));
                r.frame(1.0 / 30.0);
            }
        };
        stream(&mut r, 6);
        let f0 = loop_phase_of(&r, face).expect("latest face breathes");
        let s0 = loop_phase_of(&r, row_face).expect("sidebar face breathes");
        stream(&mut r, 12); // 0.4 s of rebuilds
        let f1 = loop_phase_of(&r, face).unwrap();
        let s1 = loop_phase_of(&r, row_face).unwrap();
        // Row wrapper: 1.6 s period, 0.4 s is a quarter turn. Latest
        // face: the avatar breathe at idx 0 is 3.2 s, so 0.4 s is an
        // eighth. A loop restarted by a rebuild would sit near 0
        // every frame instead.
        for (what, step, want) in [
            ("latest face", phase_step(f0, f1), 0.125),
            ("row face", phase_step(s0, s1), 0.25),
        ] {
            assert!(
                (step - want).abs() < 0.03,
                "{what} phase stepped {step}, want ~{want}"
            );
        }
        let wake = r.next_wake().expect("loops mounted keep a wake scheduled");
        assert!(
            wake.as_secs_f64() <= 1.0 / 30.0 + 1e-6,
            "paced wake {wake:?}"
        );
        // Perf-UI1: once the run finishes and the one-shot settle burst
        // has played out, an idle app must not keep waking at 30fps —
        // no wake at all, or one far slower than the 33ms loop pace.
        seq += 1;
        inbox
            .lock()
            .unwrap()
            .push_back(json!({"type": "delta", "seq": seq,
            "session": sid, "event": {"type": "turn_completed", "turn": "live"}}));
        for _ in 0..45 {
            r.frame(1.0 / 30.0);
        }
        match r.next_wake() {
            None => {}
            Some(idle_wake) => assert!(
                idle_wake.as_secs_f64() > 1.0 / 30.0 + 1e-6,
                "idle wake {idle_wake:?} still at loop pace"
            ),
        }
    }

    /// A sidebar row turning active must not remount its face. Perf-UI1:
    /// the idle eye is static (no blink loop — that's what let the app
    /// sleep); running mounts the blink on the same element path.
    #[test]
    fn row_face_keeps_phase_when_activity_starts() {
        let mut r = rt();
        r.frame(0.0);
        r.frame(0.5);
        // Genuinely idle (the demo seed's launch session starts running):
        // every bot + the open session idle, then settle a frame.
        r.update(|s, _| {
            for b in s.bots.iter_mut() {
                b.status = "idle".into();
            }
            if let Some(x) = s.cur_mut() {
                x.status = "idle".into();
                x.streaming_turn = None;
                x.approvals.clear(); // else the face is NeedsApproval, not idle
            }
        });
        // Let the running->idle eye-pose SNAP transition finish, so a
        // surviving `loop_phase` can only mean a perpetual loop.
        for _ in 0..30 {
            r.frame(1.0 / 30.0);
        }
        // Matched by the sidebar row + eye only, so a remount under a new
        // parent path (the old wrap-on-activity bug) still finds the eye.
        let eye = |r: &Runtime<State>| {
            r.elements().into_iter().find(|e| {
                !e.exiting
                    && e.path.contains("botrow%2Flaunch-bot")
                    && e.path.ends_with("eye%2Flaunch-bot%2F0")
            })
        };
        let before = eye(&r).expect("row eye mounted while idle");
        // Perf-UI1 gate, directly and at app level: an idle/small face
        // never animates. (The harness keeps reporting the eye's old
        // blink `loop_phase` after the sequence unmounts, so the
        // wake schedule — not the phase — is the live-loop probe.)
        assert!(!avatar_animated(28.0, false, Expr::Idle));
        assert!(!avatar_animated(18.0, true, Expr::Thinking));
        assert!(avatar_animated(28.0, true, Expr::Idle));
        assert!(avatar_animated(28.0, false, Expr::Thinking));
        match r.next_wake() {
            None => {}
            Some(w) => assert!(
                w.as_secs_f64() > 1.0 / 30.0 + 1e-6,
                "idle app still waking at loop pace: {w:?}"
            ),
        }
        start_running(&mut r);
        r.frame(1.0 / 30.0);
        r.frame(1.0 / 30.0);
        let after = eye(&r).expect("eye still mounted");
        assert_eq!(before.path, after.path, "face remounted under a new parent");
        let run_phase = after.loop_phase.expect("running eye track");
        r.frame(0.5);
        let run_later = eye(&r).expect("eye still mounted");
        let step = phase_step(run_phase, run_later.loop_phase.expect("phase track"));
        assert!(
            step > 0.01 && step < 0.9,
            "running eye phase should advance, stepped {step}"
        );
    }

    /// Only the blob animates: the ornament loops (orbits, activity
    /// spinners) are gone, and the row dot is static in the wot's accent.
    #[test]
    fn working_state_mounts_no_ornament_loops() {
        let mut r = rt();
        start_running(&mut r);
        r.frame(0.0);
        r.frame(1.0);
        for key in [
            "latest-orbit",
            "orbit-rot",
            "thinking-orbit",
            "act-orbit",
            "botrow-activity",
        ] {
            assert!(
                !r.elements().iter().any(|e| e.key.as_deref() == Some(key)),
                "{key} still mounted"
            );
        }
        let dot = r
            .elements()
            .into_iter()
            .find(|e| e.path.ends_with("botrow%2Flaunch-bot/botrow-dot"))
            .expect("static row dot");
        assert!(dot.loop_phase.is_none(), "row dot must not loop");
        assert!(r.find("thinking").is_some(), "thinking verb row stays");
    }
    /// The face follows the tool EXECUTING now: the oldest pending row
    /// of the latest run (a step logs all its calls before running them),
    /// never a row an older stopped run left unfinished.
    #[test]
    fn face_follows_executing_tool_not_queued_or_stale() {
        let user = |k: &str| Item::User {
            key: k.into(),
            turn: k.into(),
            text: "go".into(),
            reactions: Vec::new(),
        };
        let mut ses = Session::default();
        ses.bot = "b".into();
        ses.status = "running".into();
        ses.items = vec![
            user("msg/u1"),
            t_tool("tool/a", "bash {\"command\":\"make\"}", None),
            t_tool("tool/b", "memory {\"action\":\"recall\"}", None),
        ];
        assert_eq!(
            session_expr(&ses),
            Expr::Command,
            "executing bash, memory queued"
        );
        // Stale: an older run's edit never finished; the new run thinks.
        ses.items = vec![
            user("msg/u1"),
            t_tool("tool/old", "edit {\"path\":\"a.rs\"}", None),
            user("msg/u2"),
        ];
        assert_eq!(session_expr(&ses), Expr::Thinking);
        assert_eq!(
            bot_activity("running", &[&ses]),
            Some((BotActivity::Thinking, Some("Thinking…".into())))
        );
        ses.items
            .push(t_tool("tool/c", "read {\"path\":\"a.rs\"}", None));
        assert_eq!(session_expr(&ses), Expr::Reading);
    }

    /// Element `key` inside the chat's latest face: `(rect, opacity, scale)`.
    fn latest_face_el(r: &Runtime<State>, key: &str) -> Option<([f32; 4], f32, f32)> {
        r.elements()
            .into_iter()
            .find(|e| !e.exiting && e.path.contains("latest-face") && e.key.as_deref() == Some(key))
            .map(|e| (e.rect, e.opacity, e.scale))
    }

    fn chat_running(label: Option<&str>, reduced: bool) -> Runtime<State> {
        let mut r = rt();
        r.set_system_reduced_motion(reduced);
        expressions_scene(&mut r.state, label);
        r.frame(0.0);
        r.frame(1.0 / 30.0);
        r
    }

    /// Per-kind proof on the chat's latest face: each running tool kind
    /// mounts its own prop, and that prop's signature part really moves
    /// (two samples differ) — bash's output line scrolls, memory's halo
    /// swells, edit's page hops, read's eyes sweep, reply dots type.
    #[test]
    fn chat_face_differs_and_moves_per_running_tool_kind() {
        let cases: [(Option<&str>, &str, &str); 11] = [
            (
                Some("websearch {\"query\":\"x\"}"),
                "search",
                "avatar-prop/launch-bot/search/lens",
            ),
            (
                Some("mcp__github__list_issues {}"),
                "mcp",
                "avatar-prop/launch-bot/mcp/plug",
            ),
            (
                Some("bash {\"command\":\"make\"}"),
                "command",
                "avatar-prop/launch-bot/command/out",
            ),
            (
                Some("memory {\"action\":\"recall\",\"query\":\"x\"}"),
                "memory-recall",
                "avatar-halo/launch-bot",
            ),
            (
                Some("edit {\"path\":\"a.rs\"}"),
                "editing",
                "avatar-prop/launch-bot/editing/page",
            ),
            (
                Some("grep {\"pattern\":\"x\"}"),
                "reading",
                "eyes/launch-bot",
            ),
            (
                Some("http {\"url\":\"https://x.dev\"}"),
                "web",
                "avatar-prop/launch-bot/web/ripple",
            ),
            (
                Some("delegate {\"task\":\"x\"}"),
                "delegate",
                "avatar-prop/launch-bot/delegate/parent",
            ),
            (
                Some("secret {\"name\":\"K\"}"),
                "secret",
                "avatar-prop/launch-bot/secret/shine",
            ),
            (
                Some("skill {\"action\":\"load\"}"),
                "skill",
                "avatar-prop/launch-bot/skill/sparkle",
            ),
            (None, "thinking", "avatar-prop/launch-bot/thinking/cloud"),
        ];
        let mut slugs = HashSet::new();
        for (label, slug, mover) in cases {
            let mut r = chat_running(label, false);
            let props = prop_paths(&r, "launch-bot");
            assert!(
                props
                    .iter()
                    .any(|p| p.contains("latest-face") && p.ends_with(&format!("/{slug}"))),
                "{slug}: {props:?}"
            );
            assert!(slugs.insert(slug), "kinds share a prop");
            let a = latest_face_el(&r, mover).unwrap_or_else(|| panic!("{mover} mounted"));
            let mut moved = false;
            for _ in 0..12 {
                r.frame(1.0 / 30.0);
                let b = latest_face_el(&r, mover).unwrap();
                moved |= (a.0[0] - b.0[0]).abs() > 0.3
                    || (a.0[1] - b.0[1]).abs() > 0.3
                    || (a.1 - b.1).abs() > 0.05
                    || (a.2 - b.2).abs() > 0.02;
            }
            assert!(moved, "{slug}: {mover} did not animate: {a:?}");
        }
        // Responding to the user vs editing a file: different props.
        let mut r = chat_running(None, false);
        r.update(|st, _| {
            if let Some(x) = st.cur_mut() {
                x.streaming_turn = Some("t9".into());
            }
        });
        r.frame(1.0 / 30.0);
        r.frame(0.5);
        assert!(latest_face_el(&r, "avatar-prop/launch-bot/replying/dot-0").is_some());
        assert!(latest_face_el(&r, "avatar-prop/launch-bot/editing/page").is_none());
        // Memory gets the halo; bash and edit never do.
        for label in ["bash {}", "edit {\"path\":\"a\"}"] {
            let r = chat_running(Some(label), false);
            assert!(
                latest_face_el(&r, "avatar-halo/launch-bot").is_none(),
                "{label}"
            );
        }
    }

    /// Web search has its own face, distinct from http's globe, and only
    /// while the `websearch` call is the one EXECUTING: queued behind
    /// another call, finished, or left over from a stopped run it is not.
    #[test]
    fn websearch_face_only_while_executing_and_distinct_from_http() {
        let user = |k: &str| Item::User {
            key: k.into(),
            turn: k.into(),
            text: "go".into(),
            reactions: Vec::new(),
        };
        let search = "websearch {\"query\":\"rust gui\"}";
        let mut ses = Session::default();
        ses.bot = "b".into();
        ses.status = "running".into();
        ses.items = vec![user("msg/u1"), t_tool("tool/s", search, None)];
        assert_eq!(session_expr(&ses), Expr::Search);
        assert_eq!(activity_expr("running", &[&ses]), Expr::Search);
        // http executing: the globe, not the magnifier.
        ses.items = vec![
            user("msg/u1"),
            t_tool("tool/h", "http {\"url\":\"https://x.dev\"}", None),
        ];
        assert_eq!(session_expr(&ses), Expr::Web);
        assert_ne!(Expr::Web.slug(), Expr::Search.slug());
        // Queued behind an executing http call: still the globe.
        ses.items.push(t_tool("tool/s", search, None));
        assert_eq!(session_expr(&ses), Expr::Web);
        // Finished search: no longer drives the face.
        ses.items = vec![user("msg/u1"), t_tool("tool/s", search, Some(true))];
        assert_eq!(session_expr(&ses), Expr::Thinking);
        // Stale row from an older run: the new run thinks.
        ses.items = vec![
            user("msg/u1"),
            t_tool("tool/s", search, None),
            user("msg/u2"),
        ];
        assert_eq!(session_expr(&ses), Expr::Thinking);
        // Stopped / idle session: settles to idle.
        ses.items = vec![user("msg/u1"), t_tool("tool/s", search, None)];
        ses.status = "idle".into();
        assert_eq!(session_expr(&ses), Expr::Idle);
        assert_eq!(activity_expr("idle", &[&ses]), Expr::Idle);

        // Rendered: the search face mounts lens + result lines, no globe,
        // and the lines light up while the lens sweeps.
        let mut r = chat_running(Some(search), false);
        assert!(latest_face_el(&r, "avatar-prop/launch-bot/search/lens").is_some());
        assert!(latest_face_el(&r, "avatar-prop/launch-bot/web/ripple").is_none());
        let a = latest_face_el(&r, "avatar-prop/launch-bot/search/hit-0").unwrap();
        let mut lit = false;
        for _ in 0..20 {
            r.frame(1.0 / 30.0);
            let b = latest_face_el(&r, "avatar-prop/launch-bot/search/hit-0").unwrap();
            lit |= (a.1 - b.1).abs() > 0.2;
        }
        assert!(lit, "result line never lit up: {a:?}");
        let r = chat_running(Some("http {\"url\":\"https://x.dev\"}"), false);
        assert!(latest_face_el(&r, "avatar-prop/launch-bot/web/ripple").is_some());
        assert!(latest_face_el(&r, "avatar-prop/launch-bot/search/lens").is_none());
        // Finishing the search run settles the face: no search prop left.
        let mut r = chat_running(Some(search), false);
        finish_live_run(&mut r);
        for _ in 0..30 {
            r.frame(1.0 / 30.0);
        }
        assert!(latest_face_el(&r, "avatar-prop/launch-bot/search/lens").is_none());
        assert_eq!(session_expr(r.state.cur().unwrap()), Expr::Idle);
    }

    /// Reduce Motion: the prop and halo hold their calm first beat (two
    /// samples identical), and a finished run shows no settle burst.
    #[test]
    fn reduce_motion_holds_blob_props_static() {
        for (label, mover) in [
            ("bash {}", "avatar-prop/launch-bot/command/out"),
            ("memory {\"action\":\"recall\"}", "avatar-halo/launch-bot"),
            (
                "edit {\"path\":\"a\"}",
                "avatar-prop/launch-bot/editing/page",
            ),
            (
                "websearch {\"query\":\"x\"}",
                "avatar-prop/launch-bot/search/lens",
            ),
            (
                "websearch {\"query\":\"x\"}",
                "avatar-prop/launch-bot/search/hit-1",
            ),
            ("websearch {\"query\":\"x\"}", "eyes/launch-bot"),
        ] {
            let mut r = chat_running(Some(label), true);
            let a = latest_face_el(&r, mover).expect("prop mounted under RM");
            for _ in 0..10 {
                r.frame(1.0 / 30.0);
                let b = latest_face_el(&r, mover).unwrap();
                assert!(
                    (a.0[0] - b.0[0]).abs() < 0.01
                        && (a.0[1] - b.0[1]).abs() < 0.01
                        && (a.1 - b.1).abs() < 0.01
                        && (a.2 - b.2).abs() < 0.01,
                    "{mover} moved under Reduce Motion: {a:?} -> {b:?}"
                );
            }
        }
        let mut r = chat_running(Some("bash {}"), true);
        finish_live_run(&mut r);
        for _ in 0..6 {
            r.frame(1.0 / 30.0);
            let burst = latest_face_el(&r, "avatar-settle/launch-bot/1");
            assert!(
                burst.is_none_or(|b| b.1 < 0.01),
                "RM burst visible: {burst:?}"
            );
        }
    }

    /// Fold a live `turn_completed` for the open session.
    fn finish_live_run(r: &mut Runtime<State>) {
        let sid = r.state.cur().unwrap().id.clone();
        r.state.inbox.lock().unwrap().push_back(serde_json::json!({
            "type": "delta", "seq": 9000, "session": sid,
            "event": {"type": "turn_completed", "turn": "t9"}}));
        r.frame(1.0 / 30.0);
    }

    /// A finished run settles the face back to neutral (no prop, no
    /// halo) with one ring burst that fades to nothing; a snapshot-built
    /// idle session never bursts.
    #[test]
    fn idle_settles_neutral_with_one_shot_burst() {
        let mut r = chat_running(Some("memory {\"action\":\"recall\"}"), false);
        assert!(latest_face_el(&r, "avatar-halo/launch-bot").is_some());
        finish_live_run(&mut r);
        assert_eq!(r.state.cur().unwrap().settle_gen, 1);
        assert_eq!(session_expr(r.state.cur().unwrap()), Expr::Idle);
        let mut peak = 0.0f32;
        for _ in 0..6 {
            r.frame(1.0 / 30.0);
            if let Some(b) = latest_face_el(&r, "avatar-settle/launch-bot/1") {
                peak = peak.max(b.1);
            }
        }
        assert!(peak > 0.3, "settle burst visible mid-flight: {peak}");
        for _ in 0..30 {
            r.frame(1.0 / 30.0);
        }
        let end = latest_face_el(&r, "avatar-settle/launch-bot/1").map_or(0.0, |b| b.1);
        assert!(end < 0.01, "burst leaves nothing behind: {end}");
        assert!(
            prop_paths(&r, "launch-bot")
                .iter()
                .all(|p| !p.contains("latest-face")),
            "idle face carries no prop"
        );
        assert!(latest_face_el(&r, "avatar-halo/launch-bot").is_none());
        // Sidebar row of the same wot settles too (same generation).
        assert!(r.elements().iter().any(|e| {
            e.path.contains("botrow%2Flaunch-bot")
                && e.key.as_deref() == Some("avatar-settle/launch-bot/1")
        }));
        // Snapshot-built idle sessions land at rest: no burst.
        let r = rt();
        assert!(!r.elements().iter().any(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("avatar-settle/"))
        }));
    }
    /// Group status follows the executing-tool rule: running (asterisk +
    /// shimmer, intent from the executing call) only while the session
    /// runs a tool of that group; an idle session's leftover unfinished
    /// row (after a stop) is completed-style, static, "Stopped".
    #[test]
    fn group_shimmer_only_while_session_executes_its_tool() {
        let items = vec![
            Item::User {
                key: "msg/u1".into(),
                turn: "u1".into(),
                text: "go".into(),
                reactions: Vec::new(),
            },
            t_tool("tool/c1", "bash {\"command\":\"date\"}", Some(true)),
            t_tool("tool/c2", "read {\"path\":\"/r/a.rs\"}", None),
            t_tool("tool/c3", "edit {\"path\":\"/r/b.rs\"}", None),
        ];
        let mk = |status: &str| {
            let mut st = demo_state();
            {
                let ses = st.session_mut("demo-launch").expect("demo session");
                ses.approvals.clear();
                ses.status = status.into();
                ses.items = items.clone();
            }
            let mut r = Runtime::new(
                st,
                view,
                (1280.0, 800.0),
                Env {
                    system_dark: true,
                    scale: 2.0,
                },
            );
            r.poll = Some(poll);
            r.frame(0.0);
            r
        };
        let intent = |r: &Runtime<State>| {
            r.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("tool-group-intent/tool/c1"))
                .expect("intent")
        };
        let spin = |r: &Runtime<State>| {
            r.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("tool-group-glyph/tool/c1-spin"))
        };
        // Running: c2 executes (c3 is queued behind it).
        let r = mk("running");
        let i = intent(&r);
        assert_eq!(i.text.as_deref(), Some("Reading a.rs"));
        assert!(i.loop_phase.is_some(), "executing group shimmers");
        assert!(spin(&r), "running asterisk");
        // Idle after a stop: same rows, nothing animates.
        let mut r = mk("idle");
        let i = intent(&r);
        assert!(i.loop_phase.is_none(), "stale row must not shimmer");
        assert!(!spin(&r), "stale row shows the completed-style glyph");
        r.update(|st, _| {
            st.expanded.insert("tool-group/tool/c1".into());
            st.expanded.insert("tool/c2".into());
        });
        r.frame(0.5);
        assert!(
            !r.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("tool-glyph/c2-spin")),
            "stale step row is static"
        );
        assert!(
            r.elements()
                .iter()
                .any(|e| e.text.as_deref().is_some_and(|t| t.contains("Stopped"))),
            "stale step says Stopped, never Done"
        );
    }

    /// Seed two queued messages on the running demo session (short +
    /// long-enough-to-ellipsise), settled past the row enter tweens.
    fn seed_two_queued(r: &mut Runtime<State>) {
        r.update(|s, _| {
            if let Some(x) = s.cur_mut() {
                x.status = "running".into();
                x.queue = vec![
                    QueuedMsg {
                        id: "q1".into(),
                        text: "thank you".into(),
                    },
                    QueuedMsg {
                        id: "q2".into(),
                        text: "also ping @Social Bot when the replies slow down, \
                               and add the exact counts from the thread to the launch \
                               note so the morning summary has the real numbers in it"
                            .into(),
                    },
                ];
            }
        });
        settle_frames(r, 60);
    }

    /// Owned snapshot of one keyed element (rect, role, label, help
    /// tooltip, text, text-cut flag, radius) for queue-row asserts.
    struct ElInfo {
        rect: [f32; 4],
        role: String,
        label: Option<String>,
        help: Option<String>,
        text: Option<String>,
        text_cut: bool,
        radius: f32,
    }

    fn elinfo(r: &Runtime<State>, key: &str) -> ElInfo {
        let e = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("element {key} present"));
        ElInfo {
            rect: e.rect,
            role: e.role.to_string(),
            label: e.label.clone(),
            help: e.help.clone(),
            text: e.text.clone(),
            text_cut: e.text_cut,
            radius: e.radius,
        }
    }

    #[test]
    fn queued_rows_are_compact_icon_rows_aligned_with_composer() {
        let mut r = rt();
        r.frame(0.0);
        // Focus the field so the bar paints at scale 1.0 (its unfocused
        // rest pose is a 0.98 paint scale over the same layout box):
        // presented rects then compare layout column edges directly.
        r.update(|s, _| s.draft.focused = true);
        settle_frames(&mut r, 90);
        let bar_before = elinfo(&r, "composer-bar").rect;

        seed_two_queued(&mut r);

        // Anchoring: the composer bar's rect is identical with the
        // queue mounted — the stream above absorbs the row heights.
        let bar_after = elinfo(&r, "composer-bar").rect;
        for i in 0..4 {
            assert!(
                (bar_after[i] - bar_before[i]).abs() < 0.5,
                "composer-bar rect[{i}] moved with queue present: {bar_before:?} -> {bar_after:?}"
            );
        }

        let row1 = elinfo(&r, "queue/q1").rect;
        let row2 = elinfo(&r, "queue/q2").rect;
        for (row, id) in [(row1, "q1"), (row2, "q2")] {
            assert!(
                (row[3] - 36.0).abs() < 1.0,
                "queue/{id} row height ~36px: {row:?}"
            );
            // Same centred column as the composer bar: edges align.
            assert!(
                (row[0] - bar_after[0]).abs() < 1.0 && (row[2] - bar_after[2]).abs() < 1.0,
                "queue/{id} row width/left matches composer bar: {row:?} vs {bar_after:?}"
            );
            assert!(
                row[1] + row[3] <= bar_after[1] + 0.5,
                "queue/{id} row sits above the composer bar: {row:?} vs {bar_after:?}"
            );
        }
        // Stacked compactly at the 6px column gap, directly above the bar.
        assert!(
            (row2[1] - (row1[1] + row1[3]) - 6.0).abs() < 1.0,
            "queued rows stack at a 6px gap: {row1:?} -> {row2:?}"
        );

        // Anatomy per row: drawn clock glyph + ellipsised text + exactly
        // two icon-only buttons whose label AND help tooltip are the
        // verbs (no visible pill text anywhere).
        assert!(
            r.elements()
                .iter()
                .all(|e| e.text.as_deref() != Some("Send now")
                    && e.text.as_deref() != Some("Remove")),
            "no visible Send now / Remove pill labels"
        );
        for id in ["q1", "q2"] {
            let clock = elinfo(&r, &format!("queue-clock/{id}")).rect;
            assert!(
                (clock[2] - 16.0).abs() < 1.0 && (clock[3] - 16.0).abs() < 1.0,
                "queue-clock/{id} is a 16px drawn glyph: {clock:?}"
            );
            let now = elinfo(&r, &format!("queue-now/{id}"));
            assert_eq!(now.role, "button", "queue-now/{id} role");
            assert_eq!(
                now.label.as_deref(),
                Some("Send now"),
                "queue-now/{id} label"
            );
            assert_eq!(
                now.help.as_deref(),
                Some("Send now"),
                "queue-now/{id} tooltip"
            );
            assert!(
                (now.rect[2] - 28.0).abs() < 1.0
                    && (now.rect[3] - 28.0).abs() < 1.0
                    && (now.radius - 14.0).abs() < 0.5,
                "queue-now/{id} is a 28px round icon button: {:?} r{}",
                now.rect,
                now.radius
            );
            let del = elinfo(&r, &format!("queue-del/{id}"));
            assert_eq!(del.role, "button", "queue-del/{id} role");
            assert_eq!(del.label.as_deref(), Some("Remove"), "queue-del/{id} label");
            assert_eq!(
                del.help.as_deref(),
                Some("Remove"),
                "queue-del/{id} tooltip"
            );
            assert!(
                (del.rect[2] - 28.0).abs() < 1.0
                    && (del.rect[3] - 28.0).abs() < 1.0
                    && (del.radius - 14.0).abs() < 0.5,
                "queue-del/{id} is a 28px round icon button: {:?} r{}",
                del.rect,
                del.radius
            );
            // Buttons at the row's right end, send-now left of remove.
            let row = elinfo(&r, &format!("queue/{id}")).rect;
            assert!(
                now.rect[0] < del.rect[0] && del.rect[0] + del.rect[2] <= row[0] + row[2] + 0.5,
                "queue/{id} icons pinned right in send/remove order"
            );
            assert!(
                has_key(&r, &format!("queue-send-icon/{id}")),
                "send glyph {id}"
            );
            assert!(
                has_key(&r, &format!("queue-remove-icon/{id}")),
                "remove glyph {id}"
            );
        }

        // Text: short message whole on one line; long message cut to
        // the row width (one line, ending before the send icon).
        let t1 = elinfo(&r, "queue-text/q1");
        assert_eq!(
            t1.text.as_deref(),
            Some("thank you"),
            "short queued text whole"
        );
        assert!(!t1.text_cut, "short queued text not cut");
        let t2 = elinfo(&r, "queue-text/q2");
        assert!(t2.text_cut, "long queued text truncated to row width");
        assert!(t2.rect[3] < 24.0, "queued text is one line: {:?}", t2.rect);
        let now2 = elinfo(&r, "queue-now/q2").rect;
        assert!(
            t2.rect[0] + t2.rect[2] <= now2[0] + 0.5,
            "truncated text ends before the send icon: {:?} vs {now2:?}",
            t2.rect
        );
    }

    #[test]
    fn queue_remove_icon_drops_that_message() {
        let mut r = rt();
        r.frame(0.0);
        seed_two_queued(&mut r);
        let (x, y) = r.find("queue-del/q1").expect("remove icon q1");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        settle_frames(&mut r, 30);
        let ids: Vec<&str> = r
            .state
            .cur()
            .map(|x| x.queue.iter().map(|q| q.id.as_str()).collect())
            .unwrap_or_default();
        assert_eq!(ids, ["q2"], "remove icon drops only its own queued message");
        assert!(!has_key(&r, "queue/q1"), "removed row unmounted");
        assert!(has_key(&r, "queue/q2"), "other queued row stays");
    }

    #[test]
    fn queue_send_now_icon_sends_send_queued_now_op() {
        use std::io::Read;
        let mut r = rt();
        r.frame(0.0);
        seed_two_queued(&mut r);
        // Live path: capture the op the handler writes to the daemon
        // socket (existing send_op pattern), by id.
        let (writer, mut reader) = UnixStream::pair().expect("socket pair");
        reader
            .set_read_timeout(Some(Duration::from_millis(500)))
            .expect("read timeout");
        {
            let mut w = r.state.writer.lock().unwrap();
            *w = Some(writer);
        }
        r.state.demo = false;
        let (x, y) = r.find("queue-now/q1").expect("send-now icon q1");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        let mut buf = String::new();
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    if buf.contains("send_queued_now") {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let op_line = buf
            .lines()
            .find(|l| l.contains("send_queued_now"))
            .unwrap_or_else(|| panic!("send_queued_now op written, got: {buf:?}"));
        let line: serde_json::Value = serde_json::from_str(op_line).expect("op line is JSON");
        let op = &line["op"];
        assert_eq!(op["type"], "send_queued_now", "send-now icon op type");
        assert_eq!(op["session"], "demo-launch", "send-now icon op session");
        assert_eq!(op["id"], "q1", "send-now icon op carries its row id");
    }
}
