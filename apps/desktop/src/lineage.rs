//! Who started whom: the breadcrumb, sibling steps, the strip of child agents above the composer
//! and the family tree. A family starts at a chat (or at an agent the user started) and follows
//! `Agent::parent` down. An agent that waits for the user marks everything above it.

use crate::work::{Agent, Status, agent, status_of};
use crate::*;

/// Direct children shown in the strip; the tree has the rest.
const STRIP_MAX: usize = 4;
const TREE_W: f32 = 420.0;

// ---------------------------------------------------------------- the family

fn parent(s: &State, id: &str) -> Option<String> {
    agent(s, id)?.parent.clone()
}

/// From the family's root down to the parent of `id`.
pub(crate) fn ancestors(s: &State, id: &str) -> Vec<String> {
    let mut up = Vec::new();
    let mut next = parent(s, id);
    while let Some(p) = next.filter(|p| p != id && !up.contains(p)) {
        next = parent(s, &p);
        up.push(p);
    }
    up.reverse();
    up
}

pub(crate) fn children<'a>(s: &'a State, id: &str) -> Vec<&'a Agent> {
    let agents = s.work.agents.iter();
    agents.filter(|a| a.parent.as_deref() == Some(id)).collect()
}

/// Agents with the same parent, `id` included. Without a parent: the ones the user started in the
/// same workspace.
pub(crate) fn siblings<'a>(s: &'a State, id: &str) -> Vec<&'a Agent> {
    let Some(me) = agent(s, id) else {
        return Vec::new();
    };
    let same =
        |a: &&Agent| a.parent == me.parent && (me.parent.is_some() || a.workspace == me.workspace);
    s.work.agents.iter().filter(same).collect()
}

/// `id` and everything below it, each with its depth, parents before children.
pub(crate) fn tree(s: &State, id: &str) -> Vec<(usize, String)> {
    let mut rows: Vec<(usize, String)> = Vec::new();
    let mut todo = vec![(0, id.to_string())];
    while let Some((depth, id)) = todo.pop() {
        if rows.iter().any(|r| r.1 == id) {
            continue;
        }
        let below = children(s, &id);
        todo.extend(below.iter().rev().map(|a| (depth + 1, a.session.clone())));
        rows.push((depth, id));
    }
    rows
}

/// An agent anywhere below `id` waits for the user.
pub(crate) fn waiting_below(s: &State, id: &str) -> bool {
    !s.work.agents.is_empty() && tree(s, id)[1..].iter().any(|(_, x)| needs_user(s, x))
}

fn needs_user(s: &State, id: &str) -> bool {
    match agent(s, id) {
        Some(a) => status_of(s, a) == Status::NeedsYou,
        None => s.session(id).is_some_and(session_needs_approval),
    }
}

/// An agent's own status, or that something below it waits.
pub(crate) fn rolled_up(s: &State, a: &Agent) -> Status {
    if waiting_below(s, &a.session) {
        Status::NeedsYou
    } else {
        status_of(s, a)
    }
}

/// The name of an agent, or of the chat or wot that started it.
pub(crate) fn name(s: &State, id: &str) -> String {
    if let Some(a) = agent(s, id) {
        return a.title.clone();
    }
    match s.session(id) {
        Some(x) if x.kind.as_deref() == Some("chat") => {
            x.title.clone().unwrap_or_else(|| "New chat".into())
        }
        Some(x) => s.bot_label(&x.bot),
        None => "Chat".into(),
    }
}

fn family(s: &State) -> Vec<(usize, String)> {
    let Sel::Session(id) = &s.sel else {
        return Vec::new();
    };
    let root = ancestors(s, id).into_iter().next();
    tree(s, root.as_deref().unwrap_or(id))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Parent,
    Child,
    Previous,
    Next,
}

/// The session one step away from the open one; siblings wrap around.
pub(crate) fn step(s: &State, step: Step) -> Option<String> {
    let Sel::Session(id) = &s.sel else {
        return None;
    };
    match step {
        Step::Parent => parent(s, id),
        Step::Child => children(s, id).first().map(|a| a.session.clone()),
        Step::Previous | Step::Next => {
            let all = siblings(s, id);
            let at = all.iter().position(|a| a.session == *id)?;
            let to = match step {
                Step::Next => (at + 1) % all.len(),
                _ => (at + all.len() - 1) % all.len(),
            };
            (to != at).then(|| all[to].session.clone())
        }
    }
}

/// Cmd/Ctrl+Alt with an arrow walks the family; with the tree open, arrows, Enter and Escape are
/// the tree's.
pub(crate) fn on_key(s: &mut State, ev: &KeyEvent) -> bool {
    if ev.mods.cmd && ev.mods.alt {
        let to = match ev.key {
            Key::Up => Step::Parent,
            Key::Down => Step::Child,
            Key::Left => Step::Previous,
            Key::Right => Step::Next,
            _ => return false,
        };
        let Some(id) = step(s, to) else { return false };
        open_session_by_id(s, &id);
        return true;
    }
    let Some(at) = s.work.tree else { return false };
    let rows = family(s);
    let last = rows.len().saturating_sub(1);
    match ev.key {
        Key::Down => s.work.tree = Some((at + 1).min(last)),
        Key::Up => s.work.tree = Some(at.saturating_sub(1)),
        Key::Enter => {
            s.work.tree = None;
            if let Some((_, id)) = rows.get(at) {
                open_session_by_id(s, id);
            }
        }
        Key::Escape => s.work.tree = None,
        _ => return false,
    }
    true
}

fn toggle_tree(s: &mut State) {
    let here = match &s.sel {
        Sel::Session(id) => family(s).iter().position(|r| r.1 == *id).unwrap_or(0),
        Sel::Draft => return,
    };
    s.work.tree = if s.work.tree.is_some() {
        None
    } else {
        Some(here)
    };
}

// ---------------------------------------------------------------- pieces

/// A status as one small mark: amber needs the user, red failed, a spinner runs, a bright dot is
/// done and unseen. Idle shows nothing.
pub(crate) fn mark(key: &str, status: Status) -> Option<El> {
    let (size, colour) = match status {
        Status::Idle => return None,
        Status::Running => {
            let icon =
                icons::icon(key, icons::Icon::LoaderCircle, 14.0, c(TEXT2)).help(status.word());
            return Some(if ambient_animations() {
                icon.looping(LoopSpec::rotation(1.0).fps(30.0))
            } else {
                icon
            });
        }
        Status::NeedsYou => (8.0, AMBER),
        Status::Failed => (8.0, RED),
        Status::Done => (6.0, TEXT),
    };
    Some(
        el().key(key.to_string())
            .label(status.word())
            .help(status.word())
            .size(size, size)
            .radius(size / 2.0)
            .fill(c(colour))
            .shrink_by(0.0)
            .transition(enter_snap())
            .motion(motion::SNAP),
    )
}

fn round_button(key: &str, label: &str, icon: icons::Icon, on: bool) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .help(if on { String::new() } else { label.to_string() })
        .size(32.0, 32.0)
        .center()
        .shrink_by(0.0)
        .radius(R_CONTROL)
        .fill(c(if on { SURFACE2 } else { SURFACE }))
        .border(1.0, c(if on { BORDER3 } else { BORDER2 }))
        .hover_fill(c(SURFACE2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .preserve_focus_on_press(true)
        .child(icons::icon(
            &format!("{key}-icon"),
            icon,
            16.0,
            c(if on { TEXT } else { TEXT2 }),
        ))
}

fn provider_mark(s: &State, id: &str, key: &str) -> El {
    match agent(s, id) {
        Some(a) => settings_page::provider_icon(Some(&a.provider), key, true),
        None => icons::icon(key, icons::Icon::MessageCircle, 16.0, c(TEXT2)),
    }
}

// ---------------------------------------------------------------- header

fn crumb_gap(i: usize) -> El {
    icons::icon(
        &format!("crumb-gap/{i}"),
        icons::Icon::ChevronRight,
        14.0,
        c(TEXT3),
    )
}

/// Breadcrumb over workspace and branch. The first crumb of an agent a chat started is that chat:
/// the way back.
pub(crate) fn header(s: &State, a: &Agent) -> El {
    let up = ancestors(s, &a.session);
    // First and parent always show; what is between them lives in the tree.
    let collapsed = up.len() > 2;
    let shown: Vec<&String> = match up.as_slice() {
        [first, .., last] if collapsed => vec![first, last],
        all => all.iter().collect(),
    };
    let mut crumbs = row().key("crumbs").w_full().gap(4.0).center_y();
    for (i, id) in shown.into_iter().enumerate() {
        if i == 1 && collapsed {
            crumbs = crumbs
                .child(
                    el().key("crumb-more")
                        .role("button")
                        .label(format!("Show {} more", up.len() - 2))
                        .help("Show the whole family")
                        .size(24.0, 22.0)
                        .center()
                        .shrink_by(0.0)
                        .radius(8.0)
                        .hover_fill(c(SURFACE2))
                        .press_scale(0.97)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .focus_ring(1.5, 2.0, c(TEXT))
                        .on_press(toggle_tree)
                        .child(icons::icon(
                            "crumb-more-icon",
                            icons::Icon::Ellipsis,
                            14.0,
                            c(TEXT2),
                        )),
                )
                .child(crumb_gap(9));
        }
        let title = name(s, id);
        let to = id.clone();
        let mut crumb = row()
            .key(format!("crumb/{id}"))
            .role("button")
            .label(format!("Open {title}"))
            .h(22.0)
            .px(6.0)
            .gap(6.0)
            .center_y()
            .radius(8.0)
            .shrink()
            .min_w(36.0)
            .max_w(180.0)
            .hover_fill(c(SURFACE2))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .focus_ring(1.5, 2.0, c(TEXT))
            .on_press(move |st: &mut State| open_session_by_id(st, &to));
        if agent(s, id).is_none() {
            crumb = crumb.child(icons::icon(
                "crumb-chat",
                icons::Icon::MessageCircle,
                14.0,
                c(TEXT2),
            ));
        }
        crumb = crumb.child(
            text(title)
                .font(body(13.0, 500.0))
                .color(c(TEXT2))
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
        if needs_user(s, id) {
            crumb = crumb.children(mark(&format!("crumb-mark/{id}"), Status::NeedsYou));
        }
        crumbs = crumbs.child(crumb).child(crumb_gap(i));
    }
    crumbs = crumbs.child(
        text(a.title.clone())
            .key("crumb-here")
            .font(body(14.0, 600.0))
            .color(c(TEXT))
            .pl(if up.is_empty() { 0.0 } else { 6.0 })
            .shrink()
            .min_w(0.0)
            .truncate(),
    );
    let w = work::workspace(s, &a.workspace);
    let place = match w {
        Some(w) => match &w.branch {
            Some(b) => format!("{} \u{b7} {b}", w.title),
            None => w.title.clone(),
        },
        None => String::new(),
    };
    col()
        .key("work-header")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(crumbs)
        .child(
            text(place)
                .key("work-place")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                // Under the first crumb's words.
                .pl(if up.is_empty() { 0.0 } else { 6.0 })
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

/// Sibling steps and the tree button; empty for a session without a family.
pub(crate) fn header_buttons(s: &State) -> Vec<El> {
    let mut out = Vec::new();
    let Sel::Session(id) = &s.sel else { return out };
    let all = siblings(s, id);
    if all.len() > 1 {
        let at = all.iter().position(|a| a.session == *id).unwrap_or(0);
        let arrow = |key: &str, label: &str, icon, to: Step| {
            round_button(key, label, icon, false).on_press(move |st: &mut State| {
                if let Some(id) = step(st, to) {
                    open_session_by_id(st, &id);
                }
            })
        };
        out.push(
            row()
                .key("siblings")
                .gap(4.0)
                .center_y()
                .shrink_by(0.0)
                .child(arrow(
                    "sibling-prev",
                    "Previous agent",
                    icons::Icon::ChevronLeft,
                    Step::Previous,
                ))
                .child(
                    text(format!("{}/{}", at + 1, all.len()))
                        .key("sibling-count")
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2)),
                )
                .child(arrow(
                    "sibling-next",
                    "Next agent",
                    icons::Icon::ChevronRight,
                    Step::Next,
                )),
        );
    }
    let rows = family(s);
    if rows.len() > 1 {
        let elsewhere = rows.iter().any(|(_, x)| x != id && needs_user(s, x));
        let label = if elsewhere {
            "All agents here \u{b7} one needs you"
        } else {
            "All agents here"
        };
        let on = s.work.tree.is_some();
        let mut btn =
            round_button("tree-btn", label, icons::Icon::Network, on).on_press(toggle_tree);
        if elsewhere {
            btn = btn.child(
                el().key("tree-btn-badge")
                    .pin(None, Some(0.0), Some(0.0), None)
                    .size(9.0, 9.0)
                    .radius(4.5)
                    .fill(c(AMBER))
                    .border(1.5, c(SURFACE)),
            );
        }
        out.push(btn);
    }
    out
}

// ---------------------------------------------------------------- strip

/// The open session's direct children with live status, above the composer.
pub(crate) fn strip(s: &State) -> Option<El> {
    let Sel::Session(id) = &s.sel else {
        return None;
    };
    let all = children(s, id);
    if all.is_empty() {
        return None;
    }
    // Keep the order they were started in, but never hide one that waits or works.
    let mut by_need: Vec<usize> = (0..all.len()).collect();
    by_need.sort_by_key(|i| std::cmp::Reverse(rolled_up(s, all[*i]).max(Status::Done)));
    by_need.truncate(STRIP_MAX);
    by_need.sort_unstable();
    let mut line = row()
        .key("agent-strip-inner")
        .w_full()
        .max_w(720.0)
        .gap(6.0)
        .center_y();
    for a in by_need.iter().map(|i| all[*i]) {
        let status = rolled_up(s, a);
        let to = a.session.clone();
        line = line.child(
            row()
                .key(format!("agent-chip/{}", a.session))
                .role("button")
                .label(format!("Open {} \u{b7} {}", a.title, status.word()))
                .h(30.0)
                .px(10.0)
                .gap(6.0)
                .center_y()
                .radius(R_CONTROL)
                .shrink()
                .min_w(0.0)
                .max_w(220.0)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER2))
                .hover_fill(c(SURFACE2))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .transition(enter_snap())
                .focus_ring(1.5, 2.0, c(TEXT))
                .preserve_focus_on_press(true)
                .on_press(move |st: &mut State| open_session_by_id(st, &to))
                .child(provider_mark(
                    s,
                    &a.session,
                    &format!("agent-chip-icon/{}", a.session),
                ))
                .child(
                    text(a.title.clone())
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .children(mark(&format!("agent-chip-mark/{}", a.session), status)),
        );
    }
    let hidden = all.len() - by_need.len();
    if hidden > 0 {
        line = line.child(
            el().key("agent-strip-more")
                .role("button")
                .label(format!("Show {hidden} more agents"))
                .h(30.0)
                .px(10.0)
                .center()
                .radius(R_CONTROL)
                .shrink_by(0.0)
                .hover_fill(c(SURFACE2))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .focus_ring(1.5, 2.0, c(TEXT))
                .on_press(toggle_tree)
                .child(
                    text(format!("+{hidden}"))
                        .font(body(13.0, 600.0))
                        .color(c(TEXT2)),
                ),
        );
    }
    Some(
        row()
            .key("agent-strip")
            .w_full()
            .px(24.0)
            .pt(4.0)
            .center()
            .transition(enter_snap())
            .child(line),
    )
}

// ---------------------------------------------------------------- tree

/// The whole family, hanging from the header's tree button.
pub(crate) fn tree_view(s: &State) -> Option<El> {
    let at = s.work.tree?;
    let Sel::Session(here) = &s.sel else {
        return None;
    };
    let rows = family(s);
    if rows.len() < 2 {
        return None;
    }
    // A fixed height (capped) so a family of thirty still scrolls inside the window.
    let h = (rows.len() as f32 * 44.0 * theme::text_scale() + 4.0).min(400.0);
    let mut list = col()
        .key("tree-list")
        .w_full()
        .h(h)
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    for (i, (depth, id)) in rows.iter().enumerate() {
        list = list.child(tree_row(s, *depth, id, i == at, id == here));
    }
    let card = col()
        .key("tree-card")
        .role("menu")
        .label("All agents here")
        .w(TREE_W)
        .px(6.0)
        .py(6.0)
        .radius(R_MENU)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .shadow(2.0, 8.0, c("#00000055"))
        .transition(enter_snap())
        .motion(motion::POP)
        .enter_in_instant()
        .child(list);
    let card = dismiss_outside(
        card,
        // The button the card hangs from toggles it itself.
        |p: PointerEvent| p.y < 0.0 && p.y >= -44.0 && p.x >= p.w - 36.0,
        |st: &mut State| st.work.tree = None,
    );
    Some(card.anchored("tree-btn", Side::Bottom, Align::End, 6.0))
}

fn tree_row(s: &State, depth: usize, id: &str, focused: bool, here: bool) -> El {
    let a = agent(s, id);
    let status = a.map(|a| status_of(s, a));
    let below = waiting_below(s, id);
    let place = a.and_then(|a| work::workspace(s, &a.workspace));
    let under = match (a, place) {
        (Some(a), _) if a.native => "Run by its parent".to_string(),
        (Some(_), Some(w)) => w.title.clone(),
        _ => "Started these agents".into(),
    };
    // Said in words here; a waiting child marks its parents with the dot alone.
    let word = match status {
        Some(Status::Idle) | None => None,
        Some(st) => Some((
            st.word(),
            if st == Status::NeedsYou { AMBER } else { TEXT3 },
        )),
    };
    let to = id.to_string();
    let title = name(s, id);
    let mut r = row()
        .key(format!("tree/{id}"))
        .role("menuitem")
        .label(title.clone())
        .w_full()
        .h(44.0 * theme::text_scale())
        .pl(10.0 + 18.0 * depth as f32)
        .pr(10.0)
        .gap(10.0)
        .center_y()
        .shrink_by(0.0)
        .radius(8.0)
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| {
            st.work.tree = None;
            open_session_by_id(st, &to);
        })
        .child(provider_mark(s, id, &format!("tree-icon/{id}")))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(title)
                        .font(body(13.0, if here { 600.0 } else { 500.0 }))
                        .color(c(if here { TEXT } else { TEXT2 }))
                        .truncate(),
                )
                .child(
                    text(under)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .truncate(),
                ),
        );
    if focused {
        r = r.fill(c(BUBBLE_BOT)).border(1.0, c(BORDER3));
    }
    if let Some((word, colour)) = word {
        r = r.child(
            text(word)
                .key(format!("tree-status/{id}"))
                .font(body(13.0, 500.0))
                .color(c(colour))
                .shrink_by(0.0),
        );
    }
    let shown = if below {
        Status::NeedsYou
    } else {
        status.unwrap_or_default()
    };
    r.children(mark(&format!("tree-mark/{id}"), shown))
}
