//! One live chat view: everything that belongs to a transcript with its composer rather than to
//! the app. The Chats and Wots sections use the main pane; every agent tab in Work has its own.
//!
//! `State` derefs to *the pane at hand*, so the chat code reads `s.draft` or `s.cur()` without
//! caring how many panes there are. The pane at hand is the focused one, except
//! - while another pane is being built or looked after ([`State::within`]), and
//! - inside an event handler made with [`press`], [`press_tx`], [`given`], [`told`] or [`field`]:
//!   those run in the pane they were built in, wherever the focus is.
//!
//! Element keys only have to be unique among siblings, and a pane's root is keyed, so the same
//! key in two panes is two elements. Requests that name an element by key go through [`focus`]
//! or a key made with [`key`].
use crate::*;
use std::cell::Cell;
use std::ops::{Deref, DerefMut};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) struct PaneId(u32);

/// The chat of the Chats and Wots sections. Always there.
pub(crate) const MAIN: PaneId = PaneId(0);

pub(crate) struct Pane {
    pub id: PaneId,
    /// Built this frame. Hidden panes keep their draft and place, and cost nothing else.
    pub shown: bool,
    pub sel: Sel,
    pub draft: TextEdit,
    pub draft_bot: String,
    /// This draft was opened by clicking a wot row that has no
    /// persistent (kind-less) session yet: its first send creates
    /// that main session via `CreateSession` + `SendMessage` instead
    /// of a quick chat, so clicking the wot again later reopens the
    /// same persistent chat. Set only by `open_bot`'s draft fallback;
    /// `new_chat`/session opens clear it.
    pub draft_persistent: bool,
    pub selected_bot: String,
    /// Composer popup (@mention / slash): arrow-chosen flat row index;
    /// `None` until arrows move, so plain Enter still sends.
    pub popup_sel: Option<usize>,
    /// Dismiss key (`"m:<query>"` / `"c:<query>"`) for the Esc-closed
    /// composer popup; a changed query reopens it.
    pub popup_dismissed: Option<String>,
    /// Composer popup model cache (LOW 10/11), computed once per poll in
    /// `ensure_popup_cache` and read by `popup_open` (which otherwise
    /// recomputed bot forms/prettify + slash skills on every call).
    pub popup_cache_key: u64,
    pub popup_cache: Option<PopupOpen>,
    /// Centre-bot menu search: the query edit (focused while the menu
    /// is open so typing searches at once) and the keyboard selection
    /// (index into the filtered bot list; `None` until arrows move).
    /// Both reset on every menu close (`close_centre_menu`).
    pub centre_query: TextEdit,
    pub centre_sel: Option<usize>,
    /// Provider chosen for the active session/draft (`None` = saved
    /// default provider). Sticky within the session across sends.
    pub draft_provider: Option<String>,
    /// Model chosen for the active session/draft (`None` = saved
    /// default model). Sticky within the session across sends.
    pub draft_model: Option<String>,
    /// Thinking effort (wire string) chosen for the active session.
    /// `None` = inherit Settings default effort; `Some("auto")` = explicitly
    /// Auto (override any saved non-Auto default).
    pub draft_effort: Option<String>,
    /// `/models` panel search: the query edit (focused while the panel
    /// is open so typing filters at once) and the keyboard highlight
    /// (index into the visible model rows; `None` until arrows move,
    /// then wrapping). Search and focus reset on panel close.
    pub model_query: TextEdit,
    pub model_sel: Option<usize>,
    /// Highlighted row inside the Reasoning column when focused there.
    pub effort_sel: Option<usize>,
    /// Active left-rail tab in the 3-pane `/model` popover.
    pub model_rail: ModelRailTab,
    /// Keyboard focus column (`Models` search/list vs `Reasoning`).
    pub model_focus: ModelPickerFocus,
    /// Expanded state for lists > 4 items ("Show more") when search is empty.
    pub model_show_all: bool,
    /// In-flight `(req_id, state)` for a newly started draft chat until
    /// `session_created` supplies its real session id.
    pub pending_chat_models: Option<(String, SessionModelState)>,
    /// First message stashed while a persistent-session create is in
    /// flight (`create_persistent` pending kind): sent via
    /// `SendMessage` when the `SessionCreated` reply lands.
    pub pending_persistent_send: Option<(String, serde_json::Value)>,
    /// `/undo` / Up-arrow recall walk: `Some(back)` = how many user
    /// messages back from the most recent (0 = last). Reset on send,
    /// session switch, and any typed text.
    pub recall_back: Option<usize>,
    pub edit_draft: TextEdit,
    pub editing: Option<String>, // item key being edited (current session)
    pub error_note: String,
    /// Poll-clock stamp of when `error_note` was set: the chat banner
    /// is transient (retired by `poll` after `ERROR_NOTE_TTL`, and
    /// cleared on send/session switch) instead of sticking forever.
    pub error_note_at: f64,
    /// Secret input drafts, parallel to the current session's `secrets` order is NOT
    /// guaranteed—keyed by request id; the parallel-vec index is resolved in the view.
    pub secret_drafts: Vec<(String, TextEdit)>,
    pub expanded: HashSet<String>,
    /// Measured relay-body widths (relay item key → laid-out width in
    /// window points), fed by the relay body's `on_layout_tx` (M-D2).
    /// The 3-line clamp budgets against the measured width once
    /// reported; before the first report it falls back to
    /// `RELAY_BODY_W`.
    pub relay_widths: HashMap<String, f32>,
    /// Last rendered summary (live-counter seq + parts) per group, so only a
    /// live increase animates and opening/loading/expanding never does.
    pub tool_summary_seen: Mutex<HashMap<String, tool_group::SummaryShown>>,
    /// Session whose transcript scroller was last laid out (`None` on the
    /// empty-draft column); a change means the scroller remounted for a
    /// new session, so its layout report re-lands at the latest message
    /// (see `messages_viewport_layout`).
    pub messages_scroller_session: Option<String>,
    /// Jump-to-latest button press, set by its `on_press` and consumed
    /// by the next `poll` (which glides to the bottom; see the consume
    /// site there).
    pub jump_latest_pending: bool,
    /// Jump-to-latest button visibility, recomputed by `poll` from the
    /// scroll-pos cell (see the compute site there) and read by the view.
    /// Stored (rather than read from the cell in the view) so poll can
    /// flag `changed` on a flip — the cell mutates outside state
    /// tracking, so nothing else rebuilds the view when the reader
    /// scrolls up or lands at the bottom.
    pub jump_latest_visible: bool,
    /// Auto-expand latch for the transcript window: set when a
    /// manual scroll-to-top auto-expands (`maybe_auto_expand_earlier`),
    /// cleared once the reported offset leaves the near-top band (or
    /// the session changes). Stops successive polls expanding step
    /// after step before the anchor glide's programmatic reports land.
    pub earlier_auto_latched: bool,
    /// Last reported transcript scroll position (offset/max/source),
    /// fed by its `on_scroll_offset` observer (the only scroller
    /// observer that cannot touch state, hence the shared cell). The
    /// `source` lets auto-expand ignore programmatic anchor glides
    /// (`Direct`/`Momentum` is manual); offset/max drive the
    /// jump-to-latest visibility and bottom-follow checks.
    pub scroll_pos: Arc<Mutex<rune::ScrollPos>>,
    /// Sub-agent strip fetch state (see `maybe_refresh_subagent_strip`):
    /// the session the last `list_runs` fetch was issued for, its
    /// poll-clock stamp, and the last `delegate` tool call seen in it —
    /// a change in any of these (plus the 2s cadence while a matching
    /// run shows as running) is the only thing that re-lists runs.
    pub sub_strip_fetch_session: Option<String>,
    pub sub_strip_last_fetch_t: f64,
    pub sub_strip_seen_session: Option<String>,
    pub sub_strip_delegate_call: Option<String>,
    pub demo_reply: Option<(f64, String)>,
    pub attach: attachments::AttachState,
}

impl Pane {
    fn new(id: PaneId, bot: &str) -> Pane {
        Pane {
            id,
            shown: id == MAIN,
            sel: Sel::Draft,
            draft: TextEdit::new(""),
            draft_bot: bot.into(),
            draft_persistent: false,
            selected_bot: bot.into(),
            popup_sel: None,
            popup_dismissed: None,
            popup_cache_key: 0,
            popup_cache: None,
            centre_query: TextEdit::new(""),
            centre_sel: None,
            draft_provider: None,
            draft_model: None,
            draft_effort: None,
            model_query: TextEdit::new(""),
            model_sel: None,
            effort_sel: None,
            model_rail: ModelRailTab::Api,
            model_focus: ModelPickerFocus::Models,
            model_show_all: false,
            pending_chat_models: None,
            pending_persistent_send: None,
            recall_back: None,
            edit_draft: TextEdit::new(""),
            editing: None,
            error_note: String::new(),
            error_note_at: 0.0,
            secret_drafts: Vec::new(),
            expanded: HashSet::new(),
            relay_widths: HashMap::new(),
            tool_summary_seen: Mutex::new(HashMap::new()),
            messages_scroller_session: None,
            jump_latest_pending: false,
            jump_latest_visible: false,
            earlier_auto_latched: false,
            scroll_pos: Arc::new(Mutex::new(rune::ScrollPos::default())),
            sub_strip_fetch_session: None,
            sub_strip_last_fetch_t: -100.0,
            sub_strip_seen_session: None,
            sub_strip_delegate_call: None,
            demo_reply: None,
            attach: Default::default(),
        }
    }
}

pub(crate) struct Panes {
    /// The main pane first.
    list: Vec<Pane>,
    /// Index of the focused pane.
    focused: usize,
    next: u32,
    /// Where a field that outlived its pane by an event reports its edits.
    lost: TextEdit,
}

thread_local! {
    /// The pane being built or handling an event; `None` leaves it to the focus.
    static AT: Cell<Option<PaneId>> = const { Cell::new(None) };
}

/// The pane this code runs in, when it is not simply the focused one.
pub(crate) fn here() -> Option<PaneId> {
    AT.get()
}

/// Sets the pane at hand until dropped.
struct Scope(Option<PaneId>);

impl Scope {
    fn enter(id: PaneId) -> Scope {
        Scope(AT.replace(Some(id)))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        AT.set(self.0);
    }
}

impl Panes {
    pub fn new(bot: &str) -> Panes {
        Panes {
            list: vec![Pane::new(MAIN, bot)],
            focused: 0,
            next: 1,
            lost: TextEdit::new(""),
        }
    }

    fn index(&self, id: PaneId) -> Option<usize> {
        self.list.iter().position(|p| p.id == id)
    }

    fn at_hand(&self) -> usize {
        here().and_then(|id| self.index(id)).unwrap_or(self.focused)
    }

    /// Whether a transcript of `session` is on screen.
    pub fn shows(&self, session: &str) -> bool {
        self.list
            .iter()
            .any(|p| p.shown && matches!(&p.sel, Sel::Session(id) if id == session))
    }

    /// A new pane on a wot's empty draft.
    pub fn open(&mut self, bot: &str) -> PaneId {
        let id = PaneId(self.next);
        self.next += 1;
        self.list.push(Pane::new(id, bot));
        id
    }

    /// A new pane showing `session`.
    pub fn open_session(&mut self, bot: &str, session: &str) -> PaneId {
        let id = self.open(bot);
        if let Some(i) = self.index(id) {
            self.list[i].sel = Sel::Session(session.to_string());
        }
        id
    }

    /// Drop a pane and its draft/scroll state; its session keeps running. Never the main pane.
    pub fn remove(&mut self, id: PaneId) {
        if id == MAIN {
            return;
        }
        let Some(i) = self.index(id) else {
            return;
        };
        let was_focused = self.focused == i;
        self.list.remove(i);
        if self.focused > i {
            self.focused -= 1;
        } else if was_focused {
            self.focused = i.min(self.list.len() - 1);
        }
    }

    pub fn focus(&mut self, id: PaneId) {
        self.focused = self.index(id).unwrap_or(self.focused);
    }

    #[cfg(test)]
    pub fn contains(&self, id: PaneId) -> bool {
        self.index(id).is_some()
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.list.len()
    }

    /// The focused pane's id (`MAIN` for the chat section).
    #[cfg(test)]
    pub fn focused_id(&self) -> PaneId {
        self.list[self.focused].id
    }

    /// Put exactly `ids` on screen (tests).
    #[cfg(test)]
    pub fn show(&mut self, ids: &[PaneId]) {
        for pane in &mut self.list {
            pane.shown = ids.contains(&pane.id);
        }
    }

    /// Show or hide one pane (visibility managed one pane at a time).
    pub fn set_shown(&mut self, id: PaneId, shown: bool) {
        if let Some(i) = self.index(id)
            && self.list[i].shown != shown
        {
            self.list[i].shown = shown;
        }
    }

    pub fn awaits(&self, req: &str) -> bool {
        self.awaiting(req).is_some()
    }

    /// Only the main pane is left.
    pub fn close_tabs(&mut self) {
        self.list.truncate(1);
        self.focused = 0;
    }

    /// The pane that sent request `req` and waits for its answer.
    fn awaiting(&self, req: &str) -> Option<PaneId> {
        let waits = |p: &&Pane| {
            p.attach.awaits(req)
                || p.pending_chat_models
                    .as_ref()
                    .is_some_and(|(r, _)| r == req)
        };
        self.list.iter().find(waits).map(|p| p.id)
    }
}

impl Deref for State {
    type Target = Pane;
    fn deref(&self) -> &Pane {
        &self.panes.list[self.panes.at_hand()]
    }
}

impl DerefMut for State {
    fn deref_mut(&mut self) -> &mut Pane {
        let i = self.panes.at_hand();
        &mut self.panes.list[i]
    }
}

impl State {
    /// Run `f` with `id` as the pane at hand.
    pub(crate) fn within<R>(&mut self, id: PaneId, f: impl FnOnce(&mut State) -> R) -> R {
        let _scope = Scope::enter(id);
        f(self)
    }

    /// Run `f` in every pane, or only in those on screen; whether any call returned true.
    pub(crate) fn each_pane(
        &mut self,
        only_shown: bool,
        mut f: impl FnMut(&mut State) -> bool,
    ) -> bool {
        let mut any = false;
        for i in 0..self.panes.list.len() {
            let pane = &self.panes.list[i];
            if pane.shown || !only_shown {
                any |= self.within(pane.id, &mut f);
            }
        }
        any
    }

    /// Fold the answer to request `req` in the pane that waits for it.
    pub(crate) fn for_request<R>(&mut self, req: &str, f: impl FnOnce(&mut State) -> R) -> R {
        match self.panes.awaiting(req) {
            Some(id) => self.within(id, f),
            None => f(self),
        }
    }
}

/// The space a chat view has.
#[derive(Clone, Copy)]
pub(crate) struct Room {
    /// Height of a window that gives the main pane this much: what popups are sized by.
    pub win_h: f32,
    /// Window y of the chat's bottom edge.
    pub bottom: f32,
}

impl Room {
    pub fn window(win_h: f32) -> Room {
        Room {
            win_h,
            bottom: win_h - shell::INSET,
        }
    }

    /// A tab's content, `h` high and ending at window y `bottom`.
    pub fn tab(h: f32, bottom: f32) -> Room {
        Room {
            win_h: h + shell::HEADER_H + shell::STRIP_H + shell::INSET,
            bottom,
        }
    }
}

/// The chat of pane `id`.
pub(crate) fn view(s: &State, cx: &mut Cx<State>, id: PaneId, room: Room) -> El {
    let _scope = Scope::enter(id);
    col()
        .key(root_key(id))
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(chat_view(s, cx, room))
}

// ------------------------------------------------------------ event handlers

/// `f` as a press handler of the pane being built. Nothing happens once that pane is closed.
pub(crate) fn press_tx(f: impl Fn(&mut State, &mut Tx)) -> impl Fn(&mut State, &mut Tx) {
    let f = told(move |s: &mut State, (), tx: &mut Tx| f(s, tx));
    move |s, tx| f(s, (), tx)
}

/// [`press_tx`] for a press that needs no `Tx`.
pub(crate) fn press(f: impl Fn(&mut State)) -> impl Fn(&mut State) {
    let pane = here();
    move |s| match pane {
        None => f(s),
        Some(id) if s.panes.index(id).is_some() => s.within(id, |s| f(s)),
        Some(_) => {}
    }
}

/// [`press_tx`] for the handlers that are handed something to read: a key, files, the clipboard.
pub(crate) fn given<A: ?Sized, R: Default>(
    f: impl Fn(&mut State, &A, &mut Tx) -> R,
) -> impl Fn(&mut State, &A, &mut Tx) -> R {
    let pane = here();
    move |s, a, tx| match pane {
        None => f(s, a, tx),
        Some(id) if s.panes.index(id).is_some() => s.within(id, |s| f(s, a, tx)),
        Some(_) => R::default(),
    }
}

/// [`press_tx`] for the handlers that are told something: a layout rect, a hover, a drop.
pub(crate) fn told<A>(f: impl Fn(&mut State, A, &mut Tx)) -> impl Fn(&mut State, A, &mut Tx) {
    let pane = here();
    move |s, a, tx| match pane {
        None => f(s, a, tx),
        Some(id) if s.panes.index(id).is_some() => s.within(id, |s| f(s, a, tx)),
        Some(_) => {}
    }
}

/// The text a field of the pane being built edits.
pub(crate) fn field(
    f: impl Fn(&mut Pane) -> Option<&mut TextEdit> + 'static,
) -> impl Fn(&mut State) -> &mut TextEdit {
    let pane = here();
    move |s| {
        let i = match pane {
            None => Some(s.panes.at_hand()),
            Some(id) => s.panes.index(id),
        };
        let Panes { list, lost, .. } = &mut s.panes;
        i.and_then(|i| f(&mut list[i])).unwrap_or(lost)
    }
}

// ------------------------------------------------------------ element keys

/// `None` for the main pane, whose keys stand alone: it is never on screen with another.
fn prefix() -> Option<PaneId> {
    here().filter(|id| *id != MAIN)
}

/// Key of a pane's root element.
pub(crate) fn root_key(id: PaneId) -> String {
    format!("pane/{}", id.0)
}

/// A key that names one element in the whole window: scrollers, memoized rows.
pub(crate) fn key(key: String) -> String {
    match prefix() {
        Some(id) => format!("{}/{key}", root_key(id)),
        None => key,
    }
}

/// Move keyboard focus to an element of the pane at hand.
pub(crate) fn focus(s: &State, tx: &mut Tx, key: &str) {
    match s.id {
        MAIN => tx.focus(key, false),
        id => tx.focus_in(root_key(id), key, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    const W: f32 = 1280.0;
    const H: f32 = 800.0;

    /// Two panes next to each other, on sessions `left` and `right`.
    fn side_by_side(left: &str, right: &str) -> (Runtime<State>, PaneId, PaneId) {
        let mut s = demo_state();
        let ids = [left, right].map(|session| {
            let id = s.panes.open("default");
            s.within(id, |s| s.sel = Sel::Session(session.into()));
            id
        });
        s.panes.show(&ids);
        s.panes.focus(ids[0]);
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let build = |s: &State, cx: &mut Cx<State>| {
            let mut root = row().key("root").w_full().h_full();
            for pane in s.panes.list.iter().filter(|p| p.shown) {
                let chat = view(s, cx, pane.id, Room::tab(H, H));
                root = root.child(
                    col()
                        .key(pane.id.0.to_string())
                        .w(W / 2.0)
                        .h_full()
                        .child(chat),
                );
            }
            root
        };
        let mut r = Runtime::new(s, build, (W, H), env);
        r.poll = Some(poll);
        frames(&mut r, 30);
        (r, ids[0], ids[1])
    }

    fn frames(r: &mut Runtime<State>, n: usize) {
        for _ in 0..n {
            r.frame(1.0 / 60.0);
        }
    }

    fn rect(r: &Runtime<State>, right: bool, key: &str) -> [f32; 4] {
        r.elements()
            .into_iter()
            .find(|e| {
                e.key.as_deref() == Some(key) && !e.exiting && (e.rect[0] >= W / 2.0) == right
            })
            .unwrap_or_else(|| panic!("{key} missing, right: {right}"))
            .rect
    }

    fn click(r: &mut Runtime<State>, right: bool, key: &str) {
        let [x, y, w, h] = rect(r, right, key);
        r.pointer_down(x + w / 2.0, y + h / 2.0);
        r.pointer_up(x + w / 2.0, y + h / 2.0);
        frames(r, 20);
    }

    fn type_text(r: &mut Runtime<State>, text: &str) {
        for ch in text.chars() {
            r.key(KeyEvent {
                key: Key::Text(ch.to_string()),
                mods: rune::Mods::default(),
            });
        }
        frames(r, 2);
    }

    fn pane(r: &Runtime<State>, id: PaneId) -> &Pane {
        &r.state.panes.list[r.state.panes.index(id).expect("open pane")]
    }

    /// Long settled history in the demo session.
    fn long_history(r: &mut Runtime<State>, turns: usize) {
        r.update(|s, _| {
            let ses = s.session_mut("demo-launch").expect("demo session");
            ses.items = (0..turns)
                .map(|i| Item::User {
                    key: format!("msg/u{i}"),
                    turn: format!("u{i}"),
                    text: format!("question {i}"),
                    reactions: Vec::new(),
                })
                .collect();
            ses.visible_from = turns / 2;
            ses.approvals.clear();
            ses.secrets.clear();
            ses.status = "idle".into();
            ses.streaming_turn = None;
            ses.tool_cache = None;
        });
        frames(r, 60);
    }

    #[test]
    fn the_same_chat_twice_has_two_composers() {
        let (mut r, a, b) = side_by_side("demo-launch", "demo-launch");
        long_history(&mut r, 2);
        click(&mut r, false, "composer");
        type_text(&mut r, "left");
        click(&mut r, true, "composer");
        type_text(&mut r, "right");
        assert_eq!(pane(&r, a).draft.text, "left");
        assert_eq!(pane(&r, b).draft.text, "right");

        // The left send button sends the left draft, whichever pane has the focus.
        r.update(|s, _| s.panes.focus(b));
        frames(&mut r, 2);
        click(&mut r, false, "composer-slot-send");
        assert_eq!(pane(&r, a).draft.text, "");
        assert_eq!(pane(&r, b).draft.text, "right");
    }

    #[test]
    fn a_menu_opens_in_its_own_pane() {
        let (mut r, a, b) = side_by_side("demo-launch", "demo-launch");
        click(&mut r, true, "composer-model-label");
        assert!(pane(&r, a).expanded.is_empty());
        assert!(!pane(&r, b).expanded.is_empty());
        click(&mut r, true, "composer-model-label");
        assert!(
            pane(&r, b).expanded.is_empty(),
            "its button closes it again"
        );
    }

    #[test]
    fn the_same_chat_twice_scrolls_apart_and_keeps_its_place() {
        let (mut r, a, b) = side_by_side("demo-launch", "demo-launch");
        long_history(&mut r, 120);
        let scroller = |id: PaneId| format!("{}/messages/demo-launch", root_key(id));
        let offset =
            |r: &Runtime<State>, id| r.scroll_offset_f64(&scroller(id)).expect("scroller").1;
        let bottom = offset(&r, b);
        let (x, y) = r.find(&scroller(a)).expect("left transcript");
        r.wheel(x, y, 500.0);
        frames(&mut r, 90);
        assert!(offset(&r, a) < bottom - 300.0);
        assert_eq!(offset(&r, b), bottom, "the other pane did not move");

        // Earlier messages loaded from the right pane leave the left reader where they were.
        let first = format!("{}/urow/msg/u60", root_key(a));
        let y_of = |r: &Runtime<State>| {
            let all = r.elements();
            all.iter()
                .find(|e| e.key.as_deref() == Some(&first))
                .expect("first row")
                .rect[1]
        };
        let before = y_of(&r);
        r.update(|s, tx| s.within(b, |s| expand_earlier(s, tx)));
        frames(&mut r, 120);
        assert_eq!(
            r.state
                .session("demo-launch")
                .expect("session")
                .visible_from,
            0
        );
        assert!((y_of(&r) - before).abs() < 1.5, "{before} -> {}", y_of(&r));
        assert!(
            r.scroll_pinned(&scroller(b)) == Some(true),
            "the right pane is still at the end"
        );
    }

    #[test]
    fn a_new_chat_opens_where_it_was_sent_from() {
        let (mut r, a, b) = side_by_side("demo-launch", "demo-launch");
        r.update(|s, _| {
            s.within(b, |s| {
                s.sel = Sel::Draft;
                attachments::hold(s, "r1", &[]);
            });
            s.panes.focus(a);
            let created = serde_json::json!({
                "type": "session_created", "req_id": "r1", "session": "new-chat",
            });
            apply_message(s, &created);
            let other = serde_json::json!({
                "type": "session_created", "req_id": "r2", "session": "someone-else",
            });
            apply_message(s, &other);
        });
        assert!(pane(&r, a).sel == Sel::Session("demo-launch".into()));
        assert!(pane(&r, b).sel == Sel::Session("new-chat".into()));
    }

    #[test]
    fn an_event_for_a_closed_pane_does_nothing() {
        let mut s = demo_state();
        let id = s.panes.open("default");
        let handler = {
            let _scope = Scope::enter(id);
            press(|s: &mut State| s.draft = TextEdit::new("late"))
        };
        s.panes.close_tabs();
        handler(&mut s);
        assert_eq!(s.draft.text, "");
    }
}
