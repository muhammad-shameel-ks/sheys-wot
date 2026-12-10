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

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::tok::motion;
use rune::{
    Align, AppSpec, Beat, Color, Curve, Cx, Easing, El, LoopSpec, ScrollSpec, Sequence, TextEdit,
    TextStyle, Transition, Tx, Waker, col, color, el, row, text, text_input,
};

mod jobs_page;
mod library;
mod markdown;
mod mcp_page;
mod secrets_page;
mod settings_page;
mod variant_memory;
mod variant_messages;
mod variant_settings;
mod variant_sidebar;
mod wot_admin;

// ---------------------------------------------------------------- tokens

fn c(hex: &str) -> Color {
    color::hex(hex).unwrap_or(Color::WHITE)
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
const MENTION: &str = "#5aa9ff";
const HEART: &str = "#ff4d6d";
const AMBER: &str = "#f5a623";
const RED: &str = "#ff5f57";
const GREEN_OK: &str = "#3ddc84";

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

#[derive(Clone, Debug)]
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
}

#[derive(Clone, Debug)]
enum Item {
    Date(String),
    User {
        key: String,
        turn: String,
        text: String,
        reacted: bool,
    },
    Assistant {
        key: String,
        turn: String,
        text: String,
    },
    Tool {
        key: String,
        call: String,
        label: String,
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
            | Item::Tool { key, .. }
            | Item::Notice { key, .. } => key.as_str(),
        }
    }
}

#[derive(Clone, Debug)]
struct Approval {
    id: String,
    tool: String,
    summary: String,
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
    title: Option<String>,
    status: String,
    seq: u64,
    items: Vec<Item>,
    approvals: Vec<Approval>,
    secrets: Vec<SecretReq>,
    queue: Vec<QueuedMsg>,
    paused_reason: Option<String>,
    streaming_turn: Option<String>,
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

/// Variant-exploration scenes (`--scene variant-*`): set by a scene arm,
/// rendered by `variant_root` instead of the normal `view`. Each kind is
/// owned by one `variant_*.rs` file (see `docs/tasks/desktop-revamp.md`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Variant {
    Messages(u8),
    Sidebar(u8),
    Memory(u8),
    Settings(u8),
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

struct State {
    bots: Vec<Bot>,
    sessions: Vec<Session>,
    selected_bot: String,
    draft_bot: String,
    sel: Sel,
    draft: TextEdit,
    edit_draft: TextEdit,
    editing: Option<String>, // item key being edited (current session)
    conn_label: String,
    connected: bool,
    demo: bool,
    error_note: String,
    inbox: Arc<Mutex<VecDeque<serde_json::Value>>>,
    writer: Arc<Mutex<Option<UnixStream>>>,
    req_seq: u64,
    pending: HashMap<String, (String, String)>, // req_id -> (kind, arg)
    subscribed: HashSet<String>,
    /// Secret input drafts, parallel to the current session's `secrets` order is NOT
    /// guaranteed—keyed by request id; the parallel-vec index is resolved in the view.
    secret_drafts: Vec<(String, TextEdit)>,
    expanded: HashSet<String>,
    search_open: bool,
    search: TextEdit,
    suppress_edit: Option<(String, String)>, // (turn, text) of a locally-applied edit
    last_list_t: f64,
    clock_t: f64,
    demo_reply: Option<(f64, String)>,
    demo_turn: u64,
    demo_reply_idx: usize,
    page: Page,
    variant: Option<Variant>,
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

static BLINK_BEATS: [Beat; 5] = [
    Beat::new(0.0).scale(1.0),
    Beat::new(3.55).scale(1.0),
    Beat::new(3.68).scale(0.15).easing(Easing::EASE_OUT),
    Beat::new(3.82).scale(1.0).easing(Easing::EASE_OUT),
    Beat::new(3.9).scale(1.0),
];

fn blink_anim(delay: f64) -> Sequence {
    // Uniform-scale squint: 1 -> 0.15 -> 1, repeating every ~3.9s, staggered per bot.
    Sequence::new(&BLINK_BEATS).delay(delay).repeating()
}

static SHAKE_BEATS: [Beat; 4] = [
    Beat::new(0.0).translate(0.0, 0.0),
    Beat::new(0.07).translate(-3.0, 0.0),
    Beat::new(0.14).translate(3.0, 0.0),
    Beat::new(0.22).translate(0.0, 0.0),
];

/// A bot face: one filled shape + two pill eyes (the identity constant).
/// Breathing (`looping` scale) + blinking eyes make the roster feel alive.
fn avatar(bot: &Bot, size: f32, idx: usize, running: bool) -> El {
    let (light, base) = ACCENTS[bot.accent % ACCENTS.len()];
    let breathe = LoopSpec::scale(3.2 + (idx % 3) as f64 * 0.4, idx as f64 * 0.37, 0.99, 1.015);
    let blink = blink_anim((idx as f64 * 0.53) % 2.4);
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
        el().key(format!("eye/{}/{i}", bot.id))
            .absolute(ex - eye_w / 2.0, cy - eye_h / 2.0)
            .size(eye_w, eye_h)
            .radius(eye_w / 2.0)
            .fill(c("#101014"))
            .scale_xy(
                if running { 1.15 } else { 1.0 },
                if running { 1.15 } else { 1.0 },
            )
            .offset(if running { 1.5 } else { 0.0 }, 0.0)
            .motion(motion::SNAP)
            .sequence(blink)
    };
    el().key(format!("avatar/{}/{}", bot.id, size as i32))
        .size(size, size)
        .looping(breathe)
        .child(shape_el)
        .child(eye(0, cx - spread))
        .child(eye(1, cx + spread))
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
            key: "msg/t1".into(),
            turn: "t1".into(),
            text: "Proofs look right, so the cards ship tomorrow. Reviewers have their units, and social posts are queued. Last thing is the launch email. The copy is ready, and I set it for 9 AM since that's when your last launch email got the most opens.".into(),
        },
        Item::User { key: "msg/t2".into(), turn: "t2".into(), text: "love the subject line. schedule it".into(), reacted: true },
        Item::Date("Thursday 10:12 AM".into()),
        Item::Assistant {
            key: "msg/t3".into(),
            turn: "t3".into(),
            text: "Pendel Arc is live! I pinged @Social Bot to keep an eye on the conversation on X.".into(),
        },
        Item::User { key: "msg/t4".into(), turn: "t4".into(), text: "amazing, what are people saying so far?".into(), reacted: false },
    ];
    launch.approvals = vec![Approval {
        id: "demo-approval".into(),
        tool: "Schedule launch email".into(),
        summary: "Launch email · \u{201c}Meet Pendel Arc\u{201d}\nWaitlist · Thursday 9:00 AM PT"
            .into(),
        primary: Some("Schedule it".into()),
        secondary: Some("Edit first".into()),
    }];
    State {
        bots,
        sessions: vec![launch],
        selected_bot: "launch-bot".into(),
        draft_bot: "launch-bot".into(),
        sel: Sel::Session("demo-launch".into()),
        draft: TextEdit::new(""),
        edit_draft: TextEdit::new(""),
        editing: None,
        conn_label: "Demo · wotd not reachable yet".into(),
        connected: false,
        demo: true,
        error_note: String::new(),
        inbox: Arc::new(Mutex::new(VecDeque::new())),
        writer: Arc::new(Mutex::new(None)),
        req_seq: 0,
        pending: HashMap::new(),
        subscribed: HashSet::new(),
        secret_drafts: Vec::new(),
        expanded: HashSet::new(),
        search_open: false,
        search: TextEdit::new(""),
        suppress_edit: None,
        last_list_t: -10.0,
        clock_t: 0.0,
        demo_reply: None,
        demo_turn: 100,
        demo_reply_idx: 0,
        page: Page::Chat,
        variant: None,
        last_page: Page::Chat,
        last_page_bot: String::new(),
        settings: settings_page::SettingsState::default(),
        library: library::LibraryState::default(),
        mcp: mcp_page::McpState::default(),
        jobs: jobs_page::JobsState::default(),
        secrets_admin: secrets_page::SecretsState::default(),
        wot_admin: wot_admin::WotAdminState::default(),
    }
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

fn io_loop(
    inbox: Arc<Mutex<VecDeque<serde_json::Value>>>,
    writer_slot: Arc<Mutex<Option<UnixStream>>>,
    waker: Waker,
) {
    loop {
        push_inbox(
            &inbox,
            &waker,
            serde_json::json!({ "type": "_daemon", "state": "connecting" }),
        );
        let stream = match UnixStream::connect(socket_path()) {
            Ok(s) => s,
            Err(_) => {
                push_inbox(
                    &inbox,
                    &waker,
                    serde_json::json!({ "type": "_daemon", "state": "unreachable" }),
                );
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let read_half = match stream.try_clone() {
            Ok(h) => h,
            Err(_) => {
                std::thread::sleep(Duration::from_secs(2));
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
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        }
        if dbg_on() {
            eprintln!(
                "[wot-desktop] connected to wotd {version} via {}",
                socket_path().display()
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
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn setup(s: &mut State, waker: Waker) {
    if rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some() {
        return;
    }
    let inbox = s.inbox.clone();
    let writer = s.writer.clone();
    std::thread::spawn(move || io_loop(inbox, writer, waker));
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

fn apply_bots(s: &mut State, arr: &[serde_json::Value]) {
    if s.demo {
        s.demo = false;
        s.sessions.retain(|x| !x.id.starts_with("demo-"));
        if matches!(s.sel, Sel::Session(ref id) if id.starts_with("demo-")) {
            s.sel = Sel::Draft;
        }
    }
    let old: HashMap<String, Bot> = s.bots.iter().map(|b| (b.id.clone(), b.clone())).collect();
    s.bots = arr
        .iter()
        .map(|b| {
            let id = get_str(b, "id");
            let (accent, shape) = appearance(&id);
            let prev = old.get(&id);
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
            }
        })
        .collect();
    if s.bots.iter().all(|b| b.id != s.selected_bot) {
        s.selected_bot = s.default_bot();
        s.draft_bot = s.selected_bot.clone();
    }
}

fn apply_sessions(s: &mut State, arr: &[serde_json::Value]) {
    let keep_ids: HashSet<String> = arr.iter().map(|x| get_str(x, "id")).collect();
    s.sessions.retain(|x| keep_ids.contains(&x.id));
    for sum in arr {
        let id = get_str(sum, "id");
        let kind = get(sum, "kind").as_str().map(|x| x.to_string());
        if matches!(kind.as_deref(), Some("sub") | Some("job")) {
            continue; // runs are not chats
        }
        let bot = get_str(sum, "bot");
        let title = get(sum, "title").as_str().map(|x| x.to_string());
        let status = get_str(sum, "status");
        match s.session(&id) {
            Some(_) => {
                let ses = s.session_mut(&id).unwrap();
                ses.bot = bot;
                ses.kind = kind;
                ses.title = title;
                ses.status = if ses.status.is_empty() {
                    status
                } else {
                    ses.status.clone()
                };
            }
            None => {
                let mut ses = Session::default();
                ses.id = id.clone();
                ses.bot = bot;
                ses.kind = kind;
                ses.title = title;
                ses.status = status;
                s.sessions.push(ses);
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
    // Bot previews + aggregate status from their sessions.
    for b in s.bots.iter_mut() {
        let mut agg = "idle";
        let mut rank = 0;
        let mut preview = String::new();
        for ses in s.sessions.iter().filter(|x| x.bot == b.id) {
            let (r, st) = match ses.status.as_str() {
                "awaiting_approval" => (3, "awaiting_approval"),
                "paused" => (2, "paused"),
                "running" => (1, "running"),
                _ => (0, "idle"),
            };
            if r > rank {
                rank = r;
                agg = st;
            }
            if preview.is_empty() {
                preview = ses.title.clone().unwrap_or_default();
            }
        }
        b.status = agg.into();
        if !preview.is_empty() {
            b.preview = preview;
        }
    }
}

fn apply_snapshot(s: &mut State, snap: &serde_json::Value) {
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
                title: x.title.clone(),
                status: x.status.clone(),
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
    let messages = get(snap, "messages")
        .as_array()
        .cloned()
        .unwrap_or_default();
    let notices = get(snap, "notices").as_array().cloned().unwrap_or_default();
    let mut notice_at: HashMap<usize, Vec<serde_json::Value>> = HashMap::new();
    for n in &notices {
        let at = get(n, "at_message").as_u64().unwrap_or(0) as usize;
        notice_at.entry(at).or_default().push(n.clone());
    }
    let push_notice = |ses: &mut Session, n: &serde_json::Value, idx: usize| {
        ses.items.push(Item::Notice {
            key: format!("notice/snap-{idx}-{}", get_str(n, "kind")),
            kind: get_str(n, "kind"),
            title: get_str(n, "title"),
            detail: get_str(n, "detail"),
        });
    };
    for (i, m) in messages.iter().enumerate() {
        if let Some(ns) = notice_at.get(&i) {
            for n in ns {
                push_notice(&mut ses, n, i);
            }
        }
        let turn = id_str(get(m, "turn"));
        let text = get_str(m, "text");
        let key = format!("msg/{turn}");
        if get_str(m, "role") == "user" {
            ses.items.push(Item::User {
                key,
                turn,
                text,
                reacted: false,
            });
        } else {
            ses.items.push(Item::Assistant { key, turn, text });
        }
    }
    if let Some(ns) = notice_at.get(&messages.len()) {
        for n in ns {
            push_notice(&mut ses, n, messages.len());
        }
    }
    ses.approvals = get(snap, "pending_approvals")
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| Approval {
                    id: get_str(x, "id"),
                    tool: get_str(x, "tool"),
                    summary: get_str(x, "summary"),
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
    match s.session_mut(&id) {
        Some(x) => *x = ses,
        None => s.sessions.push(ses),
    }
}

fn apply_delta(s: &mut State, msg: &serde_json::Value) {
    let sid = get_str(msg, "session");
    let seq = get(msg, "seq").as_u64().unwrap_or(0);
    let ev = get(msg, "event").clone();
    let etype = get_str(&ev, "type");
    let suppress_snapshot = s.suppress_edit.clone();
    let mut suppressed_hit = false;
    let ses = match s.session_mut(&sid) {
        Some(x) => x,
        None => return,
    };
    if seq > 0 && seq <= ses.seq {
        return; // dedupe replayed deltas
    }
    ses.seq = seq.max(ses.seq);
    match etype.as_str() {
        "user_message" => {
            let turn = id_str(get(&ev, "turn"));
            let text = get_str(&ev, "text");
            if let Some((t, tx)) = &suppress_snapshot {
                if *t == turn && *tx == text {
                    suppressed_hit = true;
                    ses.status = "running".into();
                }
            }
            if !suppressed_hit {
                ses.items.push(Item::User {
                    key: format!("msg/{turn}"),
                    turn,
                    text,
                    reacted: false,
                });
                ses.status = "running".into();
            }
        }
        "assistant_text_delta" => {
            let turn = id_str(get(&ev, "turn"));
            let text = get_str(&ev, "text");
            ses.streaming_turn = Some(turn.clone());
            match ses.items.last_mut() {
                Some(Item::Assistant {
                    turn: t, text: tx, ..
                }) if *t == turn => tx.push_str(&text),
                _ => ses.items.push(Item::Assistant {
                    key: format!("msg/{turn}"),
                    turn,
                    text,
                }),
            }
            ses.status = "running".into();
        }
        "assistant_message_done" => {
            ses.streaming_turn = None;
        }
        "tool_call_started" => {
            let call = id_str(get(&ev, "call"));
            let tool = get_str(&ev, "tool");
            let args = get(&ev, "args");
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
            ses.items.push(Item::Tool {
                key: format!("tool/{call}"),
                call,
                label,
                ok: None,
                output: String::new(),
                guardian: None,
            });
            ses.status = "running".into();
        }
        "tool_call_finished" => {
            let call = id_str(get(&ev, "call"));
            let ok = get(&ev, "ok").as_bool().unwrap_or(false);
            let out = get_str(&ev, "output");
            for it in ses.items.iter_mut() {
                if let Item::Tool {
                    call: c,
                    ok: o,
                    output,
                    ..
                } = it
                {
                    if *c == call {
                        *o = Some(ok);
                        *output = out.chars().take(1200).collect();
                    }
                }
            }
        }
        "approval_requested" => {
            let a = get(&ev, "approval");
            ses.approvals.push(Approval {
                id: get_str(a, "id"),
                tool: get_str(a, "tool"),
                summary: get_str(a, "summary"),
                primary: None,
                secondary: None,
            });
            ses.status = "awaiting_approval".into();
        }
        "approval_resolved" => {
            let aid = id_str(get(&ev, "approval"));
            ses.approvals.retain(|a| a.id != aid);
            if ses.status == "awaiting_approval" {
                ses.status = "running".into();
            }
        }
        "secret_requested" => {
            let r = get(&ev, "request");
            ses.secrets.push(SecretReq {
                id: get_str(r, "id"),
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
            ses.status = "awaiting_approval".into();
        }
        "secret_resolved" => {
            let rid = id_str(get(&ev, "id"));
            let stored = get(&ev, "stored").as_bool().unwrap_or(false);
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
        }
        "guardian_review" => {
            let call = id_str(get(&ev, "call"));
            let verdict = get_str(&ev, "verdict");
            let reason = get_str(&ev, "reason");
            let label = format!("Guardian {verdict} — {reason}");
            let mut placed = false;
            for it in ses.items.iter_mut() {
                if let Item::Tool {
                    call: c, guardian, ..
                } = it
                {
                    if *c == call {
                        *guardian = Some(label.clone());
                        placed = true;
                    }
                }
            }
            if !placed {
                ses.items.push(Item::Notice {
                    key: format!("notice/guardian-{call}"),
                    kind: "guardian".into(),
                    title: label,
                    detail: String::new(),
                });
            }
        }
        "message_queued" => {
            ses.queue.push(QueuedMsg {
                id: get_str(&ev, "id"),
                text: get_str(&ev, "text"),
            });
        }
        "message_dequeued" => {
            let qid = get_str(&ev, "id");
            ses.queue.retain(|q| q.id != qid);
        }
        "memory_recalled" => {
            let n = get(&ev, "count").as_u64().unwrap_or(0);
            ses.items.push(Item::Notice {
                key: format!("notice/mem-{}", id_str(get(&ev, "turn"))),
                kind: "memory".into(),
                title: format!("Recalled {n} memories"),
                detail: get_str(&ev, "text"),
            });
        }
        "skills_changed" => {
            ses.items.push(Item::Notice {
                key: format!("notice/skills-{}", id_str(get(&ev, "turn"))),
                kind: "skills".into(),
                title: "Skills updated for this turn".into(),
                detail: get_str(&ev, "text"),
            });
        }
        "mcp_tools_changed" => {
            let added = get(&ev, "added").as_array().map(|a| a.len()).unwrap_or(0);
            let removed = get(&ev, "removed").as_array().map(|a| a.len()).unwrap_or(0);
            ses.items.push(Item::Notice {
                key: format!("notice/mcp-{seq}"),
                kind: "mcp".into(),
                title: format!("MCP tools changed (+{added} −{removed})"),
                detail: String::new(),
            });
        }
        "skill_learned" => {
            let name = get_str(&ev, "name");
            let kind = get_str(&ev, "kind");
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
                detail: get_str(&ev, "reason"),
            });
        }
        "compacted" => {
            let before = get(&ev, "tokens_before").as_u64().unwrap_or(0);
            let after = get(&ev, "tokens_after").as_u64().unwrap_or(0);
            let frames = get(&ev, "frames").as_array().map(|a| a.len()).unwrap_or(0);
            ses.items.push(Item::Notice {
                key: format!("notice/compact-{seq}"),
                kind: "compacted".into(),
                title: format!("Context compacted · {before} → {after} tokens"),
                detail: {
                    let mut d = get_str(&ev, "summary");
                    if frames > 0 {
                        d.push_str(&format!("\n({frames} snap frames — not rendered as chat)"));
                    }
                    if let Some(mem) = get(&ev, "saved_memories").as_u64() {
                        if mem > 0 {
                            d.push_str(&format!("\nSaved {mem} memories before compacting."));
                        }
                    }
                    d
                },
            });
        }
        "shaken" => {
            let before = get(&ev, "tokens_before").as_u64().unwrap_or(0);
            let after = get(&ev, "tokens_after").as_u64().unwrap_or(0);
            ses.items.push(Item::Notice {
                key: format!("notice/shaken-{seq}"),
                kind: "shaken".into(),
                title: format!("Freed context · {before} → {after} tokens"),
                detail: String::new(),
            });
        }
        "paused" => {
            let reason = get(&ev, "reason");
            let kind = get_str(reason, "kind");
            let detail = get_str(reason, "detail");
            ses.paused_reason = Some(if detail.is_empty() {
                kind
            } else {
                format!("{kind}: {detail}")
            });
            ses.status = "paused".into();
        }
        "resumed" => {
            ses.paused_reason = None;
            ses.status = "running".into();
        }
        "turn_completed" => {
            ses.status = "idle".into();
            ses.streaming_turn = None;
        }
        "turn_failed" => {
            ses.status = "idle".into();
            ses.streaming_turn = None;
            ses.items.push(Item::Notice {
                key: format!("notice/failed-{seq}"),
                kind: "error".into(),
                title: "Turn failed".into(),
                detail: get_str(&ev, "message"),
            });
        }
        "rewound" => {
            ses.items.clear();
            ses.seq = 0;
            let sid2 = sid.clone();
            // Re-snapshot after the borrow of ses ends: handled by caller flag below.
            let _ = ses; // end the session borrow before sending on `s`
            let _ = send_op(
                s,
                serde_json::json!({ "type": "subscribe", "session": sid2, "since_seq": null }),
            );
            return;
        }
        _ => {}
    }
    if suppressed_hit {
        s.suppress_edit = None;
    }
}

fn apply_message(s: &mut State, msg: &serde_json::Value) -> bool {
    let t = get_str(msg, "type");
    match t.as_str() {
        "_daemon" => {
            match get_str(msg, "state").as_str() {
                "connected" => {
                    s.connected = true;
                    // NOTE: `demo` stays true until the first real `bots` reply
                    // lands (apply_bots swaps the demo seed out wholesale);
                    // clearing it here would strand the selection on demo-launch.
                    s.conn_label = format!("Connected · wotd {}", get_str(msg, "version"));
                    s.subscribed.clear();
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
        "bots" => {
            if let Some(a) = get(msg, "bots").as_array() {
                apply_bots(s, a);
            }
            true
        }
        "sessions" => {
            if let Some(a) = get(msg, "sessions").as_array() {
                apply_sessions(s, a);
            }
            true
        }
        "session_created" => {
            // Wire shape: `session` is a bare SessionId string (protocol SessionCreated),
            // not a SessionSummary — the summary arrives via the next list_sessions.
            let req = get_str(msg, "req_id");
            let (_, botarg) = s.pending.remove(&req).unwrap_or_default();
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
                    ses.kind = Some("chat".into());
                    s.sessions.push(ses);
                }
                if !s.subscribed.contains(&sid) {
                    s.subscribed.insert(sid.clone());
                    let _ = send_op(
                        s,
                        serde_json::json!({ "type": "subscribe", "session": sid, "since_seq": null }),
                    );
                }
                s.sel = Sel::Session(sid);
                if !botarg.is_empty() {
                    s.selected_bot = botarg;
                }
            }
            true
        }
        "snapshot" => {
            apply_snapshot(s, get(msg, "session"));
            true
        }
        "delta" => {
            // Secret drafts for resolved ids are pruned after the fold.
            apply_delta(s, msg);
            let live: HashSet<String> = s
                .sessions
                .iter()
                .flat_map(|x| x.secrets.iter().map(|y| y.id.clone()))
                .collect();
            s.secret_drafts.retain(|(id, _)| live.contains(id));
            true
        }
        "error" => {
            s.error_note = get_str(msg, "message");
            true
        }
        "memory" | "dreamed" => library::handle_memory(s, msg),
        "skills" | "tidied" => library::handle_skills(s, msg),
        "mcp" | "mcp_auth" => mcp_page::handle_mcp(s, msg),
        "jobs" => jobs_page::handle_jobs(s, msg),
        "runs" => jobs_page::handle_runs(s, msg),
        "secrets" => secrets_page::handle_secrets(s, msg),
        "global_prompt" => wot_admin::handle_global(s, msg),
        "ack" => false,
        _ => false,
    }
}

fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    s.clock_t = t;
    let mut changed = false;
    // Demo reply (offline seed stays alive).
    if let Some((at, text)) = s.demo_reply.clone() {
        if t >= at {
            s.demo_reply = None;
            s.demo_turn += 1;
            let turn = format!("demo-{}", s.demo_turn);
            if let Some(ses) = s.cur_mut() {
                ses.items.push(Item::Assistant {
                    key: format!("msg/{turn}"),
                    turn,
                    text,
                });
                ses.status = "idle".into();
                ses.streaming_turn = None;
            }
            changed = true;
        }
    }
    // Periodic re-list (no push for roster changes; same 3s cadence as the web UI).
    if s.connected && t - s.last_list_t > 3.0 {
        list_all(s);
        s.last_list_t = t;
    }
    let mut drained: Vec<serde_json::Value> = Vec::new();
    if let Ok(mut q) = s.inbox.lock() {
        while let Some(m) = q.pop_front() {
            drained.push(m);
        }
    }
    for m in &drained {
        if apply_message(s, m) {
            changed = true;
        }
    }
    // Page/bot transitions fetch their data (on_open sends the list ops, or
    // seeds demo rows when offline).
    let bot_now = s.display_bot();
    if s.page != s.last_page || bot_now != s.last_page_bot {
        match s.page {
            Page::Memory => library::memory_on_open(s),
            Page::Skills => library::skills_on_open(s),
            Page::Mcp => mcp_page::on_open(s),
            Page::Jobs => jobs_page::on_open(s),
            Page::Secrets => secrets_page::on_open(s),
            Page::Settings => settings_page::on_open(s),
            Page::Chat => {}
        }
        s.last_page = s.page;
        s.last_page_bot = bot_now;
        changed = true;
    }
    if changed {
        // Daemon commits are unprompted: entrances would land instantly without this.
        tx.animated();
    }
    changed
}

// ---------------------------------------------------------------- actions

fn open_bot(s: &mut State, bot_id: &str) {
    s.selected_bot = bot_id.to_string();
    s.draft_bot = bot_id.to_string();
    s.editing = None;
    s.page = Page::Chat;
    // Newest ordinary (non-chat, non-peer) session for this wot, else draft.
    let main = s
        .sessions
        .iter()
        .filter(|x| {
            x.bot == bot_id
                && !matches!(x.kind.as_deref(), Some("chat" | "sub" | "job"))
                && !x.id.starts_with("demo-chat")
        })
        .map(|x| x.id.clone())
        .next();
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
}

fn new_chat(s: &mut State) {
    s.draft_bot = if s.selected_bot.is_empty() {
        s.default_bot()
    } else {
        s.selected_bot.clone()
    };
    s.sel = Sel::Draft;
    s.editing = None;
    s.page = Page::Chat;
}

/// Open any session by id (chat or a sub/job run transcript from the Jobs page),
/// subscribing if needed; the snapshot/deltas fill it in.
fn open_session_by_id(s: &mut State, id: &str) {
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
    s.sel = Sel::Session(id.to_string());
    s.page = Page::Chat;
    s.editing = None;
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

fn send_current(s: &mut State, tx: &mut Tx) {
    let text = s.draft.text.trim().to_string();
    if text.is_empty() {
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
                ses.kind = Some("chat".into());
                ses.title = Some(text.clone());
                ses.status = "running".into();
                let turn = format!("demo-{}", s.demo_turn);
                ses.items.push(Item::User {
                    key: format!("msg/{turn}"),
                    turn,
                    text,
                    reacted: false,
                });
                s.sessions.push(ses);
                s.sel = Sel::Session(sid);
                schedule_demo_reply(s);
            } else {
                let req = s.next_req();
                s.pending
                    .insert(req.clone(), ("start_chat".into(), s.draft_bot.clone()));
                let _ = send_op_with_id(
                    s,
                    req,
                    serde_json::json!({
                        "type": "start_chat", "bot": s.draft_bot, "text": text,
                        "idempotency_key": uid(), "options": {}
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
                        reacted: false,
                    });
                    ses.status = "running".into();
                }
                schedule_demo_reply(s);
            } else {
                let _ = send_op(
                    s,
                    serde_json::json!({
                        "type": "send_message", "session": sid, "text": text,
                        "idempotency_key": uid(), "options": {}
                    }),
                );
            }
        }
    }
    s.draft.clear();
    tx.scroll_to_bottom("messages");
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
        for it in ses.items.iter_mut() {
            if it.key() == item_key {
                if let Item::User { turn, text: t, .. } = it {
                    found = Some((turn.clone(), true));
                    *t = text.clone();
                }
            }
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

fn delete_chat(s: &mut State, sid: &str) {
    if s.demo {
        s.sessions.retain(|x| x.id != sid);
        if s.sel == Sel::Session(sid.to_string()) {
            s.sel = Sel::Draft;
        }
        return;
    }
    let _ = send_op(
        s,
        serde_json::json!({ "type": "delete_chat", "session": sid }),
    );
    s.sessions.retain(|x| x.id != sid);
    if s.sel == Sel::Session(sid.to_string()) {
        s.sel = Sel::Draft;
    }
}

// ---------------------------------------------------------------- view helpers

fn rich_text(source: &str, color: Color, style: rune::TextStyle) -> El {
    // Paragraphs: each becomes a wrapping row of word spans (@mentions coloured).
    let mut out = col().key("rich").w_full().gap(8.0);
    let mut any = false;
    for para in source.split('\n') {
        any = true;
        let mut row = row().key("rich-line").w_full().flex_wrap().gap(0.0);
        if para.is_empty() {
            row = row.child(text(" ".to_string()).font(style).color(color));
        }
        for word in para.split_inclusive(' ') {
            let is_mention = word.trim_start().starts_with('@') && word.trim().len() > 1;
            let colr = if is_mention { c(MENTION) } else { color };
            row = row.child(text(word.to_string()).font(style).color(colr).shrink());
        }
        out = out.child(row);
    }
    if !any {
        out = out.child(text(source.to_string()).font(style).color(color).w_full());
    }
    out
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
        .h(36.0)
        .px(18.0)
        .center()
        .radius(18.0)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(c("#ffffff"))
        .press_scale(0.96)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(on_press)
        .child(text(label).font(body(13.5, 600.0)).color(fg))
}

fn icon_circle(
    key: &str,
    glyph: &str,
    label: &str,
    size: f32,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .size(size, size)
        .center()
        .radius(size / 2.0)
        .fill(c("#2a2a2a"))
        .border(1.0, c(BORDER2))
        .hover_fill(c("#3a3a3a"))
        .press_scale(0.94)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .on_press(on_press)
        .child(
            text(glyph.to_string())
                .font(body(size * 0.45, 500.0))
                .color(c("#e5e5e5")),
        )
}

fn thinking_row(verb: &str, accent_hex: &str) -> El {
    let accent = c(accent_hex);
    let dots: [f32; 3] = [
        -std::f32::consts::FRAC_PI_2,
        std::f32::consts::FRAC_PI_6,
        std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_6,
    ];
    let mut orbit = el()
        .key("orbit-rot")
        .size(22.0, 22.0)
        .absolute(0.0, 0.0)
        .looping(LoopSpec::rotation(1.4));
    for (i, a) in dots.iter().enumerate() {
        let x = 11.0 + 7.5 * a.cos() - 2.0;
        let y = 11.0 + 7.5 * a.sin() - 2.0;
        orbit = orbit.child(
            el().key(format!("orbit-dot-{i}"))
                .absolute(x, y)
                .size(4.0, 4.0)
                .radius(2.0)
                .fill(accent),
        );
    }
    let box_el = el()
        .key("thinking-orbit")
        .size(22.0, 22.0)
        .child(orbit)
        .child(
            el().key("orbit-core")
                .absolute(8.5, 8.5)
                .size(5.0, 5.0)
                .radius(2.5)
                .fill(accent)
                .looping(LoopSpec::scale(1.4, 0.0, 0.85, 1.12)),
        );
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
        .child(box_el)
        .child(
            text(verb.to_string())
                .key(format!("verb/{verb}"))
                .font(body(13.0, 500.0))
                .color(c(TEXT3))
                .transition(Transition::opacity().springs(motion::pair::SNAP)),
        )
}

fn status_dot(status: &str) -> El {
    match status {
        "running" => el()
            .size(8.0, 8.0)
            .radius(4.0)
            .fill(c(ACCENTS[0].0))
            .looping(LoopSpec::opacity(1.6, 0.0, 0.35, 1.0)),
        "awaiting_approval" => el()
            .size(8.0, 8.0)
            .radius(4.0)
            .fill(c(AMBER))
            .looping(LoopSpec::opacity(1.1, 0.0, 0.3, 1.0)),
        "paused" => el().size(8.0, 8.0).radius(4.0).fill(c(RED)),
        _ => el().size(8.0, 8.0).radius(4.0).fill(c("#3a3a3a")),
    }
}

fn message_view(s: &State, ses: &Session, item: &Item, idx: usize) -> El {
    match item {
        Item::Date(d) => row()
            .key(format!("date/{d}"))
            .w_full()
            .center()
            .py(6.0)
            .child(text(d.clone()).font(body(12.0, 500.0)).color(c("#777777"))),
        Item::User {
            key,
            text: txt,
            reacted,
            ..
        } => {
            let editing = s.editing.as_deref() == Some(item.key());
            let bubble_fill = if editing { c("#2c2c2c") } else { c("#f5f5f5") };
            let mut bubble = col()
                .key(key.clone())
                .radius(if editing { 16.0 } else { 28.0 })
                .fill(bubble_fill)
                .px(18.0)
                .py(11.0)
                .max_w(640.0)
                .motion(motion::MORPH)
                .transition(enter_rise())
                .enter_in_instant()
                .enter_delay((idx % 5) as f32 * 0.03);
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
                bubble = bubble.child(
                    text(txt.clone())
                        .font(body(15.0, 400.0))
                        .color(c("#111111"))
                        .w_full(),
                );
                // Hover affordance is press-based here (no per-element hover state in
                // the view): a small ghost "Edit" pill under the bubble opens the morph.
                let k2 = key.clone();
                bubble = bubble.on_press(move |st: &mut State| begin_edit(st, &k2));
            }
            wrap = wrap.child(bubble);
            if *reacted && !editing {
                wrap = wrap.child(
                    el().key(format!("heart/{key}"))
                        .pin(None, None, Some(12.0), Some(-9.0))
                        .h(20.0)
                        .px(5.0)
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
                        .enter_delay(0.25)
                        .child(
                            text("\u{2764}".to_string())
                                .font(body(10.0, 400.0))
                                .color(c(HEART)),
                        ),
                );
            }
            row()
                .key(format!("urow/{key}"))
                .w_full()
                .justify_end()
                .child(wrap)
        }
        Item::Assistant { key, text: txt, .. } => {
            let streaming = ses.streaming_turn.as_deref()
                == Some(item.key().strip_prefix("msg/").unwrap_or(""));
            let colr = if ses.status == "paused" {
                c(TEXT2)
            } else {
                c(TEXT)
            };
            let mut inner = col()
                .key(key.clone())
                .radius(18.0)
                .fill(c(BUBBLE_BOT))
                .px(16.0)
                .py(12.0)
                .max_w(640.0)
                .motion(motion::REFLOW)
                .transition(enter_rise())
                .enter_in_instant()
                .enter_delay((idx % 5) as f32 * 0.03)
                .opacity(if ses.status == "paused" { 0.65 } else { 1.0 })
                .child(markdown::render_markdown(txt));
            if streaming {
                inner = inner.child(
                    el().key("stream-caret")
                        .mt(6.0)
                        .size(2.0, 14.0)
                        .radius(1.0)
                        .fill(c(TEXT3))
                        .looping(LoopSpec::opacity(1.06, 0.0, 0.15, 1.0)),
                );
            }
            let _ = colr;
            row()
                .key(format!("arow/{key}"))
                .w_full()
                .justify_start()
                .child(inner)
        }
        Item::Tool {
            key,
            call,
            label,
            ok,
            output,
            guardian,
        } => {
            let expanded = s.expanded.contains(key);
            let glyph = match ok {
                None => {
                    let rot = el()
                        .key("tool-spin")
                        .size(14.0, 14.0)
                        .absolute(0.0, 0.0)
                        .looping(LoopSpec::rotation(0.9))
                        .child(
                            el().absolute(5.0, 0.0)
                                .size(4.0, 4.0)
                                .radius(2.0)
                                .fill(c(TEXT3)),
                        );
                    el().key("tool-glyph").size(14.0, 14.0).child(rot)
                }
                Some(true) => el()
                    .key("tool-glyph")
                    .size(14.0, 14.0)
                    .center()
                    .radius(7.0)
                    .fill(c("#14532d"))
                    .child(
                        text("\u{2713}".to_string())
                            .font(body(9.0, 700.0))
                            .color(c(GREEN_OK)),
                    ),
                Some(false) => el()
                    .key("tool-glyph")
                    .size(14.0, 14.0)
                    .center()
                    .radius(7.0)
                    .fill(c("#5b1a1a"))
                    .sequence(Sequence::new(&SHAKE_BEATS).release())
                    .child(
                        text("\u{2717}".to_string())
                            .font(body(9.0, 700.0))
                            .color(c(RED)),
                    ),
            };
            let mut card = col()
                .key(key.clone())
                .w_full()
                .max_w(640.0)
                .radius(12.0)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER2))
                .px(12.0)
                .py(9.0)
                .motion(motion::SNAP)
                .transition(
                    Transition::offset(-6.0, 0.0)
                        .combined(Transition::opacity())
                        .springs(motion::pair::SNAP),
                )
                .enter_in_instant()
                .child(
                    row()
                        .w_full()
                        .gap(9.0)
                        .center_y()
                        .child(glyph)
                        .child(
                            text(label.clone())
                                .font(body(12.5, 500.0))
                                .color(c(TEXT2))
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(
                            text(if expanded { "\u{2304}" } else { "\u{2303}" }.to_string())
                                .font(body(13.0, 400.0))
                                .color(c(MUTED)),
                        ),
                );
            if let Some(g) = guardian {
                card = card.child(
                    text(g.clone())
                        .key(format!("guardian/{call}"))
                        .mt(6.0)
                        .font(body(11.5, 500.0))
                        .color(c(AMBER))
                        .transition(
                            Transition::offset(0.0, 4.0)
                                .combined(Transition::opacity())
                                .springs(motion::pair::SNAP),
                        )
                        .enter_in_instant(),
                );
            }
            if expanded && !output.is_empty() {
                card = card.child(
                    text(output.clone())
                        .mt(7.0)
                        .font(body(11.5, 400.0).mono())
                        .color(c(TEXT3))
                        .w_full(),
                );
            }
            let toggle = key.clone();
            let card = card.on_press(move |st: &mut State| {
                if !st.expanded.remove(&toggle) {
                    st.expanded.insert(toggle.clone());
                }
            });
            row()
                .key(format!("trow/{call}"))
                .w_full()
                .justify_start()
                .child(card)
        }
        Item::Notice {
            key,
            kind,
            title,
            detail,
        } => {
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
                                .font(body(12.0, 500.0))
                                .color(c(TEXT2))
                                .truncate(),
                        ),
                );
            if expanded && !detail.is_empty() {
                col_el = col_el.child(
                    rich_text(detail, c(TEXT3), body(12.0, 400.0))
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

fn approval_view(ses: &Session, a: &Approval, idx: usize) -> El {
    let sid = ses.id.clone();
    let aid = a.id.clone();
    let mut lines = a.summary.splitn(2, '\n');
    let title = lines.next().unwrap_or(a.tool.as_str()).to_string();
    let subtitle = lines.next().unwrap_or("").to_string();
    let primary_label = a.primary.clone().unwrap_or_else(|| "Approve once".into());
    let secondary_label = a.secondary.clone();
    let mut buttons = row().key("approval-buttons").gap(10.0).mt(16.0);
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
        let (sid2, aid2) = (sid.clone(), aid.clone());
        buttons = buttons.child(pill_button(
            "approval-session".into(),
            "For session".into(),
            false,
            move |st: &mut State| {
                approve(st, &aid2, "approve_for_session", &sid2);
            },
        ));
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
                .font(body(11.0, 600.0))
                .color(c("#8a8a8a")),
        )
        .child(
            text(title)
                .mt(6.0)
                .font(body(16.5, 600.0))
                .color(c("#ffffff")),
        );
    if !subtitle.is_empty() {
        card = card.child(
            text(subtitle)
                .mt(3.0)
                .font(body(13.5, 400.0))
                .color(c("#9a9a9a")),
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
                .font(body(11.0, 600.0))
                .color(c(AMBER)),
        )
        .child(
            text(format!("{} — vault it", sec.name))
                .mt(6.0)
                .font(body(16.0, 600.0))
                .color(c("#ffffff")),
        )
        .child(
            text(sec.description.clone())
                .mt(3.0)
                .font(body(13.0, 400.0))
                .color(c(TEXT2)),
        )
        .child(row().mt(10.0).child(field))
        .child(
            text(hosts_note)
                .mt(6.0)
                .font(body(11.5, 400.0))
                .color(c(TEXT3)),
        )
        .child(row().gap(10.0).mt(14.0).child(submit).child(decline))
}

fn bot_tile(s: &State, bot: &Bot, idx: usize) -> El {
    let selected = s.display_bot() == bot.id && matches!(s.sel, Sel::Session(_));
    let id = bot.id.clone();
    let mut tile = el()
        .key(format!("tile/{}", bot.id))
        .role("button")
        .label(prettify(&bot.id))
        .grow(1.0)
        .h(72.0)
        .center()
        .radius(18.0)
        .hover_fill(c("#161616"))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .on_press(move |st: &mut State| open_bot(st, &id));
    if selected {
        tile = tile.child(
            el().key("tile-sel-bg")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(18.0)
                .fill(c(SURFACE2))
                .border(1.0, c("#2f2f2f"))
                .matched("tile-selection")
                .matched_motion(motion::MORPH),
        );
    }
    tile.child(avatar(bot, 44.0, idx, bot.status == "running"))
}

fn bot_row(s: &State, bot: &Bot, idx: usize) -> El {
    let selected = s.display_bot() == bot.id && matches!(s.sel, Sel::Session(_));
    let id = bot.id.clone();
    let mut row_el = el()
        .key(format!("botrow/{}", bot.id))
        .role("button")
        .label(prettify(&bot.id))
        .w_full()
        .h(58.0)
        .px(10.0)
        .radius(12.0)
        .center_y()
        .hover_fill(c("#161616"))
        .press_scale(0.99)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_delay(idx as f32 * 0.04)
        .on_press(move |st: &mut State| open_bot(st, &id));
    if selected {
        row_el = row_el.child(
            el().key("row-sel-bg")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(12.0)
                .fill(c("#1c1c1c"))
                .matched("row-selection")
                .matched_motion(motion::MORPH),
        );
    }
    row_el
        .child(avatar(bot, 38.0, idx, bot.status == "running"))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .ml(10.0)
                .child(
                    text(prettify(&bot.id))
                        .key("bot-name")
                        .font(body(14.0, 600.0))
                        .color(c(TEXT))
                        .truncate(),
                )
                .child(
                    text(bot.preview.clone())
                        .key("bot-preview")
                        .font(body(12.5, 400.0))
                        .color(c(TEXT3))
                        .truncate(),
                ),
        )
        .child(status_dot(&bot.status))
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
        .child(
            text(label.to_string())
                .font(body(12.0, 600.0))
                .color(if accent { c("#111111") } else { c(TEXT) }),
        )
}

fn nav_row(s: &State, key: &str, page: Page, label: &str) -> El {
    let active = s.page == page;
    let mut r = el()
        .key(format!("nav/{key}"))
        .role("button")
        .label(label.to_string())
        .w_full()
        .h(34.0)
        .px(10.0)
        .radius(10.0)
        .center_y()
        .hover_fill(c("#161616"))
        .press_scale(0.99)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .on_press(move |st: &mut State| {
            st.page = page;
        });
    if active {
        r = r.child(
            el().key("nav-sel-bg")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(10.0)
                .fill(c("#1c1c1c"))
                .matched("nav-selection")
                .matched_motion(motion::MORPH),
        );
    }
    r.child(
        el().key("nav-dot")
            .size(7.0, 7.0)
            .radius(3.5)
            .fill(if active {
                c(ACCENTS[0].0)
            } else {
                c("#3a3a3a")
            })
            .motion(motion::SNAP),
    )
    .child(
        text(label.to_string())
            .ml(9.0)
            .font(body(13.0, if active { 600.0 } else { 500.0 }))
            .color(if active { c(TEXT) } else { c(TEXT2) }),
    )
}

fn nav_section(s: &State) -> El {
    let label = |t: &str| {
        text(t.to_string())
            .font(body(11.0, 600.0))
            .color(c(MUTED))
            .ml(10.0)
            .mb(4.0)
    };
    col()
        .key("nav")
        .w_full()
        .mt(16.0)
        .gap(2.0)
        .child(label("Library"))
        .child(nav_row(s, "memory", Page::Memory, "Memory"))
        .child(nav_row(s, "skills", Page::Skills, "Skills"))
        .child(nav_row(s, "mcp", Page::Mcp, "MCP Servers"))
        .child(
            text("Workspace".to_string())
                .font(body(11.0, 600.0))
                .color(c(MUTED))
                .ml(10.0)
                .mt(12.0)
                .mb(4.0),
        )
        .child(nav_row(s, "jobs", Page::Jobs, "Jobs & Runs"))
        .child(nav_row(s, "secrets", Page::Secrets, "Secrets"))
}

fn page_view(s: &State) -> El {
    match s.page {
        Page::Memory => library::memory_view(s),
        Page::Skills => library::skills_view(s),
        Page::Mcp => mcp_page::view(s),
        Page::Jobs => jobs_page::view(s),
        Page::Secrets => secrets_page::view(s),
        Page::Settings => settings_page::view(s),
        Page::Chat => el().key("page-chat-empty"),
    }
}

/// Root for `--scene variant-*` exploration scenes: the variant file owns
/// the whole root element. Unset (every normal launch) `view` is unchanged.
fn variant_root(s: &State) -> Option<El> {
    match s.variant {
        Some(Variant::Messages(which)) => Some(variant_messages::variant_messages(s, which)),
        Some(Variant::Sidebar(which)) => Some(variant_sidebar::variant_sidebar(s, which)),
        Some(Variant::Memory(which)) => Some(variant_memory::variant_memory(s, which)),
        Some(Variant::Settings(which)) => Some(variant_settings::variant_settings(s, which)),
        None => None,
    }
}

fn view(s: &State, _cx: &mut Cx<State>) -> El {
    if let Some(root) = variant_root(s) {
        return root;
    }
    let q = s.search.text.trim().to_lowercase();
    let visible: Vec<&Bot> = s
        .bots
        .iter()
        .filter(|b| q.is_empty() || b.id.contains(&q))
        .collect();
    let tiles: Vec<&Bot> = visible.iter().take(3).cloned().collect();
    let rows: Vec<&Bot> = visible.iter().skip(3).cloned().collect();
    let chats: Vec<&Session> = s
        .sessions
        .iter()
        .filter(|x| x.kind.as_deref() == Some("chat"))
        .filter(|x| q.is_empty() || x.title.as_deref().unwrap_or("").to_lowercase().contains(&q))
        .collect();

    // ---- sidebar
    let mut side = col()
        .key("sidebar")
        .w(260.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .pt(14.0)
        .px(14.0)
        .pb(10.0)
        .gap(0.0);
    // Space for the native macOS traffic lights (full-size content chrome).
    side = side.child(el().key("traffic-space").h(26.0).w_full());
    let search_btn = icon_circle(
        "search-btn",
        "\u{2315}",
        "Search bots and chats",
        36.0,
        |st: &mut State| {
            st.search_open = !st.search_open;
            if !st.search_open {
                st.search.clear();
            }
        },
    );
    let new_btn = icon_circle("new-chat-btn", "+", "New chat", 36.0, |st: &mut State| {
        new_chat(st)
    });
    side = side.child(
        row()
            .key("sidebar-top")
            .w_full()
            .justify_end()
            .gap(8.0)
            .center_y()
            .child(search_btn)
            .child(new_btn),
    );
    if s.search_open {
        let field = text_input(&s.search, body(13.0, 400.0))
            .key("search-input")
            .label("Search")
            .placeholder("Search bots / chats", c(TEXT3))
            .color(c(TEXT))
            .align_y(Align::Center)
            .grow(1.0)
            .h(34.0)
            .px(10.0)
            .radius(17.0)
            .fill(c("#1a1a1a"))
            .border(1.0, c(BORDER2))
            .motion(motion::SNAP)
            .on_edit(|st: &mut State| &mut st.search);
        side = side.child(
            row()
                .key("search-row")
                .mt(10.0)
                .transition(
                    Transition::offset(0.0, -4.0)
                        .combined(Transition::opacity())
                        .springs(motion::pair::SNAP),
                )
                .enter_in_instant()
                .child(field),
        );
    }
    side = side.child(
        row()
            .key("wots-head")
            .w_full()
            .mt(10.0)
            .h(26.0)
            .center_y()
            .child(
                text("Wots".to_string())
                    .font(body(11.0, 600.0))
                    .color(c(MUTED))
                    .ml(6.0),
            )
            .child(el().key("wots-head-grow").grow(1.0))
            .child(icon_circle(
                "new-wot-btn",
                "+",
                "New wot",
                24.0,
                |st: &mut State| {
                    wot_admin::open_new(st);
                },
            )),
    );
    if !tiles.is_empty() {
        let mut trow = row().key("tiles").w_full().gap(8.0).mt(14.0);
        for (i, b) in tiles.iter().enumerate() {
            trow = trow.child(bot_tile(s, b, i));
        }
        side = side.child(trow);
    }
    let mut list = col().key("bot-list").w_full().mt(12.0).gap(2.0);
    for (i, b) in rows.iter().enumerate() {
        list = list.child(bot_row(s, b, i + 3));
    }
    side = side.child(list);
    if !chats.is_empty() {
        let mut chats_col = col().key("chats").w_full().mt(14.0).gap(2.0).child(
            text("Chats".to_string())
                .font(body(11.0, 600.0))
                .color(c(MUTED))
                .ml(10.0)
                .mb(4.0),
        );
        for chat in &chats {
            let cid = chat.id.clone();
            let title = chat.title.clone().unwrap_or_else(|| "New chat".into());
            let tag = format!("@{}", chat.bot);
            let sid_del = cid.clone();
            let mut r = el()
                .key(format!("chat/{}", chat.id))
                .role("button")
                .label(title.clone())
                .w_full()
                .h(34.0)
                .px(10.0)
                .radius(10.0)
                .center_y()
                .hover_fill(c("#161616"))
                .press_scale(0.99)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .transition(enter_snap())
                .on_press(move |st: &mut State| {
                    st.sel = Sel::Session(cid.clone());
                    st.page = Page::Chat;
                    st.selected_bot = st.session(&cid).map(|x| x.bot.clone()).unwrap_or_default();
                })
                .child(status_dot(&chat.status))
                .child(
                    text(title)
                        .ml(8.0)
                        .font(body(13.0, 500.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(text(tag).font(body(11.5, 400.0)).color(c(MENTION)));
            let del = el()
                .key(format!("chat-del/{}", chat.id))
                .role("button")
                .label("Delete chat")
                .size(22.0, 22.0)
                .center()
                .radius(11.0)
                .ml(6.0)
                .hover_fill(c("#3a2a2a"))
                .press_scale(0.9)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .on_press(move |st: &mut State| delete_chat(st, &sid_del))
                .child(
                    text("\u{2715}".to_string())
                        .font(body(10.0, 500.0))
                        .color(c(TEXT3)),
                );
            r = r.child(del);
            chats_col = chats_col.child(r);
        }
        side = side.child(chats_col);
    }
    side = side.child(nav_section(s));
    side = side.child(el().key("side-grow").grow(1.0));
    side = side.child(nav_row(s, "settings", Page::Settings, "Settings"));
    // User row (identity from the environment; the demo seed keeps the screenshot's).
    let user_name = if s.demo {
        "Armand Segall".to_string()
    } else {
        std::env::var("USER")
            .ok()
            .filter(|x| !x.is_empty())
            .unwrap_or_else(|| "wot user".into())
    };
    let initials: String = if s.demo {
        "AS".into()
    } else {
        user_name
            .split([' ', '_', '-'])
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase()
    };
    let initial_str = if initials.is_empty() {
        "W".into()
    } else {
        initials
    };
    let user_row = row()
        .key("user-row")
        .w_full()
        .pt(10.0)
        .center_y()
        .child(
            el().key("user-avatar")
                .size(32.0, 32.0)
                .radius(16.0)
                .fill(c("#3a3a3c"))
                .center()
                .child(
                    text(initial_str)
                        .font(body(11.0, 700.0))
                        .color(c("#d1d1d6")),
                ),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .ml(10.0)
                .child(
                    text(user_name)
                        .font(body(13.5, 500.0))
                        .color(c(TEXT))
                        .truncate(),
                )
                .child(
                    text(s.conn_label.clone())
                        .font(body(11.0, 400.0))
                        .color(c(MUTED))
                        .truncate(),
                ),
        );
    side = side.child(user_row);

    // ---- main
    let bot_id = s.display_bot();
    let bot = s.bot(&bot_id);
    let bot_name = bot
        .map(|b| prettify(&b.id))
        .unwrap_or_else(|| prettify(&bot_id));
    let accent_hex = bot
        .map(|b| ACCENTS[b.accent % ACCENTS.len()].0)
        .unwrap_or(ACCENTS[0].0);
    let ses = s.cur();
    let pill_label = if s.page == Page::Chat {
        bot_name.clone()
    } else {
        s.page.title().to_string()
    };

    let head_pill = row()
        .key(format!("head-pill/{pill_label}"))
        .h(32.0)
        .px(14.0)
        .gap(8.0)
        .center()
        .radius(16.0)
        .fill(c("#1a1a1a"))
        .border(1.0, c("#2c2c2c"))
        .transition(
            Transition::scale(0.94)
                .combined(Transition::opacity())
                .springs(motion::pair::MORPH),
        )
        .enter_in_instant()
        .child(
            el().key("head-dot")
                .size(8.0, 8.0)
                .radius(4.0)
                .fill(c(accent_hex))
                .shadow(0.0, 4.0, c(accent_hex)),
        )
        .child(
            text(pill_label.clone())
                .font(body(13.0, 600.0))
                .color(c(TEXT)),
        );

    // Web-UI parity header buttons (only inside a wot conversation).
    let mut left_head = row().key("head-left").grow(1.0).gap(8.0).center_y();
    if s.page == Page::Chat {
        if let Some(x) = ses {
            let persona_bot = x.bot.clone();
            left_head = left_head
                .child(mini_pill(
                    "header-memory",
                    "Memory",
                    false,
                    |st: &mut State| {
                        st.page = Page::Memory;
                    },
                ))
                .child(mini_pill(
                    "header-skills",
                    "Skills",
                    false,
                    |st: &mut State| {
                        st.page = Page::Skills;
                    },
                ))
                .child(mini_pill("header-mcp", "MCP", false, |st: &mut State| {
                    st.page = Page::Mcp;
                }))
                .child(mini_pill(
                    "header-persona",
                    "Persona",
                    false,
                    move |st: &mut State| {
                        wot_admin::open_edit(st, &persona_bot);
                    },
                ));
        }
    }

    let mut right_head = row().key("head-right").gap(8.0).center_y();
    if s.page == Page::Chat {
        if let Some(x) = ses {
            if x.status == "running" {
                let sid = x.id.clone();
                right_head = right_head.child(pill_button(
                    "stop-btn".into(),
                    "Stop".into(),
                    false,
                    move |st: &mut State| {
                        if st.demo {
                            if let Some(ss) = st.session_mut(&sid) {
                                ss.status = "idle".into();
                                ss.streaming_turn = None;
                            }
                            st.demo_reply = None;
                        } else {
                            let _ = send_op(
                                st,
                                serde_json::json!({ "type": "cancel", "session": sid }),
                            );
                        }
                    },
                ));
            }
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
        }
    }
    let share_target = ses
        .and_then(|x| x.title.clone())
        .unwrap_or_else(|| bot_name.clone());
    if s.page == Page::Chat {
        right_head = right_head.child(
            el().key("share-btn")
                .role("button")
                .label("Share")
                .h(32.0)
                .px(16.0)
                .center()
                .radius(16.0)
                .fill(c(SURFACE))
                .border(1.0, c("#333333"))
                .hover_fill(c("#222222"))
                .press_scale(0.96)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .on_press(move |_st: &mut State, tx: &mut Tx| {
                    tx.copy(share_target.clone());
                })
                .child(
                    text("Share".to_string())
                        .font(body(13.0, 500.0))
                        .color(c(TEXT)),
                ),
        );
    }

    let header = row()
        .key("header")
        .w_full()
        .h(56.0)
        .px(18.0)
        .center_y()
        .window_drag()
        .child(left_head)
        .child(head_pill)
        .child(
            row()
                .key("head-right-wrap")
                .grow(1.0)
                .justify_end()
                .child(right_head),
        );

    let mut main = col()
        .key("main")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(c(APP_BG));

    // Draft bot switcher (UI contract: the wot is chosen for the *next* chat only).
    if s.page == Page::Chat && matches!(s.sel, Sel::Draft) {
        let mut chips = row()
            .key("draft-chips")
            .w_full()
            .px(24.0)
            .pt(2.0)
            .pb(4.0)
            .gap(8.0)
            .center_y();
        for b in &s.bots {
            let bid = b.id.clone();
            let active = s.draft_bot == b.id;
            let mut chip = el()
                .key(format!("draft-chip/{}", b.id))
                .role("button")
                .label(prettify(&b.id))
                .h(30.0)
                .px(12.0)
                .gap(7.0)
                .center()
                .radius(15.0)
                .border(1.0, if active { c("#f5f5f5") } else { c(BORDER2) })
                .fill(if active { c("#f5f5f5") } else { c("#171717") })
                .press_scale(0.96)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    st.draft_bot = bid.clone();
                    st.selected_bot = bid.clone();
                })
                .child(
                    el().size(7.0, 7.0)
                        .radius(3.5)
                        .fill(c(ACCENTS[b.accent % ACCENTS.len()].0)),
                )
                .child(
                    text(prettify(&b.id))
                        .font(body(12.5, 600.0))
                        .color(if active { c("#111111") } else { c(TEXT) }),
                );
            if active {
                chip = chip.child(
                    el().key("chip-sel-bg")
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .radius(15.0)
                        .matched("draft-chip-selection")
                        .matched_motion(motion::MORPH)
                        .opacity(0.0),
                );
            }
            chips = chips.child(chip);
        }
        let db = s.default_bot();
        if s.draft_bot != db {
            let target = s.draft_bot.clone();
            chips = chips.child(
                el().key("make-default-btn")
                    .role("button")
                    .label("Make default")
                    .h(30.0)
                    .px(12.0)
                    .center()
                    .radius(15.0)
                    .press_scale(0.96)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .on_press(move |st: &mut State| {
                        if st.demo {
                            for b in st.bots.iter_mut() {
                                b.is_default = b.id == target;
                            }
                        } else {
                            let _ = send_op(
                                st,
                                serde_json::json!({ "type": "set_default_bot", "bot": target }),
                            );
                        }
                    })
                    .child(
                        text("Make default".to_string())
                            .font(body(12.5, 500.0))
                            .color(c(MENTION)),
                    ),
            );
        }
        main = main.child(chips);
    }

    // ---- stream
    let mut stream_inner = col()
        .key("stream-inner")
        .w_full()
        .px(24.0)
        .pt(4.0)
        .pb(16.0)
        .gap(10.0)
        .motion(motion::REFLOW);
    if let Some(x) = ses {
        for (i, item) in x.items.iter().enumerate() {
            stream_inner = stream_inner.child(message_view(s, x, item, i));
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
            let running_tool = x.items.iter().rev().find_map(|it| match it {
                Item::Tool {
                    ok: None, label, ..
                } => Some(label.clone()),
                _ => None,
            });
            let verb: String = if ses.map(|y| y.streaming_turn.is_some()).unwrap_or(false) {
                "Writing".into()
            } else if let Some(label) = running_tool {
                format!(
                    "Running {}",
                    label.split_whitespace().next().unwrap_or("tool")
                )
            } else {
                "Exploring".into()
            };
            stream_inner = stream_inner.child(thinking_row(&verb, accent_hex));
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
                                .font(body(12.5, 500.0))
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
    } else {
        // Draft landing: quiet empty state with a face.
        stream_inner = stream_inner.child(el().key("draft-hero").h(40.0)).child(
            row().key("draft-hero-row").w_full().center().child(
                text(format!("Message {bot_name} to start a new chat"))
                    .font(body(15.0, 500.0))
                    .color(c(TEXT3)),
            ),
        );
    }
    let stream = col()
        .key("messages")
        .w_full()
        .grow(1.0)
        .shrink()
        .scroll(ScrollSpec { stick_bottom: true })
        .scroll_edge_fade(16.0)
        .child(stream_inner);
    if s.page == Page::Chat {
        main = main.child(header).child(stream);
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
                    .child(page_view(s)),
            );
        main = main.child(header).child(page_col);
    }

    // ---- queue + error (above composer)
    if s.page == Page::Chat {
        if let Some(x) = ses {
            if !x.queue.is_empty() {
                let mut qcol = col().key("queue").w_full().px(24.0).gap(6.0).pb(6.0);
                for (i, q) in x.queue.iter().enumerate() {
                    let (qid, sid) = (q.id.clone(), x.id.clone());
                    let (qid2, sid2) = (q.id.clone(), x.id.clone());
                    qcol = qcol.child(
                    row().key(format!("queue/{}", q.id)).w_full().gap(8.0).center_y()
                        .transition(enter_snap())
                        .enter_delay(i as f32 * 0.05)
                        .enter_in_instant()
                        .child(text(q.text.clone()).font(body(12.5, 400.0)).color(c(TEXT3)).grow(1.0).shrink().min_w(0.0).truncate())
                        .child(pill_button(format!("queue-now/{}", q.id), "Send now".into(), false, move |st: &mut State| {
                            if !st.demo {
                                let _ = send_op(st, serde_json::json!({ "type": "send_queued_now", "session": sid, "id": qid }));
                            }
                        }))
                        .child(pill_button(format!("queue-del/{}", q.id), "Remove".into(), false, move |st: &mut State| {
                            if st.demo {
                                if let Some(ss) = st.session_mut(&sid2) {
                                    ss.queue.retain(|y| y.id != qid2);
                                }
                            } else {
                                let _ = send_op(st, serde_json::json!({ "type": "remove_queued", "session": sid2, "id": qid2 }));
                            }
                        })),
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
                    .font(body(11.5, 400.0))
                    .color(c(RED))
                    .truncate(),
            ),
        );
    }

    // ---- composer
    let has_text = !s.draft.text.trim().is_empty();
    let placeholder = format!("Message {bot_name}");
    let field = text_input(&s.draft, body(15.0, 400.0))
        .key("composer")
        .label(placeholder.clone())
        .placeholder(placeholder, c("#737373"))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .h(44.0)
        .px(6.0)
        .on_edit(|st: &mut State| &mut st.draft)
        .on_submit(send_current);
    let plus = icon_circle("composer-plus", "+", "New chat", 40.0, |st: &mut State| {
        new_chat(st)
    });
    let send_side = if has_text {
        el().key("composer-send")
            .role("button")
            .label("Send")
            .size(44.0, 44.0)
            .center()
            .radius(22.0)
            .fill(c("#f5f5f5"))
            .press_scale(0.92)
            .token_press_motion(motion::INSTANT, motion::POP)
            .transition(
                Transition::scale(0.8)
                    .combined(Transition::opacity())
                    .springs(motion::pair::POP),
            )
            .enter_in_instant()
            .on_press(|st: &mut State, tx: &mut Tx| send_current(st, tx))
            .child(
                text("\u{2191}".to_string())
                    .font(body(18.0, 700.0))
                    .color(c("#111111")),
            )
    } else {
        el().key("composer-mic")
            .role("button")
            .label("Voice input (soon)")
            .size(44.0, 44.0)
            .center()
            .radius(22.0)
            .fill(c("#f5f5f5"))
            .press_scale(0.94)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .transition(
                Transition::scale(0.8)
                    .combined(Transition::opacity())
                    .springs(motion::pair::POP),
            )
            .enter_in_instant()
            .child(
                text("\u{25CF}".to_string())
                    .font(body(13.0, 700.0))
                    .color(c("#111111")),
            )
    };
    let composer = row()
        .key("composer-bar")
        .w_full()
        .h(56.0)
        .px(6.0)
        .gap(6.0)
        .center_y()
        .radius(28.0)
        .fill(c("#1c1c1c"))
        .border(1.0, if has_text { c("#3f3f46") } else { c(BORDER2) })
        .motion(motion::SETTLE)
        .shadow(0.0, if has_text { 12.0 } else { 0.0 }, c("#2dd4bf22"))
        .child(plus)
        .child(field)
        .child(send_side);
    if s.page == Page::Chat {
        main = main.child(
            col()
                .key("composer-zone")
                .w_full()
                .px(24.0)
                .pb(20.0)
                .pt(8.0)
                .child(composer),
        );
    }

    // Root: sidebar | divider | main (+ wot-admin modal overlay when open).
    let mut root = row()
        .key("root")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(side)
        .child(el().key("divider").w(1.0).h_full().fill(c(BORDER)))
        .child(main);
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
            ("paused", |s: &mut State| {
                if let Some(x) = s.cur_mut() {
                    x.approvals.clear();
                    x.status = "paused".into();
                    x.paused_reason = Some("stuck detector: 4 identical tool calls".into());
                }
            }),
            ("settings", |s: &mut State| s.page = Page::Settings),
            ("memory", |s: &mut State| s.page = Page::Memory),
            ("skills", |s: &mut State| s.page = Page::Skills),
            ("mcp", |s: &mut State| s.page = Page::Mcp),
            ("jobs", |s: &mut State| s.page = Page::Jobs),
            ("secrets", |s: &mut State| s.page = Page::Secrets),
            ("persona", |s: &mut State| {
                wot_admin::open_edit(s, "launch-bot")
            }),
            ("variant-messages-a", |s: &mut State| {
                s.variant = Some(Variant::Messages(1))
            }),
            ("variant-messages-b", |s: &mut State| {
                s.variant = Some(Variant::Messages(2))
            }),
            ("variant-messages-c", |s: &mut State| {
                s.variant = Some(Variant::Messages(3))
            }),
            ("variant-sidebar-a", |s: &mut State| {
                s.variant = Some(Variant::Sidebar(1))
            }),
            ("variant-sidebar-b", |s: &mut State| {
                s.variant = Some(Variant::Sidebar(2))
            }),
            ("variant-memory-a", |s: &mut State| {
                s.variant = Some(Variant::Memory(1))
            }),
            ("variant-memory-b", |s: &mut State| {
                s.variant = Some(Variant::Memory(2))
            }),
            ("variant-settings-a", |s: &mut State| {
                s.variant = Some(Variant::Settings(1))
            }),
            ("variant-settings-b", |s: &mut State| {
                s.variant = Some(Variant::Settings(2))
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
        let (x, y) = r.find("tile/data-bot").expect("data tile");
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
}
