//! What the wot is doing right now, in two pieces:
//!
//! - the **activity panel**: one collapsible card sitting on the composer's top edge with the
//!   wot's todo list and the sub-agents started from this chat;
//! - the **agent window**: a floating, draggable window with one sub-agent's live transcript.
//!
//! Todos come from `todos_updated` / the snapshot; sub-agents are the `runs` rows whose
//! `parent_session` is the open chat (cron job runs have no parent and stay on the Jobs page).
//! The window subscribes to the run's session only while it is open, replaying from the first
//! event because snapshots carry no tool calls.
use crate::jobs_page::RunRow;
use crate::*;
use rune::{Drag, Phase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TodoState {
    Pending,
    InProgress,
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Todo {
    pub text: String,
    pub state: TodoState,
}

/// The floating window: the run as last seen, and where the user dragged it.
#[derive(Clone, Debug, Default)]
pub(crate) struct AgentWindow {
    pub run: Option<RunRow>,
    /// Top-left in window points; `None` until dragged. Kept across openings.
    pub pos: Option<(f32, f32)>,
}

/// Rows of a `todos` array (snapshot field or `todos_updated` event); unknown states read as
/// pending.
pub(crate) fn parse_todos(v: &serde_json::Value) -> Vec<Todo> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|t| Todo {
            text: get_str(t, "text"),
            state: match get_str(t, "status").as_str() {
                "done" => TodoState::Done,
                "in_progress" => TodoState::InProgress,
                _ => TodoState::Pending,
            },
        })
        .collect()
}

/// Whether a user-role message is an automatic report, not the user (mirrors the daemon's fold).
pub(crate) fn is_delivery(text: &str) -> bool {
    ["[Background task", "[Sub-agent", "[Phone pairing"]
        .iter()
        .any(|p| text.starts_with(p))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeliveryKind {
    SubAgent,
    Task,
    Phone,
}

/// An automatic report, split into its header and body.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Delivery<'a> {
    pub kind: DeliveryKind,
    /// Empty when there is nothing to name (a pairing that failed).
    pub name: &'a str,
    pub status: &'a str,
    pub body: &'a str,
}

/// Reads the daemon's `[Sub-agent "name" finished: status]` and
/// `[Background task "name" (id) finished: status]` headers, and its one-paragraph
/// `[Phone pairing status: text]`. Anything else is `None` and stays an ordinary message.
pub(crate) fn parse_delivery(text: &str) -> Option<Delivery<'_>> {
    if let Some(rest) = text.strip_prefix("[Phone pairing ") {
        let (status, body) = rest.strip_suffix(']')?.split_once(": ")?;
        return matches!(status, "done" | "failed" | "expired").then_some(Delivery {
            kind: DeliveryKind::Phone,
            name: "",
            status,
            body: body.trim(),
        });
    }
    let (sub_agent, rest) = match text.strip_prefix("[Sub-agent \"") {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix("[Background task \"")?),
    };
    let (head, body) = rest.split_once("]\n").or_else(|| {
        // No output at all: the header is the whole message.
        Some((rest.strip_suffix(']')?, ""))
    })?;
    let (who, status) = head.rsplit_once(" finished: ")?;
    let name = if sub_agent {
        who.strip_suffix('"')?
    } else {
        who.rsplit_once("\" (")?.0
    };
    Some(Delivery {
        kind: if sub_agent {
            DeliveryKind::SubAgent
        } else {
            DeliveryKind::Task
        },
        name,
        status,
        body: body.trim(),
    })
}

impl Delivery<'_> {
    fn failed(&self) -> bool {
        match self.kind {
            DeliveryKind::SubAgent | DeliveryKind::Phone => self.status == "failed",
            DeliveryKind::Task => !matches!(self.status, "exited 0" | "killed"),
        }
    }

    /// What happened, in plain words: "Subagent response", "Background task finished", ...
    pub(crate) fn title(&self) -> &'static str {
        use DeliveryKind::{Phone, SubAgent, Task};
        match (self.kind, self.status) {
            (Phone, "done") => "Phone paired",
            (Phone, "failed") => "Phone pairing failed",
            (Phone, _) => "Phone pairing code ran out",
            (SubAgent, "failed") => "Subagent failed",
            (SubAgent, "blocked") => "Subagent needs approval",
            (SubAgent, "incomplete") => "Subagent did not finish",
            (SubAgent, "cancelled") => "Subagent stopped",
            (SubAgent, _) => "Subagent response",
            (Task, "killed") => "Background task stopped",
            (Task, "timed out") => "Background task timed out",
            (Task, _) if self.failed() => "Background task failed",
            (Task, _) => "Background task finished",
        }
    }
}

/// A report in the chat: a centred divider naming it, with a button that opens the text below.
pub(crate) fn delivery_view(s: &State, key: &str, d: &Delivery<'_>) -> El {
    let toggle = delivery_key(key);
    let open = s.expanded.contains(&toggle);
    let rule = |side: &str| {
        el().key(format!("delivery-rule-{side}/{key}"))
            .grow(1.0)
            .min_w(24.0)
            .h(1.0)
            .fill(c(BORDER2))
    };
    let mut line = row()
        .key(format!("delivery-line/{key}"))
        .w_full()
        .gap(12.0)
        .center_y()
        .child(rule("l"))
        .child(
            text(d.title().to_string())
                .key(format!("delivery-title/{key}"))
                .font(body(13.0, 500.0))
                .color(c(if d.failed() { RED } else { TEXT2 }))
                .shrink_by(0.0),
        )
        .child(
            text(d.name.to_string())
                .key(format!("delivery-name/{key}"))
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if !d.body.is_empty() {
        let word = if open { "Hide" } else { "View" };
        line = line.child(
            el().key(format!("delivery-toggle/{key}"))
                .role("button")
                .label(format!(
                    "{word} {}",
                    if d.name.is_empty() { d.title() } else { d.name }
                ))
                .h(24.0)
                .px(10.0)
                .center()
                .radius(R_CHIP)
                .border(1.0, c(BORDER2))
                .hover_fill(c(SURFACE2))
                .shrink_by(0.0)
                .press_scale(0.97)
                .preserve_focus_on_press(true)
                .motion(motion::SNAP)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .on_press(pane::press(move |st: &mut State| {
                    toggle_expanded_key(st, &toggle);
                }))
                .child(
                    text(word.to_string())
                        .font(body(12.5, 600.0))
                        .color(c(TEXT2)),
                ),
        );
    }
    let mut out = col()
        .key(key.to_string())
        .w_full()
        .gap(12.0)
        .motion(motion::REFLOW)
        .transition(enter_snap())
        .enter_in_instant()
        .child(line.child(rule("r")));
    if open && !d.body.is_empty() {
        // An agent writes markdown; a command's output is shown as it came.
        let content = if d.kind == DeliveryKind::SubAgent {
            markdown::render_markdown_parsed(
                &s.md_parsed(key, d.body),
                &crate::chat_md(s, s.cur(), key),
            )
        } else {
            wrap_text(
                &format!("delivery-wrap/{key}"),
                d.body,
                c(TEXT2),
                body(13.0, 400.0),
                None,
            )
        };
        out = out.child(
            col()
                .key(format!("delivery-body/{key}"))
                .w_full()
                .max_w(640.0)
                .child(content),
        );
    }
    row().key(format!("urow/{key}")).w_full().child(out)
}

/// `State::expanded` key of a report whose text is open.
pub(crate) fn delivery_key(item_key: &str) -> String {
    format!("delivery/{item_key}")
}

/// A real user message arrived: a finished todo list goes away, and with no sub-agent still
/// running so do the finished ones.
pub(crate) fn on_user_message(ses: &mut Session, text: &str, at_ms: i64, agents_running: bool) {
    if is_delivery(text) {
        return;
    }
    if ses.todos.iter().all(|t| t.state == TodoState::Done) {
        ses.todos.clear();
    }
    if !agents_running {
        ses.agents_since = at_ms;
    }
}

pub(crate) fn has_running_agents(s: &State, session_id: &str) -> bool {
    s.jobs
        .runs
        .iter()
        .any(|r| r.status == "running" && r.parent_session.as_deref() == Some(session_id))
}

/// What the user closed in the panel, oldest first: `run:<id>` and `todos:<session>:<hash>`.
/// View state only (the wot and its sub-agents carry on), kept in `desktop.json` so a closed
/// list does not return with the next app start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Closed(Vec<String>);

impl Closed {
    const KEEP: usize = 300;

    pub fn load_at(path: &std::path::Path) -> Self {
        let map = read_desktop_map(path);
        let rows = map.get("activity_closed").and_then(|v| v.as_array());
        Self(
            rows.into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
        )
    }

    fn save_at(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut map = read_desktop_map(path);
        map.insert("activity_closed".to_string(), serde_json::json!(self.0));
        write_desktop_map(path, &map)
    }

    fn has(&self, key: &str) -> bool {
        self.0.iter().any(|k| k == key)
    }

    fn add(&mut self, key: String) {
        if !self.has(&key) {
            self.0.push(key);
        }
        let extra = self.0.len().saturating_sub(Self::KEEP);
        self.0.drain(..extra);
    }
}

fn run_key(run: &RunRow) -> String {
    format!("run:{}", run.id)
}

/// Names a list by its items, not their states: ticking one off must not bring a closed list
/// back, while a changed list is news.
fn todos_key(session_id: &str, todos: &[Todo]) -> String {
    let texts: Vec<&str> = todos.iter().map(|t| t.text.as_str()).collect();
    format!("todos:{session_id}:{:x}", hash_str(&texts.join("\n")))
}

/// Which `×` was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Close {
    Todos,
    /// Only the finished ones: a running agent stays in view.
    FinishedAgents,
    /// The whole panel, running agents included (they keep running).
    All,
}

fn close(s: &mut State, what: Close) {
    let Some(ses) = s.cur() else { return };
    let mut keys = Vec::new();
    if what != Close::FinishedAgents && !ses.todos.is_empty() {
        keys.push(todos_key(&ses.id, &ses.todos));
    }
    if what != Close::Todos {
        keys.extend(
            panel_runs(s, ses)
                .into_iter()
                .filter(|r| what == Close::All || r.status != "running")
                .map(run_key),
        );
    }
    for key in keys {
        s.activity_closed.add(key);
    }
    if cfg!(test) || rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some() {
        return;
    }
    let _ = s.activity_closed.save_at(&desktop_config_path());
}

/// The list to show: empty once closed, until its items change.
fn panel_todos<'a>(s: &State, ses: &'a Session) -> &'a [Todo] {
    if s.activity_closed.has(&todos_key(&ses.id, &ses.todos)) {
        &[]
    } else {
        &ses.todos
    }
}

/// Sub-agents the panel lists, oldest first: running ones, and finished ones until the next
/// user message, minus those the user closed.
fn panel_runs<'a>(s: &'a State, ses: &Session) -> Vec<&'a RunRow> {
    let mut runs: Vec<&RunRow> = s
        .jobs
        .runs
        .iter()
        .filter(|r| r.parent_session.as_deref() == Some(ses.id.as_str()))
        .filter(|r| r.status == "running" || r.started_ms >= ses.agents_since)
        .filter(|r| !s.activity_closed.has(&run_key(r)))
        .collect();
    runs.sort_by_key(|r| r.started_ms);
    runs
}

/// The run's name, falling back to the first line of its task.
fn run_title(run: &RunRow) -> String {
    let name = run.name.trim();
    if !name.is_empty() {
        return name.to_string();
    }
    run.task
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("sub-agent")
        .to_string()
}

fn model_label(run: &RunRow) -> Option<String> {
    run.model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(|m| model_display_name(m, None))
}

/// `high · 42% context · 1m 31s`, leaving out what is not known.
fn run_meta(run: &RunRow) -> String {
    let mut parts = Vec::new();
    if let Some(e) = run
        .effort
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        parts.push(e.to_ascii_lowercase());
    }
    if let Some(p) = run.context_pct.filter(|p| p.is_finite()) {
        parts.push(format!("{}% context", p.max(0.0).round() as i64));
    }
    parts.push(jobs_page::duration_str(run.started_ms, run.finished_ms));
    parts.join(" · ")
}

/// Word for a run that did not simply succeed.
fn status_word(status: &str) -> Option<(&'static str, &'static str)> {
    match status {
        "failed" => Some(("Failed", RED)),
        "blocked" => Some(("Needs approval", AMBER)),
        "incomplete" => Some(("Incomplete", AMBER)),
        "cancelled" => Some(("Stopped", TEXT3)),
        _ => None,
    }
}

fn spinner(key: &str, colour: Color) -> El {
    let el = icons::icon(key, icons::Icon::LoaderCircle, 14.0, colour);
    if ambient_animations() {
        el.looping(LoopSpec::rotation(1.0).fps(30.0))
    } else {
        el
    }
}

fn glyph_slot(key: &str, icon: El) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .center()
        .shrink_by(0.0)
        .child(icon)
}

fn run_glyph(key: &str, status: &str, accent: Color) -> El {
    let inner = format!("{key}-icon");
    let icon = match status {
        "running" => spinner(&inner, accent),
        "succeeded" => icons::icon(&inner, icons::Icon::Check, 14.0, c(GREEN_OK)),
        "blocked" | "incomplete" => icons::icon(&inner, icons::Icon::Clock, 14.0, c(AMBER)),
        "failed" => icons::icon(&inner, icons::Icon::X, 14.0, c(RED)),
        _ => icons::icon(&inner, icons::Icon::X, 14.0, c(TEXT3)),
    };
    glyph_slot(key, icon)
}

fn badge(key: String, label: String) -> El {
    el().key(key)
        .h(20.0)
        .px(7.0)
        .center()
        .radius(R_INNER)
        .fill(c(SURFACE2))
        .max_w(150.0)
        .shrink()
        .min_w(0.0)
        .child(
            text(label)
                .font(body(12.0, 500.0))
                .color(c(TEXT2))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

fn todo_row(i: usize, t: &Todo, live: bool, accent: Color) -> El {
    let icon_key = format!("activity-todo-icon/{i}");
    let (icon, fg, weight) = match t.state {
        TodoState::Done => (
            icons::icon(&icon_key, icons::Icon::Check, 14.0, c(TEXT3)),
            TEXT3,
            400.0,
        ),
        TodoState::InProgress if live => (spinner(&icon_key, accent), TEXT, 500.0),
        TodoState::InProgress => (
            icons::icon(&icon_key, icons::Icon::Circle, 14.0, accent),
            TEXT,
            500.0,
        ),
        TodoState::Pending => (
            icons::icon(&icon_key, icons::Icon::Circle, 14.0, c(TEXT3)),
            TEXT2,
            400.0,
        ),
    };
    row()
        .key(format!("activity-todo/{i}"))
        .w_full()
        .h(28.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .child(glyph_slot(&format!("activity-todo-glyph/{i}"), icon))
        .child(
            text(t.text.clone())
                .key(format!("activity-todo-text/{i}"))
                .font(body(13.0, weight))
                .color(c(fg))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

fn agent_row(run: &RunRow, open: bool, accent: Color) -> El {
    let id = &run.id;
    let title = run_title(run);
    let pressed = run.clone();
    let mut el = row()
        .key(format!("activity-agent/{id}"))
        .role("button")
        .label(format!("Show what {title} is doing"))
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(R_CHIP)
        .shrink_by(0.0)
        .hover_fill(c(SURFACE2))
        .motion(motion::SNAP)
        .preserve_focus_on_press(true)
        .on_press(pane::press(move |st: &mut State| {
            if st
                .agent_window
                .run
                .as_ref()
                .is_some_and(|r| r.id == pressed.id)
            {
                close_window(st);
            } else {
                open_window(st, pressed.clone());
            }
        }))
        .child(run_glyph(
            &format!("activity-agent-glyph/{id}"),
            &run.status,
            accent,
        ))
        .child(
            text(title)
                .key(format!("activity-agent-title/{id}"))
                .font(body(13.0, 500.0))
                .color(c(TEXT))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(jobs_page::duration_str(run.started_ms, run.finished_ms))
                .key(format!("activity-agent-time/{id}"))
                .font(body(13.0, 400.0).features("'tnum' 1"))
                .color(c(TEXT3))
                .shrink_by(0.0),
        )
        .child(el().key(format!("activity-agent-gap/{id}")).grow(1.0));
    if let Some((word, colour)) = status_word(&run.status) {
        el = el.child(
            text(word.to_string())
                .key(format!("activity-agent-status/{id}"))
                .font(body(12.5, 500.0))
                .color(c(colour))
                .shrink_by(0.0),
        );
    }
    if let Some(model) = model_label(run) {
        el = el.child(badge(format!("activity-agent-model/{id}"), model));
    }
    el.child(icons::icon(
        &format!("activity-agent-open/{id}"),
        icons::Icon::ChevronRight,
        14.0,
        c(if open { TEXT } else { TEXT3 }),
    ))
}

fn collapse_key(session_id: &str) -> String {
    format!("activity-collapsed/{session_id}")
}

/// Share of the todo list that is done, as a small ring. Neither state is an animation: it moves
/// when an item is ticked off.
fn progress_ring(done: usize, total: usize, accent: Color) -> El {
    let share = done as f32 / total.max(1) as f32;
    let ring = el()
        .key("activity-ring")
        .size(16.0, 16.0)
        .center()
        .radius(8.0)
        .shrink_by(0.0);
    let ring = if done == 0 {
        ring.fill(c(BORDER3))
    } else if done == total {
        ring.fill(accent)
    } else {
        ring.conic_gradient(
            [0.5, 0.5],
            0.0,
            [
                (0.0, accent),
                (share, accent),
                (share, c(BORDER3)),
                (1.0, c(BORDER3)),
            ],
        )
    };
    ring.child(
        el().key("activity-ring-hole")
            .size(11.0, 11.0)
            .radius(5.5)
            .fill(c(SURFACE)),
    )
}

/// `1 agent running`, or `3 agents finished` once none is.
fn agents_label(runs: &[&RunRow]) -> String {
    let running = runs.iter().filter(|r| r.status == "running").count();
    let (n, word) = if running > 0 {
        (running, "running")
    } else {
        (runs.len(), "finished")
    };
    let noun = if n == 1 { "agent" } else { "agents" };
    format!("{n} {noun} {word}")
}

/// Header contents: ring + count (+ the step in progress while the list is hidden), a separator,
/// then the sub-agent count.
fn header(todos: &[Todo], runs: &[&RunRow], collapsed: bool, accent: Color) -> El {
    let mut line = row()
        .key("activity-summary")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y();
    let font = |weight| body(13.0, weight).features("'tnum' 1");
    if !todos.is_empty() {
        let done = todos.iter().filter(|t| t.state == TodoState::Done).count();
        line = line.child(progress_ring(done, todos.len(), accent)).child(
            text(format!("{done}/{}", todos.len()))
                .key("activity-count")
                .font(font(500.0))
                .color(c(TEXT2))
                .shrink_by(0.0),
        );
        if collapsed && let Some(t) = todos.iter().find(|t| t.state == TodoState::InProgress) {
            line = line.child(
                text(t.text.clone())
                    .key("activity-current")
                    .font(font(500.0))
                    .color(c(TEXT))
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            );
        }
        if !runs.is_empty() {
            line = line.child(
                el().key("activity-separator")
                    .size(1.0, 14.0)
                    .mx(4.0)
                    .fill(c(BORDER3))
                    .shrink_by(0.0),
            );
        }
    }
    if !runs.is_empty() {
        line = line.child(
            text(agents_label(runs))
                .key("activity-agent-count")
                .font(font(500.0))
                .color(c(TEXT2))
                .shrink_by(0.0),
        );
    }
    line
}

fn close_button(key: &str, label: &str, what: Close) -> El {
    window_button(
        key,
        label,
        icons::icon(&format!("{key}-icon"), icons::Icon::X, 14.0, c(TEXT3)),
        move |st: &mut State| close(st, what),
    )
}

/// `Todos` / `Agents` over a section, with its own close button.
fn section_head(key: &str, label: &str, button: Option<El>) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .h(28.0)
        .pl(14.0)
        .pr(8.0)
        .center_y()
        .shrink_by(0.0)
        .child(
            text(label.to_string())
                .font(body(12.5, 500.0))
                .color(c(TEXT3))
                .grow(1.0),
        )
        .children(button)
}

/// The panel, narrower than the composer it sits on. `None` (no element, no reserved space) with
/// nothing to show.
pub(crate) fn panel(s: &State, win_h: f32) -> Option<El> {
    let ses = s.cur()?;
    let runs = panel_runs(s, ses);
    let todos = panel_todos(s, ses);
    if todos.is_empty() && runs.is_empty() {
        return None;
    }
    let accent = session_accent_color(s, ses);
    let key = collapse_key(&ses.id);
    let collapsed = s.expanded.contains(&key);
    let header_label = if collapsed {
        "Show activity"
    } else {
        "Hide activity"
    };
    let mut card = attached_card(col())
        .key("activity-panel")
        .motion(motion::REFLOW)
        .child(
            row()
                .key("activity-header")
                .role("button")
                .label(header_label.to_string())
                .help(header_label)
                .help_above()
                .w_full()
                .h(36.0)
                .pl(14.0)
                .pr(8.0)
                .gap(8.0)
                .center_y()
                .preserve_focus_on_press(true)
                .on_press(pane::press(move |st: &mut State| {
                    toggle_expanded_key(st, &key);
                }))
                .child(header(todos, &runs, collapsed, accent))
                .child(centre_chevron("activity-chevron", !collapsed))
                .child(close_button("activity-close", "Close panel", Close::All)),
        );
    if !collapsed {
        let mut list = col().key("activity-list").w_full().pb(8.0);
        let live = ses.status == "running";
        if !todos.is_empty() {
            list = list.child(section_head(
                "activity-todos-head",
                "Todos",
                Some(close_button(
                    "activity-close-todos",
                    "Close todos",
                    Close::Todos,
                )),
            ));
        }
        for (i, t) in todos.iter().enumerate() {
            list = list.child(todo_row(i, t, live, accent));
        }
        if !todos.is_empty() && !runs.is_empty() {
            list = list.child(
                el().key("activity-divider-row")
                    .w_full()
                    .px(14.0)
                    .py(6.0)
                    .shrink_by(0.0)
                    .child(hairline_el("activity-divider", BORDER2)),
            );
        }
        if !runs.is_empty() {
            // Nothing to clear while every agent is still running.
            let clear = runs.iter().any(|r| r.status != "running").then(|| {
                close_button(
                    "activity-close-agents",
                    "Clear finished agents",
                    Close::FinishedAgents,
                )
            });
            list = list.child(section_head("activity-agents-head", "Agents", clear));
            let open = s.agent_window.run.as_ref().map(|r| r.id.as_str());
            let mut agents = col().key("activity-agents").w_full().px(6.0).shrink_by(0.0);
            for run in runs {
                agents = agents.child(agent_row(run, open == Some(run.id.as_str()), accent));
            }
            list = list.child(agents);
        }
        card = card.child(
            col()
                .key("activity-scroll")
                .w_full()
                .max_h((win_h * 0.35).clamp(96.0, 280.0))
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
        );
    }
    Some(attached_row("activity-row", card))
}

// ------------------------------------------------------------ agent window

const WINDOW_W: f32 = 420.0;
const WINDOW_H: f32 = 480.0;
const WINDOW_MARGIN: f32 = 12.0;

fn window_session(s: &State) -> Option<String> {
    s.agent_window.run.as_ref()?.session.clone()
}

pub(crate) fn open_window(s: &mut State, run: RunRow) {
    close_window(s);
    // A transcript left over from the main view has no early tool calls: load it afresh.
    if let Some(id) = &run.session {
        s.subscribed.remove(id);
    }
    s.agent_window.run = Some(run);
    // `sync_window` subscribes on the next poll.
}

pub(crate) fn close_window(s: &mut State) {
    let session = window_session(s);
    s.agent_window.run = None;
    let Some(id) = session else { return };
    // Demo rows are local, and a transcript open as the main chat is not ours to drop.
    if s.demo || s.sel == Sel::Session(id.clone()) {
        return;
    }
    if s.subscribed.remove(&id) && s.connected {
        let _ = send_op(
            s,
            serde_json::json!({ "type": "unsubscribe", "session": id }),
        );
    }
    s.sessions.retain(|x| x.id != id);
}

/// Per poll: follow the run's row, close when its chat is no longer open, and (re)subscribe to
/// its transcript, also after a reconnect. Returns whether anything visible changed.
pub(crate) fn sync_window(s: &mut State) -> bool {
    let Some(run) = &s.agent_window.run else {
        return false;
    };
    let parent_open =
        matches!(&s.sel, Sel::Session(id) if run.parent_session.as_deref() == Some(id.as_str()));
    if !parent_open {
        close_window(s);
        return true;
    }
    if let Some(latest) = s.jobs.runs.iter().find(|r| r.id == run.id) {
        let latest = latest.clone();
        s.agent_window.run = Some(latest);
    }
    let Some(run) = &s.agent_window.run else {
        return false;
    };
    let Some(id) = run.session.clone() else {
        return false;
    };
    let bot = run.bot.clone();
    if s.connected && !s.demo && !(s.subscribed.contains(&id) && s.session(&id).is_some()) {
        s.sessions.retain(|x| x.id != id);
        s.sessions.push(Session {
            id: id.clone(),
            bot,
            kind: Some("sub".into()),
            status: "idle".into(),
            ..Default::default()
        });
        s.subscribed.insert(id.clone());
        let _ = send_op(
            s,
            serde_json::json!({ "type": "subscribe", "session": id, "since_seq": 0 }),
        );
        return true;
    }
    // A long run only builds rows for its tail.
    if let Some(ses) = s.session_mut(&id)
        && ses.items.len() > ses.visible_from + 2 * TRANSCRIPT_WINDOW_ITEMS
    {
        ses.visible_from = transcript_window_start(&ses.items, TRANSCRIPT_WINDOW_ITEMS)
            .max(ses.items.len() - TRANSCRIPT_WINDOW_ITEMS);
        return true;
    }
    false
}

fn window_button(key: &str, label: &str, icon: El, on_press: impl Fn(&mut State) + 'static) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
        .help_above()
        .size(28.0, 28.0)
        .center()
        .radius(R_CHIP)
        .hover_fill(c(SURFACE2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .preserve_focus_on_press(true)
        .on_press(pane::press(on_press))
        .shrink_by(0.0)
        .child(icon)
}

/// The transcript rows, with the same builders as the chat so steps look and expand the same.
fn window_rows(s: &State, ses: &Session, accent: &str, motion_allowed: bool) -> El {
    let mut rows = col().key("agent-window-rows").w_full().gap(10.0);
    let vis = window_from(ses);
    if vis > 0 {
        rows = rows.child(
            text("Earlier steps are in the full transcript.".to_string())
                .key("agent-window-earlier")
                .font(body(12.5, 400.0))
                .color(c(TEXT3)),
        );
    }
    let none = HashSet::new();
    let mut meta = HashMap::new();
    for it in &ses.items[vis..] {
        if let Item::Tool { call, label, .. } = it {
            meta.insert(call.clone(), tool_group::tool_meta(label));
        }
    }
    let groups = tool_group::window_groups(ses, &none, &meta);
    // The first message is the task, shown above the rows.
    let mut idx = if vis == 0 && matches!(ses.items.first(), Some(Item::User { .. })) {
        1
    } else {
        vis
    };
    while idx < ses.items.len() {
        if let Some(info) = groups.get(&idx) {
            rows = rows.child(tool_group::memo_tool_group(
                s,
                ses,
                info,
                accent,
                motion_allowed,
            ));
            idx = info.end;
        } else {
            rows = rows.child(memo_transcript_row(s, ses, idx, idx - vis));
            idx += 1;
        }
    }
    if ses.status == "running" {
        rows = rows.child(thinking_row(if ses.streaming_turn.is_some() {
            "Writing"
        } else {
            "Working"
        }));
    }
    rows
}

pub(crate) fn window(s: &State, win_w: f32, win_h: f32, motion_allowed: bool) -> Option<El> {
    let run = s.agent_window.run.as_ref()?;
    let ses = run.session.as_deref().and_then(|id| s.session(id));
    let accent_hex = s.bot(&run.bot).map(|b| b.look.light.as_str()).unwrap_or("");
    let accent = accent_color(accent_hex);
    let w = WINDOW_W.min(win_w - 2.0 * WINDOW_MARGIN);
    let h = WINDOW_H.min(win_h - 2.0 * WINDOW_MARGIN);
    let max_x = (win_w - w - WINDOW_MARGIN).max(WINDOW_MARGIN);
    let max_y = (win_h - h - WINDOW_MARGIN).max(WINDOW_MARGIN);
    let (x, y) = s.agent_window.pos.unwrap_or((max_x, 64.0));
    // Clamped here, not when dragging, so a smaller app window can never strand it.
    let (x, y) = (x.clamp(WINDOW_MARGIN, max_x), y.clamp(WINDOW_MARGIN, max_y));

    let running = run.status == "running";
    let mut head = row()
        .key("agent-window-header")
        .w_full()
        .h(44.0)
        .pl(14.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .on_drag(move |st: &mut State, d: &mut Drag, _tx: &mut Tx| {
            if matches!(d.phase, Phase::Move) {
                st.agent_window.pos = Some((
                    (d.data_xy[0] + d.dx).clamp(WINDOW_MARGIN, max_x),
                    (d.data_xy[1] + d.dy).clamp(WINDOW_MARGIN, max_y),
                ));
            } else if matches!(d.phase, Phase::Down) {
                d.data_xy = [x, y];
            }
        })
        .child(run_glyph("agent-window-glyph", &run.status, accent))
        .child(
            text(run_title(run))
                .key("agent-window-title")
                .font(body(14.0, 600.0))
                .color(c(TEXT))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if running {
        let id = run.id.clone();
        head = head.child(window_button(
            "agent-window-stop",
            "Stop sub-agent",
            icons::icon(
                "agent-window-stop-icon",
                icons::Icon::SquareFilled,
                11.0,
                c(TEXT2),
            ),
            move |st: &mut State| jobs_page::cancel_run_now(st, &id),
        ));
    }
    if let Some(id) = run.session.clone() {
        head = head.child(window_button(
            "agent-window-full",
            "Open full transcript",
            icons::icon(
                "agent-window-full-icon",
                icons::Icon::Maximize2,
                14.0,
                c(TEXT2),
            ),
            move |st: &mut State| {
                close_window(st);
                open_session_by_id(st, &id);
            },
        ));
    }
    head = head.child(window_button(
        "agent-window-close",
        "Close",
        delete_icon("agent-window-close-icon", TEXT2),
        close_window,
    ));

    let mut meta = row()
        .key("agent-window-meta")
        .w_full()
        .px(14.0)
        .pb(10.0)
        .gap(8.0)
        .center_y()
        .shrink_by(0.0);
    if let Some((word, colour)) = status_word(&run.status) {
        meta = meta.child(
            text(word.to_string())
                .key("agent-window-status")
                .font(body(12.5, 500.0))
                .color(c(colour))
                .shrink_by(0.0),
        );
    }
    if let Some(model) = model_label(run) {
        meta = meta.child(badge("agent-window-model".into(), model));
    }
    meta = meta.child(
        text(run_meta(run))
            .key("agent-window-info")
            .font(body(12.5, 400.0).features("'tnum' 1"))
            .color(c(TEXT3))
            .shrink()
            .min_w(0.0)
            .truncate(),
    );

    let mut content = col()
        .key("agent-window-content")
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(12.0);
    let task = run.task.trim();
    if !task.is_empty() {
        let mut shown: String = task.chars().take(400).collect();
        if shown.len() < task.len() {
            shown.push('\u{2026}');
        }
        content = content.child(
            el().key("agent-window-task")
                .w_full()
                .px(12.0)
                .py(10.0)
                .radius(R_CARD)
                .fill(c(SURFACE2))
                .shrink_by(0.0)
                .child(wrap_text(
                    "agent-window-task-text",
                    &shown,
                    c(TEXT2),
                    body(13.0, 400.0),
                    None,
                )),
        );
    }
    let has_rows = ses.is_some_and(|x| x.items.len() > 1);
    if let Some(ses) = ses {
        content = content.child(window_rows(s, ses, accent_hex, motion_allowed));
    }
    if !has_rows && !running && !run.report.trim().is_empty() {
        // No transcript to show (e.g. it failed before its first step): the report says why.
        content = content.child(wrap_text(
            "agent-window-report",
            run.report.trim(),
            c(TEXT),
            body(13.5, 400.0),
            None,
        ));
    }
    if let Some((id, why)) = &s.jobs.cancel_error
        && *id == run.id
    {
        content = content.child(
            text(why.clone())
                .key("agent-window-error")
                .font(body(13.0, 400.0))
                .color(c(RED)),
        );
    }

    Some(
        el().key("agent-window-layer")
            .pin(Some(x), Some(y), None, None)
            .child(
                col()
                    .key("agent-window")
                    .label("Sub-agent activity")
                    .w(w)
                    .h(h)
                    .radius(R_MODAL)
                    .fill(c(SURFACE))
                    .border(1.0, c(BORDER2))
                    .shadow(8.0, 32.0, c("#00000088"))
                    .clip_rounded(16.0)
                    .transition(enter_card())
                    .enter_in_instant()
                    .child(head)
                    .child(meta)
                    .child(hairline_el("agent-window-divider", BORDER2))
                    .child(
                        col()
                            .key(format!("agent-window-scroll/{}", run.id))
                            .w_full()
                            .grow(1.0)
                            .shrink()
                            .min_h(0.0)
                            .scroll(ScrollSpec { stick_bottom: true })
                            .child(content),
                    ),
            ),
    )
}

// ------------------------------------------------------------ demo scenes

/// `--scene activity` / `activity-collapsed` / `agent-window`.
pub(crate) fn scene(s: &mut State, collapsed: bool, window_open: bool) {
    s.sel = Sel::Session("demo-launch".into());
    let run = |id: &str, name: &str, status: &str, model: &str, secs: i64| RunRow {
        id: id.into(),
        bot: "launch-bot".into(),
        kind: "delegate".into(),
        job_id: None,
        name: name.into(),
        task: "Read the launch thread and list every open question with who asked it.".into(),
        status: status.into(),
        report: String::new(),
        session: Some(format!("demo-{id}")),
        parent_session: Some("demo-launch".into()),
        started_ms: now_ms() - secs * 1000,
        finished_ms: (status != "running").then(now_ms),
        model: Some(model.into()),
        effort: Some("high".into()),
        context_pct: (status == "running").then_some(42.0),
    };
    s.jobs.runs = vec![
        run("scout", "Scout the launch thread", "running", "glm-5.1", 91),
        run("docs", "Check the docs links", "succeeded", "kimi-k2.6", 48),
        run("tests", "Run the smoke tests", "failed", "glm-5.1", 130),
    ];
    if let Some(x) = s.session_mut("demo-launch") {
        x.approvals.clear();
        x.status = "running".into();
        x.todos = [
            ("Read the launch thread", TodoState::Done),
            ("Collect open questions", TodoState::Done),
            ("Write the launch note", TodoState::InProgress),
            ("Post it for review", TodoState::Pending),
        ]
        .map(|(text, state)| Todo {
            text: text.into(),
            state,
        })
        .to_vec();
    }
    if collapsed {
        s.expanded.insert(collapse_key("demo-launch"));
    }
    if !window_open {
        return;
    }
    let mut ses = Session {
        id: "demo-scout".into(),
        bot: "launch-bot".into(),
        kind: Some("sub".into()),
        status: "running".into(),
        ..Default::default()
    };
    ses.items.push(user_item(
        "default",
        "msg/w0".into(),
        "w0".into(),
        "task".into(),
        0,
        vec![],
    ));
    s.sessions.push(ses);
    let mut seq = 0;
    for ev in [
        serde_json::json!({"type": "assistant_text_delta", "turn": "w0", "text": "I'll start with the thread itself, then check the linked notes."}),
        serde_json::json!({"type": "assistant_message_done", "turn": "w0"}),
        serde_json::json!({"type": "tool_call_started", "turn": "w0", "call": "w1", "tool": "read", "args": {"path": "notes/launch.md"}}),
        serde_json::json!({"type": "tool_call_finished", "turn": "w0", "call": "w1", "ok": true, "output": "1:ab|# Launch"}),
        serde_json::json!({"type": "tool_call_started", "turn": "w0", "call": "w2", "tool": "bash", "args": {"command": "grep -n '?' notes/launch.md"}}),
        serde_json::json!({"type": "tool_call_finished", "turn": "w0", "call": "w2", "ok": true, "output": "exit: 0"}),
        serde_json::json!({"type": "assistant_text_delta", "turn": "w1", "text": "Found **three** open questions so far:\n\n- Who signs off the pricing page?\n- Is the beta list final?"}),
        serde_json::json!({"type": "assistant_message_done", "turn": "w1"}),
        serde_json::json!({"type": "tool_call_started", "turn": "w1", "call": "w3", "tool": "read", "args": {"path": "notes/beta.md"}}),
    ] {
        seq += 1;
        apply_delta(
            s,
            &serde_json::json!({"session": "demo-scout", "seq": seq, "event": ev}),
        );
    }
    s.agent_window.run = s.jobs.runs.first().cloned();
}

/// Snap scene: reports in the chat, one of them open.
pub(crate) fn delivery_scene(s: &mut State) {
    s.sel = Sel::Session("demo-launch".into());
    let Some(x) = s.session_mut("demo-launch") else {
        return;
    };
    x.approvals.clear();
    x.status = "idle".into();
    x.items = [
        "Compare the two models for me",
        "[Sub-agent \"Model research\" finished: succeeded]\nBoth are listed.\n\n- **First**: cheaper output\n- **Second**: longer context\n\nSTATUS: success",
        "[Sub-agent \"Benchmark lookup across every public leaderboard we could find this week\" finished: succeeded]\nDone.",
        "[Sub-agent \"Price check\" finished: failed]\nThe page did not load.",
        "[Background task \"build\" (t1) finished: exited 0]\nFinished in 4s",
    ]
    .iter()
    .enumerate()
    .map(|(i, t)| {
        user_item("default", format!("msg/d{i}"), format!("d{i}"), (*t).into(), 0, vec![])
    })
    .collect();
    x.rebuild_item_index();
    s.expanded.insert(delivery_key("msg/d1"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn todo(text: &str, state: TodoState) -> Todo {
        Todo {
            text: text.into(),
            state,
        }
    }

    fn demo(collapsed: bool, window_open: bool) -> State {
        let mut s = demo_state();
        scene(&mut s, collapsed, window_open);
        s
    }

    #[test]
    fn todos_fold_from_deltas_and_snapshots() {
        let mut s = demo_state();
        let list = serde_json::json!([
            {"text": "a", "status": "done"}, {"text": "b", "status": "in_progress"},
            {"text": "c", "status": "someday"}
        ]);
        assert!(apply_delta(
            &mut s,
            &serde_json::json!({"session": "demo-launch", "event": {"type": "todos_updated", "todos": list}}),
        ));
        let want = [
            todo("a", TodoState::Done),
            todo("b", TodoState::InProgress),
            todo("c", TodoState::Pending),
        ];
        assert_eq!(s.session("demo-launch").unwrap().todos, want);
        apply_snapshot(
            &mut s,
            &serde_json::json!({"id": "s9", "bot": "default", "status": "idle", "messages": [], "todos": list}),
        );
        assert_eq!(s.session("s9").unwrap().todos, want);
    }

    #[test]
    fn reports_parse_and_other_messages_do_not() {
        let d = parse_delivery("[Sub-agent \"a \"b\" c\" finished: succeeded]\nline [1]\nmore")
            .unwrap();
        assert_eq!((d.name, d.body), ("a \"b\" c", "line [1]\nmore"));
        assert_eq!(d.title(), "Subagent response");
        let title = |t: &str| parse_delivery(t).unwrap().title();
        assert_eq!(
            title("[Sub-agent \"x\" finished: failed]\n"),
            "Subagent failed"
        );
        let task = |status: &str| format!("[Background task \"b\" (t1) finished: {status}]\nout");
        assert_eq!(parse_delivery(&task("exited 0")).unwrap().name, "b");
        assert_eq!(title(&task("exited 0")), "Background task finished");
        assert_eq!(title(&task("exited 2")), "Background task failed");
        assert_eq!(title(&task("killed")), "Background task stopped");
        let phone = parse_delivery("[Phone pairing done: \"Pixel\" is paired.]").unwrap();
        assert_eq!(phone.title(), "Phone paired");
        assert_eq!(phone.body, "\"Pixel\" is paired.");
        assert_eq!(title("[Phone pairing failed: no]"), "Phone pairing failed");
        assert!(parse_delivery("[Phone pairing tips: x]").is_none());
        assert!(parse_delivery("[Sub-agent ideas for tomorrow]").is_none());
        assert!(parse_delivery("hello").is_none());
    }

    #[test]
    fn a_report_is_a_divider_that_opens_and_closes() {
        let mut s = demo_state();
        delivery_scene(&mut s);
        s.expanded.clear();
        assert_eq!(
            recall_target(&s.session("demo-launch").unwrap().items, 0).as_deref(),
            Some("Compare the two models for me"),
            "reports are not the user's own messages"
        );
        let mut r = Runtime::new(
            s,
            view,
            (1280.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.frame(0.0);
        assert!(r.find("delivery-line/msg/d1").is_some());
        assert!(r.find("wrap/msg/d1").is_none(), "no user bubble");
        for open in [true, false] {
            let (x, y) = r.find("delivery-toggle/msg/d1").expect("view button");
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            r.frame(1.0 / 60.0);
            assert_eq!(r.find("delivery-body/msg/d1").is_some(), open);
        }
    }

    #[test]
    fn todo_calls_show_no_tool_row() {
        let mut s = demo_state();
        let before = s.session("demo-launch").unwrap().items.len();
        apply_delta(
            &mut s,
            &serde_json::json!({"session": "demo-launch", "event": {
                "type": "tool_call_started", "turn": "t", "call": "c", "tool": "todo", "args": {"todos": []}}}),
        );
        assert_eq!(s.session("demo-launch").unwrap().items.len(), before);
    }

    #[test]
    fn a_user_message_clears_what_is_finished_only() {
        let message = |s: &mut State, turn: &str, text: &str| {
            apply_delta(
                s,
                &serde_json::json!({"session": "demo-launch", "event": {
                    "type": "user_message", "turn": turn, "text": text}}),
            );
        };
        let count = |s: &State| {
            let ses = s.session("demo-launch").unwrap();
            (ses.todos.len(), panel_runs(s, ses).len())
        };
        let mut s = demo(false, false);
        // Open todos and a running agent: everything stays.
        message(&mut s, "t1", "and another thing");
        assert_eq!(count(&s), (4, 3));
        let finish = |s: &mut State| {
            s.jobs
                .runs
                .iter_mut()
                .for_each(|r| r.status = "succeeded".into());
            let ses = s.session_mut("demo-launch").unwrap();
            ses.todos.iter_mut().for_each(|t| t.state = TodoState::Done);
        };
        finish(&mut s);
        assert_eq!(count(&s), (4, 3), "finished work stays visible");
        message(&mut s, "t2", "[Sub-agent \"x\" finished: ok]\nreport");
        assert_eq!(count(&s), (4, 3), "a delivery is not the user");
        message(&mut s, "t3", "thanks");
        assert_eq!(count(&s), (0, 0));
    }

    #[test]
    fn each_close_button_clears_its_own_part() {
        let shown = |s: &State| {
            let ses = s.session("demo-launch").unwrap();
            (panel_todos(s, ses).len(), panel_runs(s, ses).len())
        };
        let mut s = demo(false, false);
        close(&mut s, Close::Todos);
        assert_eq!(shown(&s), (0, 3));
        // Progress on a closed list keeps it closed; different items bring it back.
        let ses = s.session_mut("demo-launch").unwrap();
        ses.todos[2].state = TodoState::Done;
        assert_eq!(shown(&s), (0, 3));
        let ses = s.session_mut("demo-launch").unwrap();
        ses.todos.push(todo("Fix the typo", TodoState::Pending));
        assert_eq!(shown(&s), (5, 3));

        close(&mut s, Close::FinishedAgents);
        assert_eq!(shown(&s), (5, 1), "the running agent stays");
        close(&mut s, Close::All);
        assert_eq!(shown(&s), (0, 0));
        assert!(panel(&s, 800.0).is_none());
        let mut next = s.jobs.runs[0].clone();
        next.id = "new".into();
        s.jobs.runs.push(next);
        assert_eq!(shown(&s), (0, 1), "a new agent opens the panel again");
    }

    #[test]
    fn closed_items_survive_a_restart_beside_other_settings() {
        let dir = std::env::temp_dir().join(format!("wot-activity-{}", uid()));
        let path = dir.join("desktop.json");
        save_desktop_string_at(&path, "other", Some("kept")).unwrap();
        let mut closed = Closed::default();
        for i in 0..Closed::KEEP + 5 {
            closed.add(format!("run:{i}"));
        }
        closed.save_at(&path).unwrap();
        let loaded = Closed::load_at(&path);
        assert_eq!(loaded, closed);
        assert!(!loaded.has("run:0") && loaded.has(&format!("run:{}", Closed::KEEP + 4)));
        assert_eq!(
            load_desktop_string_at(&path, "other").as_deref(),
            Some("kept")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn press(r: &mut Runtime<State>, key: &str) {
        let (x, y) = r.find(key).expect(key);
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..60 {
            r.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn pressing_close_does_not_also_collapse_the_panel() {
        let mut r = runtime(demo(false, false), 1280.0, 800.0);
        press(&mut r, "activity-close-agents");
        assert!(rect(&r, "activity-agent/docs").is_none());
        assert!(rect(&r, "activity-agent/scout").is_some());
        assert!(rect(&r, "activity-close-agents").is_none());
        press(&mut r, "activity-close");
        assert!(rect(&r, "activity-panel").is_none());
        assert!(!r.state.expanded.contains(&collapse_key("demo-launch")));
    }

    #[test]
    fn agent_count_prefers_the_running_ones() {
        let s = demo(false, false);
        let mut runs = panel_runs(&s, s.session("demo-launch").unwrap());
        assert_eq!(agents_label(&runs), "1 agent running");
        runs.retain(|r| r.status != "running");
        assert_eq!(agents_label(&runs), "2 agents finished");
    }

    fn runtime(s: State, w: f32, h: f32) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(s, view, (w, h), env);
        r.poll = Some(poll);
        for _ in 0..60 {
            r.frame(1.0 / 60.0);
        }
        r
    }

    fn rect(r: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .map(|e| e.rect)
    }

    #[test]
    fn panel_sits_on_the_composer_and_is_narrower() {
        for (w, h) in [(900.0, 600.0), (1280.0, 800.0)] {
            let r = runtime(demo(false, false), w, h);
            let panel = rect(&r, "activity-panel").expect("panel");
            let bar = rect(&r, "composer-bar").expect("composer");
            assert!(panel[0] > bar[0] && panel[0] + panel[2] < bar[0] + bar[2]);
            let gap = bar[1] - (panel[1] + panel[3]);
            assert!(gap.abs() <= 1.5, "panel touches the composer: {gap}");
            assert!(panel[3] <= 36.0 + 280.0 + 1.0, "panel height is capped");
            for key in ["activity-todo/0", "activity-agent/scout"] {
                let row = rect(&r, key).expect(key);
                assert!(row[0] >= panel[0] && row[0] + row[2] <= panel[0] + panel[2] + 1.0);
            }
            let r = runtime(demo(true, false), w, h);
            assert!(rect(&r, "activity-todo/0").is_none());
            // Ring, then the current step, then the separator, then the agent count.
            let xs = [
                "activity-ring",
                "activity-current",
                "activity-separator",
                "activity-agent-count",
            ]
            .map(|k| rect(&r, k).expect(k)[0]);
            assert!(xs.is_sorted(), "{xs:?}");
            assert!((rect(&r, "activity-panel").unwrap()[3] - 36.0).abs() < 1.0);
        }
        assert!(rect(&runtime(demo_state(), 900.0, 600.0), "activity-panel").is_none());
    }

    #[test]
    fn window_stays_inside_the_app_and_closes_with_its_chat() {
        let mut s = demo(false, true);
        s.agent_window.pos = Some((5000.0, -300.0));
        let mut r = runtime(s, 900.0, 600.0);
        let win = rect(&r, "agent-window").expect("window");
        assert!(win[0] >= 0.0 && win[1] >= 0.0);
        assert!(win[0] + win[2] <= 900.0 && win[1] + win[3] <= 600.0);
        assert!(rect(&r, "agent-window-stop").is_some());
        r.update(|s, _| s.sel = Sel::Draft);
        for _ in 0..60 {
            r.frame(1.0 / 60.0);
        }
        assert!(rect(&r, "agent-window").is_none());
    }

    #[test]
    fn window_subscribes_from_the_start_and_lets_go_on_close() {
        let mut s = demo(false, true);
        s.demo = false;
        s.connected = true;
        s.sessions.retain(|x| x.id != "demo-scout");
        assert!(sync_window(&mut s));
        assert!(s.subscribed.contains("demo-scout"));
        assert!(!sync_window(&mut s), "one subscription, not one per poll");
        // A reconnect forgets subscriptions: the transcript starts over instead of doubling.
        s.subscribed.clear();
        s.session_mut("demo-scout").unwrap().seq = 9;
        assert!(sync_window(&mut s));
        assert_eq!(s.session("demo-scout").unwrap().seq, 0);
        // A live event still in flight from the old subscription must not hide the replay.
        let event = |seq: u64| {
            serde_json::json!({"session": "demo-scout", "seq": seq, "event": {
                "type": "assistant_text_delta", "turn": "w0", "text": "hi"}})
        };
        assert!(!apply_delta(&mut s, &event(9)));
        assert!(apply_delta(&mut s, &event(1)));
        close_window(&mut s);
        assert!(!s.subscribed.contains("demo-scout"));
        assert!(s.session("demo-scout").is_none());
    }
}
