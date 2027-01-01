//! The right side panel: a rounded surface beside the chat with tabs for what belongs to the
//! open conversation (changes, files, media, context, terminal, local servers) and the routines.
//!
//! With no tab selected it shows the launcher. Data is fetched for the tab on screen only, when
//! it is opened and when a turn or step ends, never on a timer (see [`sync`]).

use super::*;
use rune::{Chord, KeyPlatform};

/// Width of a new panel, and the narrowest it gets.
const DEFAULT_W: f32 = 380.0;
pub(crate) const MIN_W: f32 = 300.0;
/// What a page (Jobs) needs beside the docked routines.
const MIN_PAGE_W: f32 = 520.0;
pub(crate) const PAD: f32 = 16.0;

// ---------------------------------------------------------------- tabs

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tab {
    Review,
    Browser,
    Terminal,
    File,
    Media,
    Context,
    Routines,
}

struct TabDef {
    tab: Tab,
    /// Saved name and element key.
    slug: &'static str,
    label: &'static str,
    /// The launcher's wording, when it says more than the tab.
    launch: &'static str,
    icon: icons::Icon,
    /// The letter of its shortcut (see [`chord`]).
    key: Option<char>,
}

const fn def(
    tab: Tab,
    slug: &'static str,
    label: &'static str,
    launch: &'static str,
    icon: icons::Icon,
    key: Option<char>,
) -> TabDef {
    TabDef {
        tab,
        slug,
        label,
        launch,
        icon,
        key,
    }
}

static TABS: [TabDef; 7] = [
    def(
        Tab::Review,
        "review",
        "Review",
        "Review",
        icons::Icon::Diff,
        Some('r'),
    ),
    def(
        Tab::Browser,
        "browser",
        "Browser",
        "Browser",
        icons::Icon::Globe,
        Some('b'),
    ),
    def(
        Tab::Terminal,
        "terminal",
        "Terminal",
        "Terminal",
        icons::Icon::Terminal,
        Some('t'),
    ),
    def(
        Tab::File,
        "file",
        "Files",
        "Open file",
        icons::Icon::Folder,
        Some('p'),
    ),
    def(
        Tab::Media,
        "media",
        "Media",
        "Media",
        icons::Icon::Image,
        Some('m'),
    ),
    def(
        Tab::Context,
        "context",
        "Context",
        "Context",
        icons::Icon::Layers,
        Some('k'),
    ),
    def(
        Tab::Routines,
        "routines",
        "Routines",
        "Routines",
        icons::Icon::Clock,
        None,
    ),
];

fn tab_def(tab: Tab) -> &'static TabDef {
    TABS.iter().find(|d| d.tab == tab).unwrap_or(&TABS[0])
}

/// ⌃⌘ + letter on macOS, where neither the system nor a text field uses it with these letters.
/// Ctrl+Shift + letter elsewhere: Ctrl+Alt is AltGr on Windows and opens a terminal on most
/// Linux desktops. Ctrl+Shift+C stays free for copying in the terminal, so Context is K.
fn chord(key: char, platform: KeyPlatform) -> Chord {
    let second = match platform {
        KeyPlatform::Mac => rune::ChordMod::Primary,
        _ => rune::ChordMod::Shift,
    };
    Chord::new(rune::ChordKey::Char(key))
        .with(rune::ChordMod::Ctrl)
        .with(second)
}

// ---------------------------------------------------------------- state

/// Whose directory the panel looks into (`WorkTarget` on the wire).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    /// A Work workspace. Only the Work section knows them; see [`target`].
    #[allow(dead_code)]
    Workspace(String),
    Session(String),
}

impl Target {
    pub(crate) fn json(&self) -> serde_json::Value {
        let (kind, id) = match self {
            Target::Workspace(id) => ("workspace", id),
            Target::Session(id) => ("session", id),
        };
        serde_json::json!({ "type": kind, "id": id })
    }
}

/// One answer from the daemon: what it was asked for, and the data or why there is none.
/// Data stays on screen while a newer version of the same thing loads.
#[derive(Debug)]
pub(crate) struct Slot<T> {
    pub(crate) key: String,
    /// What it was asked at, and whether the daemon was connected then.
    rev: (u64, bool),
    req: Option<String>,
    pub data: Option<T>,
    pub error: Option<String>,
    /// Bumped with every answer, for cached rows.
    pub version: u64,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            key: String::new(),
            rev: (0, false),
            req: None,
            data: None,
            error: None,
            version: 0,
        }
    }
}

impl<T> Slot<T> {
    fn answers(&self, req: &str) -> bool {
        self.req.as_deref() == Some(req)
    }

    pub(crate) fn fill(&mut self, data: T) {
        self.req = None;
        self.error = None;
        self.data = Some(data);
        self.version += 1;
    }

    fn fail(&mut self, req: &str, why: &str) -> bool {
        if !self.answers(req) {
            return false;
        }
        self.req = None;
        self.data = None;
        self.error = Some(why.to_string());
        true
    }
}

pub(crate) struct SideState {
    pub open: bool,
    width: f32,
    pub tabs: Vec<Tab>,
    /// `None` shows the launcher.
    pub active: Option<Tab>,
    /// Model steps and turns that ended in the open conversation: what makes data stale.
    pub steps: u64,
    pub turns: u64,
    /// The conversation the view state below belongs to.
    seen: Option<Target>,
    pub context: Slot<context_view::Usage>,
    pub context_ui: context_view::Ui,
    pub review: Slot<review_view::Review>,
    /// Paths of collapsed files.
    pub folded: HashSet<String>,
    pub files: Slot<file_view::Files>,
    pub file: Slot<file_view::File>,
    pub query: TextEdit,
    pub file_sel: usize,
    /// The file on screen; `None` shows the search.
    pub opened: Option<(Target, String)>,
    pub media: Slot<Vec<attachments::Attachment>>,
    address: TextEdit,
    address_error: bool,
    servers: Vec<String>,
    /// Session, number of items, bytes of tool output and revision the list was found at.
    servers_for: (String, usize, usize, u64),
}

impl Default for SideState {
    fn default() -> Self {
        Self {
            open: false,
            width: DEFAULT_W,
            tabs: Vec::new(),
            active: None,
            steps: 0,
            turns: 0,
            seen: None,
            context: Slot::default(),
            context_ui: context_view::Ui::default(),
            review: Slot::default(),
            folded: HashSet::new(),
            files: Slot::default(),
            file: Slot::default(),
            query: TextEdit::new(""),
            file_sel: 0,
            opened: None,
            media: Slot::default(),
            address: TextEdit::new(""),
            address_error: false,
            servers: Vec::new(),
            servers_for: Default::default(),
        }
    }
}

/// The open conversation, if it exists yet.
pub(crate) fn session(s: &State) -> Option<String> {
    s.cur().map(|x| x.id.clone())
}

/// Whose files the panel shows. The daemon resolves a session to the folder it works in.
pub(crate) fn target(s: &State) -> Option<Target> {
    session(s).map(Target::Session)
}

/// The tab on screen. Beside a page only the routines stay: the rest belongs to the chat.
pub(crate) fn showing(s: &State) -> Option<Tab> {
    s.side
        .active
        .filter(|t| s.side.open && (shell::page(s).is_none() || *t == Tab::Routines))
}

fn shown(s: &State) -> bool {
    s.side.open && (shell::page(s).is_none() || s.side.active == Some(Tab::Routines))
}

/// Width on screen, or `None` while closed. `beside` is the room for the content, the section
/// panel and this panel; the section panel keeps its place as long as all three fit.
pub(crate) fn width(s: &State, beside: f32) -> Option<f32> {
    if !shown(s) {
        return None;
    }
    let room = beside - shell::INSET;
    let max = if shell::page(s).is_some() {
        room - MIN_PAGE_W
    } else {
        let with_panel = room - shell::MIN_MAIN_W - shell::PANEL_W - 1.0;
        if !s.shell.collapsed && with_panel >= MIN_W {
            with_panel
        } else {
            room - shell::MIN_MAIN_W
        }
    };
    Some(s.side.width.min(max).max(MIN_W))
}

// ---------------------------------------------------------------- saved state

fn to_json(side: &SideState) -> serde_json::Value {
    let slug = |t: &Tab| tab_def(*t).slug;
    serde_json::json!({
        "open": side.open,
        "width": side.width,
        "tabs": side.tabs.iter().map(slug).collect::<Vec<_>>(),
        "active": side.active.as_ref().map(slug),
    })
}

fn from_json(side: &mut SideState, v: &serde_json::Value) {
    let tab = |v: &serde_json::Value| {
        let slug = v.as_str()?;
        TABS.iter().find(|d| d.slug == slug).map(|d| d.tab)
    };
    side.open = get(v, "open").as_bool().unwrap_or(false);
    if let Some(w) = get(v, "width").as_f64() {
        side.width = (w as f32).clamp(MIN_W, 1200.0);
    }
    side.tabs.clear();
    for t in get(v, "tabs")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(tab)
    {
        if !side.tabs.contains(&t) {
            side.tabs.push(t);
        }
    }
    side.active = tab(get(v, "active")).filter(|t| side.tabs.contains(t));
}

pub(crate) fn load_at(side: &mut SideState, path: &std::path::Path) {
    if let Some(v) = read_desktop_map(path).get("side_panel") {
        from_json(side, v);
    }
}

fn save_at(side: &SideState, path: &std::path::Path) -> std::io::Result<()> {
    let mut map = read_desktop_map(path);
    map.insert("side_panel".to_string(), to_json(side));
    write_desktop_map(path, &map)
}

fn save(s: &State) {
    if cfg!(test) || rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some() {
        return;
    }
    let _ = save_at(&s.side, &desktop_config_path());
}

// ---------------------------------------------------------------- actions

pub(crate) fn open(s: &mut State) {
    s.side.open = true;
    if s.side.active == Some(Tab::Routines) {
        jobs_page::load_rail(s);
    }
    save(s);
}

pub(crate) fn close(s: &mut State) {
    s.side.open = false;
    jobs_page::reset_rail_selection(s);
    save(s);
}

pub(crate) fn open_tab(s: &mut State, tab: Tab) {
    if !s.side.tabs.contains(&tab) {
        s.side.tabs.push(tab);
    }
    s.side.active = Some(tab);
    open(s);
}

/// Close one tab and show its neighbour, or the launcher after the last one.
pub(crate) fn close_tab(s: &mut State, tab: Tab) {
    let Some(i) = s.side.tabs.iter().position(|t| *t == tab) else {
        return;
    };
    s.side.tabs.remove(i);
    if s.side.active == Some(tab) {
        s.side.active = s.side.tabs.get(i).or_else(|| s.side.tabs.last()).copied();
    }
    match tab {
        Tab::Routines => jobs_page::reset_rail_selection(s),
        Tab::File => file_view::reset(s),
        _ => {}
    }
    save(s);
}

/// Show one file, by its path relative to `target`.
pub(crate) fn open_file(s: &mut State, target: Target, path: &str) {
    s.side.opened = Some((target, path.to_string()));
    open_tab(s, Tab::File);
}

/// The panel's shortcuts. Pressing one again hides what it opened.
pub(crate) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if modal_overlay_open(s) {
        return false;
    }
    let Some(tab) = TABS
        .iter()
        .find(|d| {
            d.key
                .is_some_and(|k| chord(k, tx.key_platform()).matches_tx(ev, tx))
        })
        .map(|d| d.tab)
    else {
        return false;
    };
    if showing(s) == Some(tab) {
        close(s);
        s.draft.focused = true;
        tx.focus("composer", false);
    } else {
        open_tab(s, tab);
    }
    true
}

// ---------------------------------------------------------------- data

/// A live event: steps and turns ending in the open conversation make what is on screen stale.
pub(crate) fn on_delta(s: &mut State, msg: &serde_json::Value) {
    if session(s).as_deref() != get(msg, "session").as_str() {
        return;
    }
    match get(get(msg, "event"), "type").as_str().unwrap_or("") {
        "usage" | "compacted" | "shaken" => s.side.steps += 1,
        "turn_completed" | "turn_failed" | "paused" | "rewound" => {
            s.side.steps += 1;
            s.side.turns += 1;
        }
        _ => {}
    }
}

/// Ask for `key` unless it is already here at revision `rev`. While an answer is pending
/// nothing more is sent for the same key, so quick changes end in one more request, not in many.
pub(crate) fn load<T>(
    s: &mut State,
    slot: fn(&mut SideState) -> &mut Slot<T>,
    key: String,
    rev: u64,
    op: serde_json::Value,
) -> bool {
    // A new connection owes no answers to the old one's questions.
    let rev = (rev, s.connected);
    let at = slot(&mut s.side);
    let same = at.key == key;
    if same && (at.rev == rev || (at.req.is_some() && at.rev.1 == rev.1)) {
        return false;
    }
    let req = s.next_req();
    let at = slot(&mut s.side);
    if !same {
        at.data = None;
        at.key = key;
    }
    at.rev = rev;
    at.error = None;
    at.req = Some(req.clone());
    if !send_op_with_id(s, req.clone(), op) {
        slot(&mut s.side).fail(&req, "wotd is not reachable.");
    }
    true
}

/// Sample data for the offline demo, in place of a request.
pub(crate) fn seed<T>(slot: &mut Slot<T>, key: String, data: fn() -> T) -> bool {
    if slot.key == key {
        return false;
    }
    slot.key = key;
    slot.fill(data());
    true
}

/// Runs every poll: forget what belonged to another conversation, and fetch for the tab shown.
pub(crate) fn sync(s: &mut State) -> bool {
    let now = target(s);
    let moved = s.side.seen != now;
    if moved {
        // A file opened for the conversation that is being switched to stays open.
        if s.side.opened.as_ref().map(|(t, _)| t) != now.as_ref() {
            file_view::reset(s);
        }
        s.side.folded.clear();
        s.side.context_ui.selected = None;
        s.side.seen = now;
    }
    let loaded = match showing(s) {
        Some(Tab::Context) => context_view::load(s),
        Some(Tab::Review) => review_view::load(s),
        Some(Tab::File) => file_view::load(s),
        Some(Tab::Media) => media_view::load(s),
        Some(Tab::Browser) => find_servers(s),
        _ => false,
    };
    loaded || (moved && shown(s))
}

/// Answers to the panel's own requests. Returns whether the screen changed.
pub(crate) fn handle(s: &mut State, msg: &serde_json::Value) -> bool {
    let req = get_str(msg, "req_id");
    let side = &mut s.side;
    match get(msg, "type").as_str().unwrap_or("") {
        "context_usage" if side.context.answers(&req) => {
            side.context
                .fill(context_view::Usage::parse(get(msg, "usage")));
        }
        "work_changes" if side.review.answers(&req) => {
            side.review
                .fill(review_view::Review::parse(get(msg, "changes")));
            review_view::build_rows(s);
        }
        "work_files" if side.files.answers(&req) => {
            side.files.fill(file_view::Files::parse(msg));
            side.file_sel = 0;
        }
        "work_file" if side.file.answers(&req) => side.file.fill(file_view::File::parse(msg)),
        "media" if side.media.answers(&req) => {
            let list = serde_json::json!({ "attachments": get(msg, "media") });
            side.media.fill(attachments::parse(&list));
        }
        _ => return false,
    }
    true
}

/// A refused request of the panel is shown in its tab, not as a chat error.
pub(crate) fn failed(s: &mut State, req: &str, why: &str) -> bool {
    let side = &mut s.side;
    side.context.fail(req, why)
        || side.review.fail(req, why)
        || side.files.fail(req, why)
        || side.file.fail(req, why)
        || side.media.fail(req, why)
}

/// "Try again": everything counts as stale.
fn retry(s: &mut State) {
    s.side.steps += 1;
    s.side.turns += 1;
}

// ---------------------------------------------------------------- shared pieces

/// `942`, `4.7k`, `62k`, `1M`.
pub(crate) fn tokens(n: u64) -> String {
    let short = |v: f64, unit: &str| {
        if v < 9.95 {
            format!("{}{unit}", format!("{v:.1}").trim_end_matches(".0"))
        } else {
            format!("{v:.0}{unit}")
        }
    };
    match n {
        0..=999 => n.to_string(),
        1_000..=999_499 => short(n as f64 / 1e3, "k"),
        _ => short(n as f64 / 1e6, "M"),
    }
}

/// How full the context is, as a ring. `behind` is the colour it sits on.
pub(crate) fn ring(key: &str, share: f32, size: f32, behind: Color) -> El {
    let share = share.clamp(0.0, 1.0);
    let hole = size - 5.0;
    el().key(key.to_string())
        .size(size, size)
        .center()
        .shrink_by(0.0)
        .radius(size / 2.0)
        .conic_gradient(
            [0.5, 0.5],
            0.0,
            [
                (0.0, c(TEXT)),
                (share, c(TEXT)),
                (share, c(BORDER3)),
                (1.0, c(BORDER3)),
            ],
        )
        .child(
            el().key(format!("{key}-hole"))
                .size(hole, hole)
                .radius(hole / 2.0)
                .fill(behind),
        )
}

fn round_button(key: &str, label: &str, on: bool, icon: El) -> El {
    let el = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
        .size(32.0, 32.0)
        .center()
        .shrink_by(0.0)
        .radius(R_CONTROL)
        .hover_fill(c(SURFACE2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .preserve_focus_on_press(true)
        .child(icon);
    if on { el.fill(c(SURFACE2)) } else { el }
}

/// Small quiet button with words.
pub(crate) fn text_button(
    key: &str,
    label: &str,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .h(28.0)
        .px(10.0)
        .center()
        .shrink_by(0.0)
        .radius(R_CHIP)
        .hover_fill(c(SURFACE2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .on_press(on_press)
        .child(
            text(label.to_string())
                .font(body(13.0, 500.0))
                .color(c(TEXT2)),
        )
}

/// Centred words for a tab with nothing to show.
pub(crate) fn empty(key: &str, icon: icons::Icon, title: &str, hint: &str) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .grow(1.0)
        .center()
        .px(32.0)
        .pb(48.0)
        .gap(4.0)
        .child(icons::icon(&format!("{key}-icon"), icon, 22.0, c(TEXT3)).mb(8.0))
        .child(
            text(title.to_string())
                .font(body(14.0, 600.0))
                .color(c(TEXT))
                .wrap()
                .align(Align::Center),
        )
        .child(
            text(hint.to_string())
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .wrap()
                .align(Align::Center),
        )
}

/// The data of a tab, or what stands in for it while loading and after a failure.
#[allow(clippy::result_large_err)]
pub(crate) fn ready<T>(slot: &Slot<T>, tab: Tab) -> Result<&T, El> {
    let TabDef {
        slug: name, icon, ..
    } = tab_def(tab);
    if let Some(data) = &slot.data {
        return Ok(data);
    }
    if let Some(why) = &slot.error {
        return Err(empty(
            &format!("side-{name}-error"),
            *icon,
            "Couldn't load this",
            why,
        )
        .child(
            text_button("side-retry", "Try again", |st, _| retry(st))
                .mt(8.0)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2)),
        ));
    }
    let mut rows = col()
        .key(format!("side-{name}-loading"))
        .label("Loading")
        .w_full()
        .px(PAD)
        .py(PAD)
        .gap(12.0);
    for (i, w) in [0.45, 1.0, 0.8, 0.9, 0.6].into_iter().enumerate() {
        let mut bar = el()
            .key(format!("side-skeleton-{i}"))
            .w_frac(w)
            .h(14.0)
            .radius(7.0)
            .fill(c(SURFACE2));
        if ambient_animations() {
            bar = bar.looping(LoopSpec::opacity(1.6, i as f64 * 0.1, 0.55, 1.0).fps(30.0));
        }
        rows = rows.child(bar);
    }
    Err(rows)
}

/// A tab that needs a conversation while none has started.
pub(crate) fn no_chat(name: &str, icon: icons::Icon, title: &str) -> El {
    empty(
        &format!("side-{name}-empty"),
        icon,
        title,
        "Send the first message, then look again.",
    )
}

/// A field like the sidebar search.
pub(crate) fn field(edit: &TextEdit, key: &str, hint: &str) -> El {
    let (bw, bc) = if edit.focused {
        (1.5, TEXT)
    } else {
        (1.0, BORDER2)
    };
    text_input(edit, body(13.0, 400.0))
        .key(key.to_string())
        .label(hint.to_string())
        .placeholder(hint.to_string(), c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .w_full()
        .h(36.0)
        .shrink_by(0.0)
        .px(14.0)
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(bw, c(bc))
        .motion(motion::SNAP)
}

/// A vertical scroller filling the rest of the tab.
pub(crate) fn scroller(key: &str) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
}

// ---------------------------------------------------------------- header of the chat

/// `(used, share of the window)` from the running totals the chat already has.
fn usage(s: &State) -> Option<(u64, Option<f32>)> {
    let u = s.cur()?.usage.as_ref()?;
    let used = u.context_tokens.filter(|n| *n > 0)?;
    Some((used, u.window.and_then(|w| usage_progress(used, w))))
}

/// Context ring with the token count; opens the Context tab.
pub(crate) fn usage_button(s: &State) -> Option<El> {
    let (used, share) = usage(s)?;
    let label = match share {
        Some(share) => format!("Context {:.0}% full", share * 100.0),
        None => "Context".to_string(),
    };
    Some(
        row()
            .key("context-usage")
            .role("button")
            .label(label.clone())
            .help(label)
            .h(32.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .shrink_by(0.0)
            .radius(R_CONTROL)
            .hover_group()
            .hover_fill(c(SURFACE2))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .focus_ring(1.5, 2.0, c(TEXT))
            .preserve_focus_on_press(true)
            .on_press(|st: &mut State| open_tab(st, Tab::Context))
            .child(ring(
                "context-usage-ring",
                share.unwrap_or(0.0),
                16.0,
                c(SHELL_BG),
            ))
            .child(
                text(tokens(used))
                    .key("context-usage-count")
                    .font(body(13.0, 500.0).features("'tnum' 1"))
                    .color(c(TEXT2)),
            ),
    )
}

/// Shows or hides the panel: in the chat header while closed, in the panel's own while open.
pub(crate) fn toggle_button(s: &State) -> El {
    let on = s.side.open;
    let icon = if on {
        icons::Icon::PanelRightFilled
    } else {
        icons::Icon::PanelRight
    };
    round_button(
        "side-toggle",
        if on {
            "Hide side panel"
        } else {
            "Show side panel"
        },
        on,
        icons::icon("side-toggle-icon", icon, 17.0, c(TEXT2)),
    )
    .on_press(move |st: &mut State| if on { close(st) } else { open(st) })
}

// ---------------------------------------------------------------- panel

/// The Terminal tab: a shell in the chat's workspace, started on request.
fn terminal_tab(s: &State) -> El {
    let Some(t) = target(s) else {
        return no_chat("terminal", icons::Icon::Terminal, "No terminal yet");
    };
    let target = t.json();
    if let Some(id) = terminal_view::for_target(s, &target) {
        return terminal_view::view(s, &id, "side");
    }
    let open_target = target.clone();
    col()
        .key("side-terminal-empty")
        .w_full()
        .grow(1.0)
        .center()
        .px(32.0)
        .pb(48.0)
        .gap(6.0)
        .child(
            icons::icon(
                "side-terminal-empty-icon",
                icons::Icon::Terminal,
                22.0,
                c(TEXT3),
            )
            .mb(6.0),
        )
        .child(
            text("No terminal yet".to_string())
                .font(body(14.0, 600.0))
                .color(c(TEXT)),
        )
        .child(
            text("Open a shell in this chat's folder.".to_string())
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .wrap()
                .align(Align::Center),
        )
        .child(
            text_button("side-terminal-open", "Open terminal", move |st, _| {
                terminal_view::open_target(st, open_target.clone())
            })
            .mt(6.0),
        )
}

/// The gap beside the content, which is also the resize handle, and the panel.
pub(crate) fn view(s: &State, w: f32) -> [El; 2] {
    let handle = el()
        .key("side-resize")
        .label("Resize side panel")
        .w(shell::INSET)
        .h_full()
        .shrink_by(0.0)
        .center()
        .cursor(rune::Cursor::ResizeColumn)
        .hover_group()
        .on_drag(
            move |st: &mut State, d: &mut rune::Drag, _tx: &mut Tx| match d.phase {
                rune::Phase::Down => d.data = w,
                rune::Phase::Move => st.side.width = (d.data - d.dx).clamp(MIN_W, 1200.0),
                rune::Phase::Up => {
                    // What is on screen, not where the pointer went beyond the limits.
                    if d.dx != 0.0 {
                        st.side.width = w;
                        save(st);
                    }
                }
            },
        )
        .child(
            el().key("side-resize-grip")
                .size(3.0, 36.0)
                .radius(1.5)
                .fill(c(BORDER3))
                .group_opacity(0.0, 1.0),
        );
    let content = match s.side.active {
        Some(Tab::Review) => review_view::view(s),
        Some(Tab::Browser) => browser(s),
        Some(Tab::Terminal) => terminal_tab(s),
        Some(Tab::File) => file_view::view(s),
        Some(Tab::Media) => media_view::view(s, w),
        Some(Tab::Context) => context_view::view(s, w),
        Some(Tab::Routines) => jobs_page::rail_panel(s),
        None => launcher(),
    };
    let panel = col()
        .key("side-panel")
        .w(w)
        .h_full()
        .shrink_by(0.0)
        .fill(c(SHELL_BG))
        .border(1.0, c(BORDER))
        .radius(shell::SURFACE_RADIUS)
        .clip_rounded(shell::SURFACE_RADIUS)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .child(header(s, w))
        .child(hairline_el("side-header-line", BORDER).shrink_by(0.0))
        .child(
            col()
                // Per tab, so each keeps its own scroll positions and fields.
                .key(format!(
                    "side-body/{}",
                    s.side.active.map_or("launcher", |t| tab_def(t).slug)
                ))
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .child(content),
        );
    [handle, panel]
}

/// Rough width of a tab that shows its name.
fn tab_w(d: &TabDef) -> f32 {
    62.0 + d.label.len() as f32 * 7.6 * theme::text_scale()
}

/// An icon with its close button, and an icon alone, with the gap after it.
const CLOSABLE_W: f32 = 62.0;
const ICON_W: f32 = 37.0;

/// How the tabs share `room`: whether the others and the selected one show their names, and the
/// padding around the icon of a tab without one.
fn tab_fit(tabs: &[Tab], active: Option<Tab>, room: f32) -> (bool, bool, f32) {
    let all: f32 = tabs.iter().map(|t| tab_w(tab_def(*t)) + 4.0).sum();
    if all <= room {
        return (true, true, 9.0);
    }
    let others = tabs.iter().filter(|t| Some(**t) != active).count() as f32;
    let named = active.map_or(0.0, |t| tab_w(tab_def(t)) + 4.0);
    if named + others * ICON_W <= room {
        return (false, true, 9.0);
    }
    let closable = if active.is_some() { CLOSABLE_W } else { 0.0 };
    let each = (room - closable) / others.max(1.0);
    (false, false, ((each - 4.0 - 15.0) / 2.0).clamp(2.5, 9.0))
}

fn header(s: &State, w: f32) -> El {
    // Inside the padding, without the two buttons.
    let room = w - 2.0 * 12.0 - 2.0 * 36.0;
    let (named, named_active, pad) = tab_fit(&s.side.tabs, s.side.active, room);
    let mut tabs = row()
        .key("side-tabs")
        .role("tablist")
        .shrink()
        .min_w(0.0)
        .gap(4.0)
        .center_y();
    for t in &s.side.tabs {
        let on = s.side.active == Some(*t);
        let name = if on { named_active } else { named };
        tabs = tabs.child(tab_el(s, *t, name, pad));
    }
    row()
        .key("side-header")
        .w_full()
        .h(shell::HEADER_H)
        .px(12.0)
        .gap(4.0)
        .center_y()
        .shrink_by(0.0)
        .window_drag()
        .child(tabs)
        .child(
            round_button(
                "side-add",
                "Open another tab",
                s.side.active.is_none(),
                icons::icon("side-add-icon", icons::Icon::Plus, 16.0, c(TEXT2)),
            )
            .on_press(|st: &mut State| {
                st.side.active = None;
                jobs_page::reset_rail_selection(st);
                save(st);
            }),
        )
        .child(el().key("side-header-grow").grow(1.0))
        .child(toggle_button(s))
}

fn tab_el(s: &State, tab: Tab, named: bool, pad: f32) -> El {
    let d = tab_def(tab);
    let on = s.side.active == Some(tab);
    let ink = c(if on { TEXT } else { TEXT2 });
    let icon = match (tab, usage(s)) {
        (Tab::Context, Some((_, share))) => ring(
            "side-tab-ring",
            share.unwrap_or(0.0),
            15.0,
            c(if on { SURFACE2 } else { SHELL_BG }),
        ),
        _ => icons::icon(&format!("side-tab-icon/{}", d.slug), d.icon, 15.0, ink),
    };
    let mut tab_el = row()
        .key(format!("side-tab/{}", d.slug))
        .role("tab")
        .label(d.label)
        .a11y_selected(on)
        .h(32.0)
        .pl(9.0)
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .radius(10.0)
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .preserve_focus_on_press(true)
        .on_press(move |st: &mut State| open_tab(st, tab))
        .on_middle_press(move |st: &mut State| close_tab(st, tab))
        .child(icon);
    tab_el = if on {
        tab_el.fill(c(SURFACE2))
    } else {
        tab_el.hover_fill(c(SURFACE))
    };
    if !on && !named {
        return tab_el.px(pad).help(d.label);
    }
    tab_el
        .pr(4.0)
        .children(named.then(|| text(d.label).font(body(13.0, 500.0)).color(ink)))
        .child(
            el().key(format!("side-tab-close/{}", d.slug))
                .role("button")
                .label(format!("Close {}", d.label))
                .size(22.0, 22.0)
                .center()
                .radius(7.0)
                .hover_fill(c(BUBBLE_BOT))
                .focus_ring(1.5, 2.0, c(TEXT))
                .preserve_focus_on_press(true)
                .on_press(move |st: &mut State| close_tab(st, tab))
                .child(icons::icon(
                    &format!("side-tab-x/{}", d.slug),
                    icons::Icon::X,
                    13.0,
                    c(TEXT3),
                )),
        )
}

// ---------------------------------------------------------------- launcher

fn keycaps(key: char) -> El {
    let platform = KeyPlatform::current();
    let mut caps = row().gap(4.0).center_y().shrink_by(0.0).a11y_hidden();
    for (i, cap) in chord(key, platform)
        .keycaps_on(platform)
        .into_iter()
        .enumerate()
    {
        let face = match rune::HelpKey::modifier_icon(&cap) {
            Some(icon) => rune::icon(icon, 11.0).color(c(TEXT2)),
            None => text(cap).font(body(12.0, 500.0)).color(c(TEXT2)),
        };
        caps = caps.child(
            el().key(format!("cap-{key}-{i}"))
                .h(20.0)
                .min_w(20.0)
                .px(4.0)
                .center()
                .radius(5.0)
                .fill(c(BUBBLE_BOT))
                .child(face),
        );
    }
    caps
}

fn launcher() -> El {
    let mut list = col()
        .key("side-launcher")
        .w_full()
        .px(24.0)
        .pt(40.0)
        .pb(24.0)
        .gap(12.0);
    for d in &TABS {
        let tab = d.tab;
        let mut card = row()
            .key(format!("side-open/{}", d.slug))
            .role("button")
            .label(d.launch)
            .w_full()
            .h(44.0)
            .px(14.0)
            .gap(10.0)
            .center_y()
            .shrink_by(0.0)
            .radius(12.0)
            .fill(c(SURFACE))
            .border(1.0, c(BORDER2))
            .hover_fill(c(SURFACE2))
            .press_scale(0.98)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .focus_ring(1.5, 2.0, c(TEXT))
            .on_press(move |st: &mut State| open_tab(st, tab))
            .child(icons::icon(
                &format!("side-open-icon/{}", d.slug),
                d.icon,
                16.0,
                c(TEXT2),
            ))
            .child(
                text(d.launch)
                    .font(body(14.0, 500.0))
                    .color(c(TEXT))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            );
        if let Some(key) = d.key {
            card = card.child(keycaps(key));
        }
        list = list.child(card);
    }
    scroller("side-launcher-scroll").child(list)
}

// ---------------------------------------------------------------- browser

/// `http(s)` address of what was typed; a bare host gets a scheme, and local ones plain http.
fn web_address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        return None;
    }
    if typed.starts_with("http://") || typed.starts_with("https://") {
        return Some(typed.to_string());
    }
    if typed.contains("://") {
        return None;
    }
    if typed.chars().all(|ch| ch.is_ascii_digit()) {
        return Some(format!("http://localhost:{typed}"));
    }
    let host = typed.split(['/', ':', '?', '#']).next().unwrap_or("");
    let local = host == "localhost" || host.starts_with("127.") || host.ends_with(".local");
    let scheme = if local { "http" } else { "https" };
    (local || host.contains('.')).then(|| format!("{scheme}://{typed}"))
}

/// Addresses of servers on this computer that `text` mentions, newest last, each origin once.
pub(crate) fn local_servers(text: &str, found: &mut Vec<String>) {
    for (at, _) in text.match_indices("http") {
        let rest = &text[at..];
        let Some((scheme, after)) = rest.split_once("://") else {
            continue;
        };
        if scheme != "http" && scheme != "https" {
            continue;
        }
        let Some((host, after)) = ["localhost:", "127.0.0.1:", "0.0.0.0:", "[::1]:", "[::]:"]
            .iter()
            .find_map(|h| Some((*h, after.strip_prefix(h)?)))
        else {
            continue;
        };
        let end = after
            .find(|ch: char| !ch.is_ascii_digit())
            .unwrap_or(after.len());
        if !after[..end].parse::<u16>().is_ok_and(|p| p > 0) {
            continue;
        }
        // "Any interface" is where it listens, not where to look.
        let host = match host {
            "0.0.0.0:" | "[::]:" => "localhost:",
            host => host,
        };
        let origin = format!("{scheme}://{host}{}", &after[..end]);
        found.retain(|x| *x != origin);
        found.push(origin);
    }
}

fn find_servers(s: &mut State) -> bool {
    let Some(ses) = s.cur() else {
        let had = !s.side.servers.is_empty();
        s.side.servers.clear();
        return had;
    };
    let output_len: usize = ses
        .items
        .iter()
        .map(|it| match it {
            Item::Tool { output, .. } => output.len(),
            _ => 0,
        })
        .sum();
    let key = (ses.id.clone(), ses.items.len(), output_len, s.side.steps);
    if s.side.servers_for == key {
        return false;
    }
    let mut found = Vec::new();
    for item in &ses.items {
        if let Item::Tool { output, .. } = item {
            local_servers(output, &mut found);
        }
    }
    found.reverse();
    found.truncate(20);
    let changed = s.side.servers != found;
    s.side.servers = found;
    s.side.servers_for = key;
    changed
}

fn open_address(s: &mut State, tx: &mut Tx) {
    match web_address(&s.side.address.text) {
        Some(url) => {
            s.side.address_error = false;
            links::open(s, tx, &url);
        }
        None => s.side.address_error = !s.side.address.text.trim().is_empty(),
    }
}

fn browser(s: &State) -> El {
    let mut page = col()
        .key("side-browser")
        .w_full()
        .px(PAD)
        .py(PAD)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    field(&s.side.address, "side-address", "Address or port")
                        .autofocus()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .on_edit(|st: &mut State| &mut st.side.address)
                        .on_submit(|st: &mut State, tx: &mut Tx| open_address(st, tx)),
                )
                .child(
                    text_button("side-address-open", "Open", open_address)
                        .h(36.0)
                        .radius(R_CONTROL)
                        .px(14.0)
                        .fill(c(SURFACE2))
                        .border(1.0, c(BORDER2)),
                ),
        );
    page = page.child(if s.side.address_error {
        code::caption(
            "side-address-error",
            "That isn't a web address. Try localhost:3000 or example.com.".into(),
        )
        .color(c(RED))
    } else {
        code::caption(
            "side-browser-note",
            "Pages open in your system browser; wot can't show them in this panel.".into(),
        )
    });
    page = page.child(
        text("Local servers")
            .mt(16.0)
            .font(body(13.0, 600.0))
            .color(c(TEXT2)),
    );
    if s.side.servers.is_empty() {
        return page.child(code::caption(
            "side-servers-empty",
            "None yet. Addresses like http://localhost:3000 show up here when a command in this \
             chat prints them."
                .into(),
        ));
    }
    let mut card = col()
        .key("side-servers")
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .clip_rounded(12.0);
    for (i, url) in s.side.servers.iter().enumerate() {
        let open = url.clone();
        if i > 0 {
            card = card.child(hairline_el(&format!("side-server-line/{i}"), BORDER));
        }
        card = card.child(
            row()
                .key(format!("side-server/{url}"))
                .role("link")
                .label(format!("Open {url} in the browser"))
                .w_full()
                .h(40.0)
                .px(12.0)
                .gap(10.0)
                .center_y()
                .hover_fill(c(SURFACE2))
                .on_press(move |st: &mut State, tx: &mut Tx| links::open(st, tx, &open))
                .child(icons::icon(
                    &format!("side-server-icon/{i}"),
                    icons::Icon::Globe,
                    15.0,
                    c(TEXT2),
                ))
                .child(
                    text(url.clone())
                        .font(body(13.0, 400.0).mono())
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        );
    }
    page.child(card)
}

// ---------------------------------------------------------------- snapshot scenes

/// The demo chat with numbers for the header ring and one tab (or the launcher) open.
pub(crate) fn scene(s: &mut State, tab: Option<Tab>) {
    shell::history_scene(s);
    open_session_by_id(s, "demo-chat-1");
    if let Some(ses) = s.cur_mut() {
        ses.usage = Some(SessionUsageData {
            context_tokens: Some(59_400),
            window: Some(1_000_000),
            ..Default::default()
        });
    }
    s.side.open = true;
    match tab {
        Some(tab) => open_tab(s, tab),
        None => s.side.active = None,
    }
    sync(s);
}

pub(crate) fn narrow_scene(s: &mut State) {
    for d in &TABS {
        s.side.tabs.push(d.tab);
    }
    scene(s, Some(Tab::Review));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use serde_json::json;

    fn runtime(s: State, w: f32, h: f32) -> Runtime<State> {
        let mut r = Runtime::new(
            s,
            crate::view,
            (w, h),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..20 {
            r.frame(1.0 / 60.0);
        }
        r
    }

    fn rt_demo(w: f32, h: f32) -> Runtime<State> {
        runtime(crate::demo_state(), w, h)
    }

    fn rt_scene(tab: Option<Tab>) -> Runtime<State> {
        let mut s = crate::demo_state();
        scene(&mut s, tab);
        runtime(s, 1280.0, 800.0)
    }

    fn settle(r: &mut Runtime<State>) {
        for _ in 0..20 {
            r.frame(1.0 / 60.0);
        }
    }

    fn tap(r: &mut Runtime<State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        settle(r);
    }

    fn has(r: &Runtime<State>, key: &str) -> bool {
        r.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn has_prefix(r: &Runtime<State>, prefix: &str) -> bool {
        r.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with(prefix)))
    }

    fn rect(r: &Runtime<State>, key: &str) -> [f32; 4] {
        r.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("element {key} present"))
            .rect
    }

    fn text_of(r: &Runtime<State>, key: &str) -> Option<String> {
        r.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .and_then(|e| e.text)
    }

    fn all_texts(r: &Runtime<State>) -> Vec<String> {
        r.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn wire_state() -> (State, ipc::Stream) {
        let mut s = crate::demo_state();
        s.demo = false;
        let (writer, reader) = ipc::stream_pair();
        *s.writer.lock().unwrap() = Some(writer);
        (s, reader)
    }

    #[test]
    fn launcher_lists_every_tool_with_shortcut_keycaps_and_opens_tabs() {
        let mut r = rt_demo(1280.0, 800.0);
        assert!(!has(&r, "side-panel"), "closed at start");
        tap(&mut r, "side-toggle");
        assert!(has(&r, "side-panel") && has(&r, "side-launcher"));
        for d in &TABS {
            assert!(
                has(&r, &format!("side-open/{}", d.slug)),
                "{} listed",
                d.launch
            );
            if let Some(k) = d.key {
                for i in 0..3 {
                    assert!(
                        has(&r, &format!("cap-{k}-{i}")),
                        "{} shows key cap {i}",
                        d.launch
                    );
                }
            }
        }
        // Six shortcuts, one per tool except Routines.
        assert_eq!(TABS.iter().filter(|d| d.key.is_some()).count(), 6);
        assert!(tab_def(Tab::Routines).key.is_none());

        tap(&mut r, "side-open/review");
        assert!(has(&r, "side-review"), "Review view mounted");
        assert!(has(&r, "side-tab/review") && has(&r, "side-tab-close/review"));
        assert!(!has(&r, "side-launcher"));
        // + returns to the launcher without closing the open tab.
        tap(&mut r, "side-add");
        assert!(has(&r, "side-launcher") && has(&r, "side-tab/review"));
        tap(&mut r, "side-open/media");
        assert!(has(&r, "side-media-scroll"));
        assert!(has(&r, "side-tab/review") && has(&r, "side-tab/media"));
        assert_eq!(r.state.side.active, Some(Tab::Media));
        // Selecting a tab switches to it; its X closes just that tab.
        tap(&mut r, "side-tab/review");
        assert_eq!(r.state.side.active, Some(Tab::Review));
        tap(&mut r, "side-tab-close/review");
        assert_eq!(r.state.side.tabs, vec![Tab::Media]);
        assert_eq!(r.state.side.active, Some(Tab::Media));
        assert!(!has(&r, "side-tab/review"));
        // Closing the last tab lands on the launcher; + stays in the header like the reference.
        tap(&mut r, "side-tab-close/media");
        assert!(r.state.side.tabs.is_empty());
        assert_eq!(r.state.side.active, None);
        assert!(has(&r, "side-launcher"));
        assert!(has(&r, "side-add"));
    }

    #[test]
    fn tabs_fit_without_colliding_at_900px_with_all_seven_open() {
        let mut r = rt_demo(900.0, 600.0);
        r.update(|s, _| {
            s.side.open = true;
            s.side.tabs = TABS.iter().map(|d| d.tab).collect();
            s.side.active = Some(Tab::Review);
            s.side.width = DEFAULT_W;
        });
        r.frame(0.0);
        settle(&mut r);
        // At the minimum window the section panel yields so the side panel keeps its width.
        assert!(!has(&r, "sidebar"));
        let panel = rect(&r, "side-panel");
        assert!((panel[2] - DEFAULT_W).abs() < 1.5, "panel width: {panel:?}");
        let add = rect(&r, "side-add");
        let toggle = rect(&r, "side-toggle");
        let mut tabs: Vec<[f32; 4]> = TABS
            .iter()
            .map(|d| rect(&r, &format!("side-tab/{}", d.slug)))
            .collect();
        tabs.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for t in &tabs {
            assert!(
                t[0] >= panel[0] + 8.0 && t[0] + t[2] <= add[0] + 0.5,
                "tab inside the header before +: tab {t:?} add {add:?} panel {panel:?}"
            );
        }
        for pair in tabs.windows(2) {
            assert!(
                pair[0][0] + pair[0][2] <= pair[1][0] + 0.5,
                "tabs collide: {:?} and {:?}",
                pair[0],
                pair[1]
            );
        }
        assert!(
            add[0] + add[2] <= toggle[0] + 0.5,
            "+ and panel toggle collide: {add:?} {toggle:?}"
        );
        assert!(
            toggle[0] + toggle[2] <= panel[0] + panel[2] - 8.0,
            "toggle inside the panel: {toggle:?} {panel:?}"
        );
    }

    #[test]
    fn shortcuts_use_platform_keys_and_do_not_clash() {
        use rune::{Chord, ChordKey, ChordMod, KeyPlatform};
        let all: Vec<&TabDef> = TABS.iter().collect();
        let clash = [
            "mod+c",
            "mod+v",
            "mod+x",
            "mod+z",
            "mod+s",
            "mod+w",
            "mod+r",
            "mod+b",
            "mod+t",
            "mod+k",
            "mod+shift+c",
            "mod+=",
            "mod+-",
            "mod+0",
            "ctrl+alt+r",
            "ctrl+alt+t",
        ];
        for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
            for (i, a) in all.iter().enumerate() {
                let Some(ka) = a.key else { continue };
                let ca = chord(ka, platform);
                // Mac: ⌃⌘<letter>; Windows and Linux: Ctrl+Shift+<letter>.
                let want = if platform == KeyPlatform::Mac {
                    format!("ctrl+mod+{ka}")
                } else {
                    format!("mod+shift+{ka}")
                };
                let expected = Chord::parse(&want).unwrap();
                assert!(ca.same_keys(&expected, platform), "{:?}: {want}", platform);
                for b in &all[i + 1..] {
                    if let Some(kb) = b.key {
                        assert!(
                            !ca.same_keys(&chord(kb, platform), platform),
                            "{ka} and {kb} collide on {platform:?}"
                        );
                    }
                }
                for other in clash {
                    let e = Chord::parse(other).unwrap();
                    assert!(
                        !ca.same_keys(&e, platform),
                        "{ka} clashes with {other} on {platform:?}"
                    );
                }
            }
            // Context is K, leaving the terminal's Ctrl+Shift+C (copy) free.
            let ctx = chord('k', platform);
            let copy = Chord::parse("mod+shift+c").unwrap();
            assert!(!ctx.same_keys(&copy, platform));
        }
        assert_eq!(
            chord('r', KeyPlatform::Mac).keycaps_on(KeyPlatform::Mac),
            ["⌃", "⌘", "R"]
        );
        assert_eq!(
            chord('r', KeyPlatform::Windows).keycaps_on(KeyPlatform::Windows),
            ["Ctrl", "Shift", "R"]
        );
        assert_eq!(
            chord('r', KeyPlatform::Linux).keycaps_on(KeyPlatform::Linux),
            ["Ctrl", "Shift", "R"]
        );
        // The chord really is built from Ctrl plus the platform's second modifier; never Alt
        // (AltGr on Windows, terminal shortcuts on Linux).
        assert!(chord('r', KeyPlatform::Mac).has(ChordMod::Ctrl));
        assert!(!chord('r', KeyPlatform::Mac).has(ChordMod::Alt));
        assert!(!chord('r', KeyPlatform::Mac).has(ChordMod::Shift));
        assert!(chord('r', KeyPlatform::Linux).has(ChordMod::Shift));
        assert!(!chord('r', KeyPlatform::Linux).has(ChordMod::Alt));
        assert!(!chord('r', KeyPlatform::Windows).has(ChordMod::Alt));
        assert_eq!(chord('r', KeyPlatform::Mac).key(), ChordKey::Char('r'));
    }

    #[test]
    fn shortcut_toggles_the_tab_and_ignores_plain_platform_shortcuts() {
        let mut r = rt_demo(1280.0, 800.0);
        let mac = rune::KeyPlatform::current() == rune::KeyPlatform::Mac;
        let mods = |second: bool| {
            if mac {
                rune::Mods {
                    ctrl: true,
                    logo: second,
                    ..rune::Mods::NONE
                }
            } else {
                rune::Mods {
                    ctrl: true,
                    shift: second,
                    ..rune::Mods::NONE
                }
            }
        };
        let chord = |letter: char| rune::KeyEvent {
            key: rune::Key::Command(letter),
            mods: mods(true),
        };
        let press = |r: &mut Runtime<State>, ev: rune::KeyEvent| {
            r.update(|s, tx| {
                assert!(crate::global_key(s, &ev, tx), "chord consumed");
            });
            settle(r);
        };
        press(&mut r, chord('k'));
        assert_eq!(r.state.side.active, Some(Tab::Context));
        assert!(r.state.side.open && has(&r, "side-context"));
        // The same shortcut again hides what it opened.
        press(&mut r, chord('k'));
        assert!(!r.state.side.open && !has(&r, "side-panel"));
        // Another shortcut switches the open panel straight to its tab.
        press(&mut r, chord('k'));
        press(&mut r, chord('r'));
        assert_eq!(r.state.side.active, Some(Tab::Review));
        assert!(has(&r, "side-review"));
        // The platform's plain shortcut (⌘R on Mac, Ctrl+R elsewhere) is not ours.
        let plain = rune::KeyEvent {
            key: rune::Key::Command('r'),
            mods: mods(false),
        };
        r.update(|s, tx| {
            assert!(
                !crate::global_key(s, &plain, tx),
                "plain chord is left alone"
            );
        });
        settle(&mut r);
        assert_eq!(r.state.side.active, Some(Tab::Review));
    }

    #[test]
    fn panel_state_round_trips_through_desktop_json() {
        let dir = std::env::temp_dir().join(format!("wot-side-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("desktop.json");
        std::fs::write(&path, r#"{"other":7}"#).unwrap();
        let mut s = SideState::default();
        s.open = true;
        s.width = 430.0;
        s.tabs = vec![Tab::Review, Tab::Media, Tab::Routines];
        s.active = Some(Tab::Media);
        save_at(&s, &path).unwrap();
        assert_eq!(read_desktop_map(&path).get("other"), Some(&json!(7)));
        let mut got = SideState::default();
        load_at(&mut got, &path);
        assert!(got.open);
        assert!((got.width - 430.0).abs() < 0.01);
        assert_eq!(got.tabs, [Tab::Review, Tab::Media, Tab::Routines]);
        assert_eq!(got.active, Some(Tab::Media));

        let mut odd = SideState::default();
        from_json(
            &mut odd,
            &json!({
                "open": true, "width": 12.0,
                "tabs": ["review", "nope", "review"], "active": "media"
            }),
        );
        assert_eq!(odd.width, MIN_W, "width clamps to the minimum");
        assert_eq!(
            odd.tabs,
            [Tab::Review],
            "unknown and duplicate tabs dropped"
        );
        assert_eq!(odd.active, None, "active not in tabs shows the launcher");
        let mut wide = SideState::default();
        from_json(&mut wide, &json!({ "width": 99_999.0 }));
        assert_eq!(wide.width, 1200.0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resize_drag_changes_width_and_clamps_to_the_minimum() {
        let mut r = rt_demo(1280.0, 800.0);
        tap(&mut r, "side-toggle");
        tap(&mut r, "side-open/review");
        let start = rect(&r, "side-panel")[2];
        let (hx, hy) = r.find("side-resize").expect("resize handle");
        r.pointer_down(hx, hy);
        r.pointer_move(hx - 80.0, hy);
        settle(&mut r);
        r.pointer_up(hx - 80.0, hy);
        settle(&mut r);
        assert!(
            (r.state.side.width - (start + 80.0)).abs() < 3.0,
            "dragging left widens the panel: {} from {start}",
            r.state.side.width
        );
        let widened = rect(&r, "side-panel")[2];
        assert!(
            widened > start + 60.0,
            "panel widened on screen: {widened} vs {start}"
        );
        // Dragging past the minimum stops at MIN_W.
        let (hx, hy) = r.find("side-resize").expect("resize handle");
        r.pointer_down(hx, hy);
        r.pointer_move(hx + 900.0, hy);
        settle(&mut r);
        r.pointer_up(hx + 900.0, hy);
        settle(&mut r);
        assert!(
            (r.state.side.width - MIN_W).abs() < 3.0,
            "width clamps at the minimum: {}",
            r.state.side.width
        );
        let narrow = rect(&r, "side-panel")[2];
        assert!(
            (narrow - MIN_W).abs() < 2.0,
            "panel width at minimum: {narrow}"
        );
    }

    #[test]
    fn header_ring_shows_tokens_and_opens_the_context_tab() {
        let mut s = crate::demo_state();
        crate::open_session_by_id(&mut s, "demo-chat-1");
        if let Some(ses) = s.session_mut("demo-chat-1") {
            ses.usage = Some(SessionUsageData {
                context_tokens: Some(59_400),
                window: Some(1_000_000),
                ..Default::default()
            });
        }
        let mut r = runtime(s, 1280.0, 800.0);
        assert!(has(&r, "context-usage"), "header shows the context ring");
        assert!(has(&r, "context-usage-ring"));
        assert_eq!(text_of(&r, "context-usage-count").as_deref(), Some("59k"));
        assert_eq!(
            text_of(&r, "context-usage").as_deref(),
            None,
            "label lives on the element for a11y"
        );
        tap(&mut r, "context-usage");
        assert!(r.state.side.open);
        assert_eq!(r.state.side.active, Some(Tab::Context));
        assert!(has(&r, "side-context") && has(&r, "side-tab/context"));
        assert_eq!(text_of(&r, "context-percent").as_deref(), Some("6%"));
        assert_eq!(text_of(&r, "context-used").as_deref(), Some("59k / 1M"));
        assert_eq!(
            text_of(&r, "context-cache").as_deref(),
            Some("Cache hit 90.6%")
        );
        assert!(has(&r, "context-estimated"), "estimates marked quietly");
        assert!(
            has(&r, "context-compact-mark"),
            "compaction mark on the bar"
        );
        // The panel's own toggle closes it; the chat header's toggle returns.
        tap(&mut r, "side-toggle");
        assert!(!r.state.side.open && !has(&r, "side-panel"));
        assert!(has(&r, "side-toggle") && has(&r, "context-usage"));
    }

    #[test]
    fn context_tab_links_selection_between_charts_and_lists() {
        let mut r = rt_scene(Some(Tab::Context));
        for key in [
            "context-tile/read",
            "context-row/read",
            "context-bar/read",
            "context-step/0",
            "context-mode/Added",
        ] {
            assert!(has(&r, key), "{key} mounted");
        }
        tap(&mut r, "context-tile/read");
        assert_eq!(r.state.side.context_ui.selected.as_deref(), Some("read"));
        // The row, bar and tile for the selected part stay bright; the others dim.
        let opacity = |r: &Runtime<State>, key: &str| {
            r.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{key} mounted"))
                .opacity
        };
        assert!(
            opacity(&r, "context-row/read") > 0.9,
            "row follows the selected tile"
        );
        assert!(opacity(&r, "context-row/bash") < 0.8, "other rows dim");
        assert!(opacity(&r, "context-tile/read") > 0.9);
        assert!(opacity(&r, "context-bar/read") > 0.9);
        assert!(opacity(&r, "context-bar/bash") < 0.8);
        tap(&mut r, "context-row/bash");
        assert_eq!(r.state.side.context_ui.selected.as_deref(), Some("bash"));
        tap(&mut r, "context-row/bash");
        assert_eq!(r.state.side.context_ui.selected, None);
        // Clicking a step bar selects the part it added most of.
        tap(&mut r, "context-step/2");
        assert_eq!(r.state.side.context_ui.selected.as_deref(), Some("read"));
    }

    #[test]
    fn context_marks_loading_error_and_retry_states() {
        let mut s = crate::demo_state();
        crate::open_session_by_id(&mut s, "demo-chat-1");
        let sid = session(&s).expect("session");
        s.side.open = true;
        s.side.tabs = vec![Tab::Context];
        s.side.active = Some(Tab::Context);
        // Pretend this answer is loading: same key, no data yet.
        s.side.context.key = sid;
        let mut r = runtime(s, 1280.0, 800.0);
        assert!(has(&r, "side-context-loading"), "loading skeleton shown");
        r.update(|s, _| s.side.context.error = Some("daemon said no".into()));
        settle(&mut r);
        assert!(has(&r, "side-context-error"));
        assert!(has(&r, "side-retry"));
        let before = r.state.side.steps;
        tap(&mut r, "side-retry");
        assert!(r.state.side.steps > before, "try again bumps the revision");
    }

    #[test]
    fn tab_data_refetches_on_step_or_turn_end_not_on_a_timer() {
        let (mut s, _reader) = wire_state();
        crate::open_session_by_id(&mut s, "demo-chat-1");
        let sid = session(&s).expect("session");
        s.side.seen = target(&s);
        s.side.open = true;
        s.side.tabs = vec![Tab::Context];
        s.side.active = Some(Tab::Context);
        assert!(sync(&mut s), "first sync fetches the shown tab");
        let req1 = s.side.context.req.clone().expect("context request sent");
        for _ in 0..5 {
            assert!(!sync(&mut s), "repeated syncs ask for nothing");
        }
        assert_eq!(s.side.context.req, Some(req1.clone()));
        assert!(handle(
            &mut s,
            &json!({
                "type": "context_usage", "req_id": req1,
                "usage": {
                    "used": 1200, "window": 8000, "estimated": true,
                    "parts": [
                        { "key": "read", "label": "Read", "tokens": 900 },
                        { "key": "system", "label": "System prompt", "setup": true, "tokens": 300 }
                    ]
                }
            })
        ));
        assert_eq!(s.side.context.data.as_ref().unwrap().used, 1200);
        assert!(!sync(&mut s));
        assert!(s.side.context.req.is_none());

        // Another session's step does not stale this tab.
        on_delta(
            &mut s,
            &json!({ "session": "someone-else", "event": { "type": "usage" } }),
        );
        assert!(!sync(&mut s) && s.side.context.req.is_none());
        // A step ending in this session does.
        on_delta(
            &mut s,
            &json!({ "session": sid, "event": { "type": "usage" } }),
        );
        assert!(sync(&mut s));
        let req2 = s.side.context.req.clone().expect("refetched on step end");
        assert_ne!(req2, req1);
        assert!(handle(
            &mut s,
            &json!({
                "type": "context_usage", "req_id": req2,
                "usage": { "used": 2000, "window": 8000, "estimated": true, "parts": [] }
            })
        ));
        assert_eq!(s.side.context.data.as_ref().unwrap().used, 2000);

        // Review refreshes when a turn ends, not when a step ends.
        s.side.active = Some(Tab::Review);
        s.side.tabs = vec![Tab::Context, Tab::Review];
        assert!(sync(&mut s));
        let review_req = s.side.review.req.clone().expect("review requested");
        assert!(handle(
            &mut s,
            &json!({ "type": "work_changes", "req_id": review_req, "changes": { "files": [] } })
        ));
        assert!(!sync(&mut s) && s.side.review.req.is_none());
        on_delta(
            &mut s,
            &json!({ "session": sid, "event": { "type": "usage" } }),
        );
        assert!(!sync(&mut s) && s.side.review.req.is_none());
        on_delta(
            &mut s,
            &json!({ "session": sid, "event": { "type": "turn_completed" } }),
        );
        assert!(sync(&mut s));
        assert!(s.side.review.req.is_some(), "turn end refreshes review");

        // While another tab is showing, Context stays quiet; opening it catches up.
        s.side.active = Some(Tab::Media);
        on_delta(
            &mut s,
            &json!({ "session": sid, "event": { "type": "usage" } }),
        );
        let _ = sync(&mut s);
        assert!(s.side.context.req.is_none(), "hidden tab is not fetched");
        s.side.active = Some(Tab::Context);
        assert!(sync(&mut s));
        assert!(s.side.context.req.is_some(), "showing the tab fetches it");
    }

    #[test]
    fn file_search_asks_for_each_query_after_the_pending_one_answers() {
        let (mut s, _reader) = wire_state();
        crate::open_session_by_id(&mut s, "demo-chat-1");
        s.side.seen = target(&s);
        s.side.open = true;
        s.side.tabs = vec![Tab::File];
        s.side.active = Some(Tab::File);
        assert!(sync(&mut s));
        let first = s.side.files.req.clone().expect("initial list requested");
        // Typing while the first list is in flight queues one more request, not one per key.
        s.side.query = TextEdit::new("ses");
        assert!(!sync(&mut s));
        assert_eq!(s.side.files.req, Some(first.clone()));
        assert!(handle(
            &mut s,
            &json!({ "type": "work_files", "req_id": first, "files": ["a.rs", "b.rs"] })
        ));
        assert!(sync(&mut s));
        let second = s.side.files.req.clone().expect("query request sent");
        assert_ne!(second, first);
        assert_eq!(s.side.files.key, target(&s).unwrap().json().to_string());
    }

    #[test]
    fn review_collapses_files_and_omits_zero_counts_and_empty_hunks() {
        let mut r = rt_scene(Some(Tab::Review));
        let texts = all_texts(&r);
        assert!(!texts.iter().any(|t| t == "−0"), "no −0 count: {texts:?}");
        assert!(!texts.iter().any(|t| t == "⋯"), "no empty hunk mark");
        assert!(texts.iter().any(|t| t == "+8"), "new file keeps its +8");
        assert!(has(&r, "review-line/crates/core/src/session.rs/1"));
        assert!(
            !has(&r, "review-line/crates/core/tests/pinned.rs/0"),
            "the hunk header at line 1 of a new file is dropped"
        );
        assert!(has(&r, "review-line/crates/core/tests/pinned.rs/1"));
        assert!(has(&r, "review-none/assets/pin.png"), "binary file note");
        // Per-file collapse hides that file's lines and keeps the others.
        tap(&mut r, "review-file/crates/core/src/session.rs");
        assert!(!has_prefix(&r, "review-line/crates/core/src/session.rs/"));
        assert!(has_prefix(&r, "review-line/crates/core/tests/pinned.rs/"));
        assert!(has(&r, "review-file/crates/core/src/session.rs"));
        // Collapse all / expand all.
        tap(&mut r, "review-fold-all");
        assert!(!has_prefix(&r, "review-line/"));
        tap(&mut r, "review-fold-all");
        assert!(has_prefix(&r, "review-line/"));
        // Opening a changed file goes through open_file into the File tab.
        tap(&mut r, "review-open/crates/core/src/session.rs");
        assert_eq!(r.state.side.active, Some(Tab::File));
        assert_eq!(
            r.state.side.opened.as_ref().map(|(_, p)| p.as_str()),
            Some("crates/core/src/session.rs")
        );
        assert!(has(&r, "side-file") && has(&r, "side-line/0"));
    }

    #[test]
    fn open_file_hook_opens_the_file_tab_for_a_target() {
        let mut s = crate::demo_state();
        let target = Target::Session("demo-chat-1".into());
        open_file(&mut s, target.clone(), "crates/core/src/session.rs");
        assert!(s.side.open && s.side.active == Some(Tab::File));
        assert!(s.side.tabs.contains(&Tab::File));
        assert_eq!(
            s.side.opened,
            Some((target, "crates/core/src/session.rs".to_string()))
        );
    }

    #[test]
    fn file_tab_searches_opens_reads_and_goes_back() {
        let mut r = rt_scene(Some(Tab::File));
        assert!(has(&r, "side-file-search") && has(&r, "side-files"));
        assert!(has(&r, "side-file/crates/core/src/session.rs"));
        tap(&mut r, "side-file/crates/core/src/session.rs");
        assert!(has(&r, "side-file") && has(&r, "side-line/0"));
        assert!(!has(&r, "side-files"));
        tap(&mut r, "side-file-back");
        assert!(has(&r, "side-files"));
        // Search narrows; no matches shows the empty state.
        r.update(|s, _| s.side.query = TextEdit::new("session"));
        settle(&mut r);
        assert!(has(&r, "side-file/crates/core/src/session.rs"));
        assert!(!has(&r, "side-file/AGENTS.md"));
        r.update(|s, _| s.side.query = TextEdit::new("zzzz-nothing"));
        settle(&mut r);
        assert!(has(&r, "side-files-empty"));
    }

    #[test]
    fn media_tab_lists_tiles_and_handles_empty_state() {
        let mut r = rt_scene(Some(Tab::Media));
        for i in 0..5 {
            assert!(has(&r, &format!("media/{i}")), "tile {i} mounted");
        }
        let texts = all_texts(&r);
        assert!(texts.iter().any(|t| t == "launch.png"));
        assert!(texts.iter().any(|t| t == "walkthrough.mp4"));
        // Clicking a PNG opens the in-app viewer; a format it cannot decode goes to the system
        // viewer as before, and a missing file reports it.
        let sid = session(&r.state).expect("session");
        r.update(|s, _| attachments::setup(s, std::sync::Arc::new(|| {})));
        tap(&mut r, "media/0");
        assert!(r.state.lightbox.is_some(), "viewer opened");
        r.update(move |s, _| {
            s.lightbox = None;
            let mut gone = attachments::sample("gone.gif", 10);
            gone.mime = "image/gif".into();
            gone.path = std::path::PathBuf::from("/nowhere/gone.gif");
            s.side.media.key = sid;
            s.side.media.fill(vec![gone]);
        });
        settle(&mut r);
        tap(&mut r, "media/0");
        assert!(
            r.state.error_note.contains("gone.gif"),
            "system fallback ran: {}",
            r.state.error_note
        );
        // Empty list shows the empty state.
        r.update(|s, _| {
            if let Some(m) = s.side.media.data.as_mut() {
                m.clear();
            }
            s.side.media.version += 1;
        });
        settle(&mut r);
        assert!(has(&r, "side-media-empty"));
    }

    #[test]
    fn browser_lists_local_servers_from_tool_output_and_checks_the_address() {
        let mut found = Vec::new();
        local_servers(
            "Local: http://localhost:5173/ and http://0.0.0.0:8000\nhttp://[::1]:9000/x http://example.com:80",
            &mut found,
        );
        assert_eq!(
            found,
            [
                "http://localhost:5173",
                "http://localhost:8000",
                "http://[::1]:9000"
            ]
        );
        assert_eq!(
            web_address("localhost:3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            web_address("3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            web_address("example.com").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            web_address("https://x.dev/a").as_deref(),
            Some("https://x.dev/a")
        );
        assert_eq!(web_address("nope"), None);
        assert_eq!(web_address("ftp://x.dev"), None);
        assert_eq!(web_address("   "), None);

        let mut s = crate::demo_state();
        crate::open_session_by_id(&mut s, "demo-chat-1");
        if let Some(ses) = s.session_mut("demo-chat-1") {
            ses.items.push(Item::Tool {
                key: "srv".into(),
                call: "c1".into(),
                label: "bash".into(),
                phrase: String::new(),
                intent: String::new(),
                ok: Some(true),
                output: "Local: http://localhost:5173/\nNetwork: http://0.0.0.0:8000".into(),
                diff: String::new(),
                guardian: None,
            });
        }
        s.side.open = true;
        s.side.tabs = vec![Tab::Browser];
        s.side.active = Some(Tab::Browser);
        let mut r = runtime(s, 1280.0, 800.0);
        assert!(has(&r, "side-browser"));
        assert!(has(&r, "side-browser-note"), "honest one-line note shown");
        assert!(has(&r, "side-server/http://localhost:5173"));
        assert!(has(&r, "side-server/http://localhost:8000"));
        r.update(|s, _| s.side.address = TextEdit::new("not a url"));
        settle(&mut r);
        tap(&mut r, "side-address-open");
        assert!(has(&r, "side-address-error"));
    }

    #[test]
    fn terminal_tab_offers_a_shell_and_mounts_it() {
        let r = rt_scene(Some(Tab::Terminal));
        assert!(has(&r, "side-terminal-empty"));
        assert!(has(&r, "side-terminal-open"));
        let mut r = r;
        r.update(|s, _| {
            let target = side_panel::target(s).expect("target");
            terminal_view::set_info_for_test(s, "term-side", target.json());
        });
        settle(&mut r);
        assert!(has(&r, "term/side/term-side"));
    }
}
