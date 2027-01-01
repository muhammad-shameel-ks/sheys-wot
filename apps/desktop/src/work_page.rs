//! Work's screens: the panel of projects and workspaces, the New workspace form around the normal
//! composer, the question card, menus and the archive warning. State is in `work.rs`.

use crate::lineage::{mark, rolled_up};
use crate::shell::{ROW_RADIUS, StatusFilter, empty_line, sidebar_query};
use crate::work::*;
use crate::*;
use icons::Icon;

// ---------------------------------------------------------------- panel

fn matches_status(s: &State, a: &Agent) -> bool {
    match s.work.status {
        StatusFilter::All => true,
        StatusFilter::Running => status_of(s, a) == Status::Running,
        StatusFilter::NeedsApproval => status_of(s, a) == Status::NeedsYou,
    }
}

/// The agents of a workspace that get a row, children under their parents. The CLIs' own
/// sub-agents are in the strip and the tree only.
fn listed<'a>(s: &'a State, workspace: &str) -> Vec<(usize, &'a Agent)> {
    let here = |a: &Agent| a.workspace == workspace && !a.native;
    let roots = s.work.agents.iter().filter(|a| {
        let parent = a.parent.as_deref().and_then(|p| agent(s, p));
        here(a) && !parent.is_some_and(here)
    });
    roots
        .flat_map(|a| lineage::tree(s, &a.session))
        .filter_map(|(depth, id)| Some((depth, agent(s, &id)?)))
        .filter(|(_, a)| here(a))
        .collect()
}

/// Every row is built: what fits one person's head is tens of workspaces, not thousands.
pub(crate) fn panel(s: &State) -> El {
    let q = sidebar_query(s);
    let has = |t: &str| t.to_lowercase().contains(&q);
    let narrowed = !q.is_empty() || s.work.status != StatusFilter::All;
    let mut list = col().key("work-list").w_full().gap(2.0);
    let mut any = false;
    for p in &s.work.projects {
        let whole = q.is_empty() || has(&p.name);
        let mut rows: Vec<El> = Vec::new();
        for w in s.work.workspaces.iter().filter(|w| w.project == p.id) {
            let named = whole || has(&w.title) || w.branch.as_deref().is_some_and(has);
            let agents: Vec<(usize, &Agent)> = listed(s, &w.id);
            let many = agents.len() > 1;
            let agents: Vec<(usize, &Agent)> = agents
                .into_iter()
                .filter(|(_, a)| (named || has(&a.title)) && matches_status(s, a))
                .collect();
            let bare = named && s.work.status == StatusFilter::All;
            if agents.is_empty() && !bare {
                continue;
            }
            rows.push(workspace_row(s, w, many));
            if many {
                rows.extend(agents.into_iter().map(|(depth, a)| agent_row(s, a, depth)));
            }
        }
        if rows.is_empty() && narrowed && !(whole && s.work.status == StatusFilter::All) {
            continue;
        }
        any = true;
        let folded = s.work.folded.contains(&p.id) && !narrowed;
        list = list.child(project_row(s, p, folded));
        if folded {
            continue;
        }
        if rows.is_empty() {
            list = list.child(empty_line(
                &format!("work-none/{}", p.id),
                "No workspaces yet",
            ));
        }
        list = list.children(rows);
    }
    if !any {
        list = list.child(empty_line(
            "work-empty",
            if s.work.unsupported {
                "wotd needs an update"
            } else if narrowed {
                "Nothing matches"
            } else {
                "No projects yet"
            },
        ));
    }
    list
}

fn project_row(s: &State, p: &Project, folded: bool) -> El {
    let id = p.id.clone();
    let target = Target::Project(p.id.clone());
    // Folded away, its workspaces still say when something happens.
    let inside = s
        .work
        .workspaces
        .iter()
        .filter(|w| folded && w.project == p.id)
        .map(|w| workspace_status(s, &w.id))
        .max()
        .unwrap_or_default();
    let key = format!("project/{}", p.id);
    row()
        .key(key.clone())
        .role("button")
        .label(format!(
            "{} {}",
            if folded { "Show" } else { "Hide" },
            p.name
        ))
        .w_full()
        .h(30.0 * theme::text_scale())
        .mt(6.0)
        .pl(6.0)
        .pr(10.0)
        .gap(4.0)
        .center_y()
        .radius(ROW_RADIUS)
        .hover_fill(c(SURFACE))
        .hover_group()
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| {
            if !st.work.folded.remove(&id) {
                st.work.folded.insert(id.clone());
            }
        })
        .on_secondary_press(open_menu(target.clone()))
        .child(
            el().key(format!("{key}-fold"))
                .size(16.0, 16.0)
                .center()
                .shrink_by(0.0)
                .rotate(if folded {
                    0.0
                } else {
                    std::f32::consts::FRAC_PI_2
                })
                .motion(motion::SNAP)
                .child(icons::icon(
                    &format!("{key}-chevron"),
                    Icon::ChevronRight,
                    14.0,
                    c(TEXT3),
                )),
        )
        .child(
            text(p.name.clone())
                .font(body(13.0, 600.0))
                .color(c(TEXT3))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(trailing(s, &key, &p.name, target, inside, false))
}

/// A row's right end: its status, which gives way to the menu button on hover.
fn trailing(s: &State, key: &str, name: &str, target: Target, status: Status, lit: bool) -> El {
    let open = s.work.menu.as_ref().is_some_and(|m| m.target == target);
    let show = lit || open;
    let mut slot = row()
        .key(format!("{key}-trail"))
        .w(24.0)
        .h(24.0)
        .shrink_by(0.0)
        .justify_end()
        .center_y();
    if let Some(dot) = mark(&format!("{key}-mark"), status) {
        slot = slot.child(dot.group_opacity(if open { 0.0 } else { 1.0 }, 0.0));
    }
    // A lit row keeps its status in view; the button waits for the pointer like elsewhere.
    let rest = if show && (open || status == Status::Idle) {
        1.0
    } else {
        0.0
    };
    slot.child(
        el().key(format!("{key}-menu"))
            .role("button")
            .label(format!("Actions for {name}"))
            .help(if open { "" } else { "More actions" })
            .pin(None, Some(0.0), Some(0.0), None)
            .size(24.0, 24.0)
            .center()
            .radius(R_CHIP)
            .hover_fill(c(BUBBLE_BOT))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .focus_ring(1.5, 2.0, c(TEXT))
            .preserve_focus_on_press(true)
            .group_opacity(rest, 1.0)
            .on_press(move |st: &mut State, tx: &mut Tx| {
                if st.work.menu.take().is_none_or(|m| m.target != target) {
                    show_menu(st, target.clone(), tx);
                }
            })
            .child(icons::icon(
                &format!("{key}-menu-icon"),
                Icon::Ellipsis,
                16.0,
                c(TEXT2),
            )),
    )
}

fn workspace_row(s: &State, w: &Workspace, many: bool) -> El {
    let id = w.id.clone();
    let key = format!("workspace/{}", w.id);
    let target = Target::Workspace(w.id.clone());
    let status = workspace_status(s, &w.id);
    let here = match &s.sel {
        // With several agents the open one's own row is lit.
        Sel::Session(_) => !many && current(s).is_some_and(|a| a.workspace == w.id),
        Sel::Draft => composing(s) && s.work.form.place == Place::Workspace(w.id.clone()),
    };
    let title: El = if s.work.rename.as_deref() == Some(w.id.as_str()) {
        text_input(&s.work.rename_draft, body(13.0, 500.0))
            .key(format!("work-rename/{}", w.id))
            .label("Rename workspace")
            .color(c(TEXT))
            .align_y(Align::Center)
            .w_full()
            .h(24.0 * theme::text_scale())
            .px(6.0)
            .radius(6.0)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER3))
            .autofocus()
            .on_edit(|st: &mut State| &mut st.work.rename_draft)
            .on_input_key(|st: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                match ev.key {
                    Key::Enter => commit_rename(st),
                    Key::Escape => st.work.rename = None,
                    _ => return false,
                }
                tx.focus("composer", false);
                true
            })
            .on_focus_change(|st: &mut State, focused: bool, _tx: &mut Tx| {
                if !focused {
                    commit_rename(st);
                }
            })
    } else {
        text(w.title.clone())
            .font(body(13.0, if here { 600.0 } else { 500.0 }))
            .color(c(if here || status > Status::Idle {
                TEXT
            } else {
                TEXT2
            }))
            .truncate()
    };
    let where_ = w.branch.clone().unwrap_or_else(|| "Project folder".into());
    let mut r = row()
        .key(key.clone())
        .role("button")
        .label(format!(
            "{} \u{b7} {where_} \u{b7} {}",
            w.title,
            status.word()
        ))
        .w_full()
        .h(46.0 * theme::text_scale())
        .pl(26.0)
        .pr(10.0)
        .gap(8.0)
        .center_y()
        .radius(ROW_RADIUS)
        .hover_fill(c(SURFACE))
        .hover_group()
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .on_press(move |st: &mut State| {
            if st.work.rename.is_none() {
                open_workspace(st, &id);
            }
        })
        .on_secondary_press(open_menu(target.clone()))
        .child(
            col().grow(1.0).shrink().min_w(0.0).child(title).child(
                row()
                    .gap(4.0)
                    .center_y()
                    .child(icons::icon(
                        &format!("{key}-kind"),
                        if w.branch.is_some() {
                            Icon::GitBranch
                        } else {
                            Icon::Folder
                        },
                        12.0,
                        c(TEXT3),
                    ))
                    .child(
                        text(where_)
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    ),
            ),
        )
        .child(trailing(s, &key, &w.title, target, status, here));
    if here {
        r = r.fill(c(SURFACE2)).a11y_selected(true);
    }
    r
}

fn agent_row(s: &State, a: &Agent, depth: usize) -> El {
    let id = a.session.clone();
    let key = format!("agent/{}", a.session);
    let status = rolled_up(s, a);
    let here = s.sel == Sel::Session(a.session.clone());
    let target = Target::Agent(a.session.clone());
    let mut r = row()
        .key(key.clone())
        .role("button")
        .label(format!("{} \u{b7} {}", a.title, status.word()))
        .w_full()
        .h(30.0 * theme::text_scale())
        .pl(26.0 + 14.0 * depth as f32)
        .pr(10.0)
        .gap(8.0)
        .center_y()
        .radius(ROW_RADIUS)
        .hover_fill(c(SURFACE))
        .hover_group()
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .on_press(move |st: &mut State| open_session_by_id(st, &id))
        .on_secondary_press(open_menu(target.clone()))
        .child(settings_page::provider_icon(
            Some(&a.provider),
            &format!("{key}-icon"),
            true,
        ))
        .child(
            text(a.title.clone())
                .font(body(13.0, if here { 600.0 } else { 400.0 }))
                .color(c(if here { TEXT } else { TEXT2 }))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(trailing(s, &key, &a.title, target, status, here));
    if here {
        r = r.fill(c(SURFACE2)).a11y_selected(true);
    }
    r
}

pub(crate) fn filter_menu(s: &State) -> El {
    shell::status_rows(shell::filter_menu(), s.work.status, |st, v| {
        st.work.status = v
    })
}

// ---------------------------------------------------------------- row menu

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    NewWorkspace,
    NewAgent,
    Rename,
    CopyPath,
    OpenFolder,
    Archive,
    Remove,
}

impl Action {
    fn of(target: &Target) -> &'static [Action] {
        match target {
            Target::Project(_) => &[
                Action::NewWorkspace,
                Action::CopyPath,
                Action::OpenFolder,
                Action::Remove,
            ],
            Target::Workspace(_) => &[
                Action::NewAgent,
                Action::Rename,
                Action::CopyPath,
                Action::OpenFolder,
                Action::Archive,
            ],
            Target::Agent(_) => &[Action::Archive],
        }
    }

    fn look(self) -> (&'static str, Icon) {
        match self {
            Action::NewWorkspace => ("New workspace", Icon::Plus),
            Action::NewAgent => ("New agent here", Icon::Plus),
            Action::Rename => ("Rename", Icon::Pencil),
            Action::CopyPath => ("Copy path", Icon::Copy),
            Action::OpenFolder => ("Open folder", Icon::Folder),
            Action::Archive => ("Archive", Icon::Archive),
            Action::Remove => ("Remove from Work", Icon::X),
        }
    }

    fn key(self) -> String {
        format!("work-menu/{}", self.look().0)
    }
}

fn open_menu(target: Target) -> impl Fn(&mut State, rune::PointerPress, &mut Tx) + 'static {
    move |st, _press, tx| show_menu(st, target.clone(), tx)
}

fn show_menu(s: &mut State, target: Target, tx: &mut Tx) {
    commit_rename(s);
    tx.focus(Action::of(&target)[0].key(), false);
    s.work.menu = Some(Menu { target, index: 0 });
}

fn run(s: &mut State, target: &Target, action: Action, tx: &mut Tx) {
    s.work.menu = None;
    let path = match target {
        Target::Project(id) => project(s, id).map(|p| p.path.clone()),
        Target::Workspace(id) => workspace(s, id).map(|w| w.path.clone()),
        Target::Agent(_) => None,
    }
    .unwrap_or_default();
    match (action, target) {
        (Action::NewWorkspace, Target::Project(id)) => open_new(s, Some(id)),
        (Action::NewAgent, Target::Workspace(id)) => open_in_workspace(s, id),
        (Action::Rename, Target::Workspace(id)) => begin_rename(s, id, tx),
        (Action::CopyPath, _) => tx.copy(path),
        (Action::OpenFolder, _) => {
            if let Err(e) = tx.open_path(path) {
                set_error_note(s, format!("The folder did not open: {e}"));
            }
        }
        (Action::Archive, Target::Workspace(id)) => archive_workspace(s, id, false),
        (Action::Archive, Target::Agent(id)) => archive_agent(s, id),
        (Action::Remove, Target::Project(id)) => remove_project(s, id),
        _ => {}
    }
}

/// Keys of Work's popups; runs before the focused field.
pub(crate) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.work.archive.is_some() && matches!(ev.key, Key::Escape) {
        s.work.archive = None;
        return true;
    }
    if let Some(Menu { target, index }) = s.work.menu.clone() {
        let all = Action::of(&target);
        let to = match ev.key {
            Key::Down => (index + 1) % all.len(),
            Key::Up => (index + all.len() - 1) % all.len(),
            Key::Enter => {
                run(s, &target, all[index], tx);
                return true;
            }
            Key::Escape => {
                s.work.menu = None;
                return true;
            }
            _ => return false,
        };
        s.work.menu = Some(Menu { target, index: to });
        tx.focus(all[to].key(), false);
        return true;
    }
    if s.work.picker.is_some() && matches!(ev.key, Key::Escape) {
        close_picker(s);
        return true;
    }
    lineage::on_key(s, ev)
}

fn menu_card(key: &str, w: f32) -> El {
    col()
        .key(key.to_string())
        .role("menu")
        .w(w)
        .px(6.0)
        .py(6.0)
        .radius(R_MENU)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .shadow(2.0, 8.0, c("#00000055"))
        .transition(enter_snap())
        .motion(motion::POP)
        .enter_in_instant()
}

const MENU_ROW: f32 = 32.0;
const PICKER_LIST_MAX_H: f32 = 260.0;

/// A menu entry's frame; the caller gives it a height and contents.
fn menu_row(key: &str, label: &str) -> El {
    row()
        .key(key.to_string())
        .role("menuitem")
        .label(label.to_string())
        .w_full()
        .px(8.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .shrink_by(0.0)
        .focusable(true)
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .preserve_focus_on_press(true)
}

fn menu_item(key: String, label: &str, icon: Option<(Icon, &str)>, colour: &str) -> El {
    let mut r = menu_row(&key, label).h(MENU_ROW * theme::text_scale());
    if let Some((icon, tint)) = icon {
        r = r.child(icons::icon(&format!("{key}-icon"), icon, 16.0, c(tint)));
    }
    r.child(
        text(label.to_string())
            .font(body(13.0, 500.0))
            .color(c(colour))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate(),
    )
}

fn row_menu(s: &State) -> Option<El> {
    let menu = s.work.menu.as_ref()?;
    let row_key = match &menu.target {
        Target::Project(id) => format!("project/{id}"),
        Target::Workspace(id) => format!("workspace/{id}"),
        Target::Agent(id) => format!("agent/{id}"),
    };
    let mut card = menu_card("work-menu", 196.0);
    for (i, action) in Action::of(&menu.target).iter().enumerate() {
        let (label, icon) = action.look();
        let last = matches!(action, Action::Archive | Action::Remove);
        if last && i > 0 {
            card = card.child(
                hairline_el("work-menu-div", BORDER2)
                    .mt(4.0)
                    .mb(4.0)
                    .shrink_by(0.0),
            );
        }
        let target = menu.target.clone();
        let mut item = menu_item(action.key(), label, Some((icon, TEXT3)), TEXT2)
            .on_press(move |st: &mut State, tx: &mut Tx| run(st, &target, *action, tx));
        if i == menu.index {
            item = item.fill(c(BUBBLE_BOT)).autofocus();
        }
        card = card.child(item);
    }
    let card = dismiss_outside(
        card,
        // The row's own button toggles the menu itself.
        |p: PointerEvent| {
            p.x >= p.w - 40.0
                && p.x <= p.w
                && ((p.y < 0.0 && p.y >= -50.0) || (p.y > p.h && p.y <= p.h + 50.0))
        },
        |st: &mut State| st.work.menu = None,
    );
    Some(card.anchored(row_key, Side::Bottom, Align::End, 4.0))
}

/// Everything of Work that floats over the window; one at a time.
pub(crate) fn overlay_view(s: &State) -> Option<El> {
    row_menu(s)
        .or_else(|| picker_view(s))
        .or_else(|| lineage::tree_view(s))
}

/// The daemon's warnings before archiving would lose work.
pub(crate) fn archive_modal(s: &State) -> Option<El> {
    let ask = s.work.archive.as_ref()?;
    let title = workspace(s, &ask.workspace).map_or("this workspace", |w| &w.title);
    let id = ask.workspace.clone();
    let mut card = col()
        .key("work-archive")
        .role("dialog")
        .label(format!("Archive {title}?"))
        .w(440.0)
        .px(20.0)
        .py(20.0)
        .gap(12.0)
        .radius(R_MODAL)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .transition(enter_card())
        .motion(motion::POP)
        .enter_in_instant()
        .child(
            text(format!("Archive \u{201c}{title}\u{201d}?"))
                .font(body(16.0, 600.0))
                .color(c(TEXT)),
        );
    for (i, warning) in ask.warnings.iter().enumerate() {
        card = card.child(
            row()
                .key(format!("work-archive-warning/{i}"))
                .w_full()
                .gap(10.0)
                .child(
                    el().size(8.0, 8.0)
                        .mt(6.0)
                        .radius(4.0)
                        .fill(c(AMBER))
                        .shrink_by(0.0),
                )
                .child(
                    text(warning.clone())
                        .font(body(14.0, 400.0))
                        .color(c(TEXT2))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .wrap(),
                ),
        );
    }
    Some(
        card.child(
            row()
                .w_full()
                .mt(4.0)
                .gap(8.0)
                .justify_end()
                .child(pill_button(
                    "work-archive-keep".into(),
                    "Keep it".into(),
                    true,
                    |st: &mut State| st.work.archive = None,
                ))
                .child(
                    pill_button(
                        "work-archive-force".into(),
                        if ask.busy {
                            "Archiving\u{2026}"
                        } else {
                            "Archive anyway"
                        }
                        .into(),
                        false,
                        move |st: &mut State| archive_workspace(st, &id, true),
                    )
                    .disabled(ask.busy),
                ),
        ),
    )
}

// ---------------------------------------------------------------- new workspace

/// There is something to type a task for; otherwise the screen is one friendly action.
pub(crate) fn has_composer(s: &State) -> bool {
    !composing(s) || s.work.form.project.is_some()
}

/// Centre of the New workspace screen.
pub(crate) fn hero(s: &State) -> El {
    let folder = match &s.work.form.place {
        Place::Workspace(id) => workspace(s, id),
        _ => None,
    };
    let (title, guide): (String, &str) = if s.work.unsupported {
        (
            "Work needs a newer wotd".into(),
            "Update it in Settings, then come back.",
        )
    } else if !has_composer(s) {
        (
            "Work on your code with agents".into(),
            "Add a project folder. Agents work in it, or in their own\ncopy of it, and you follow along here.",
        )
    } else if let Some(w) = folder {
        (w.title.clone(), "A new agent starts in this workspace.")
    } else {
        (
            "What should we build?".into(),
            "Send without a message to make just the workspace.",
        )
    };
    let mut hero = col()
        .key("empty-centre")
        .w_full()
        .center()
        .gap(8.0)
        .child(
            text(title)
                .key("empty-title")
                .font(body(26.0, 600.0))
                .color(c(TEXT)),
        )
        // Rune has no centred paragraph: short lines, each centred.
        .children(guide.lines().enumerate().map(|(i, line)| {
            text(line.to_string())
                .key(format!("empty-guide/{i}"))
                .font(body(14.0, 400.0))
                .color(c(TEXT3))
        }));
    if !has_composer(s) && !s.work.unsupported {
        hero = hero.child(
            row().mt(12.0).child(
                pill_button("work-add-first".into(), "Add folder".into(), true, |_| {})
                    .on_press(add_folder),
            ),
        );
        hero = hero.children(problem_line(s));
    }
    hero
}

fn problem_line(s: &State) -> Option<El> {
    let why = s.work.problem.as_ref()?;
    Some(
        text(why.clone())
            .key("work-problem")
            .font(body(13.0, 400.0))
            .color(c(RED))
            .max_w(720.0)
            .px(8.0),
    )
}

fn picker_key(which: Picker) -> &'static str {
    match which {
        Picker::Project => "work-pick-project",
        Picker::Place => "work-pick-place",
        Picker::Base => "work-pick-base",
        Picker::Branch => "work-pick-branch",
        Picker::Mode => "work-pick-mode",
    }
}

fn toggle_picker(s: &mut State, which: Picker) {
    let open = s.work.picker == Some(which);
    close_picker(s);
    if open {
        return;
    }
    close_panels(s);
    s.work.picker = Some(which);
    if matches!(which, Picker::Base | Picker::Branch) {
        request_branches(s);
    }
}

fn close_picker(s: &mut State) {
    s.work.picker = None;
    s.work.query.clear();
    s.work.query.focused = false;
}

fn picker_pill(s: &State, which: Picker, icon: Option<Icon>, words: &str, name: &str) -> El {
    let key = picker_key(which);
    let open = s.work.picker == Some(which);
    let mut pill = row()
        .key(key)
        .role("button")
        .label(format!("{name}: {words}"))
        .h(composer::CONTROL)
        .pl(10.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .radius(R_CHIP)
        .shrink()
        .min_w(0.0)
        .max_w(200.0)
        .fill(if open {
            c(BUBBLE_BOT)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .preserve_focus_on_press(true)
        .on_press(move |st: &mut State| toggle_picker(st, which));
    if let Some(icon) = icon {
        pill = pill.child(icons::icon(&format!("{key}-icon"), icon, 16.0, c(TEXT2)));
    }
    pill.child(
        text(words.to_string())
            .font(body(13.0, 500.0))
            .color(c(TEXT2))
            .shrink()
            .min_w(0.0)
            .truncate(),
    )
    .child(centre_chevron(&format!("{key}-chevron"), open))
}

fn base_of(s: &State) -> Option<String> {
    let p = project(s, s.work.form.project.as_deref()?)?;
    s.work.form.base.clone().or(p.default_base.clone())
}

/// What a draft still needs to know, on top of the composer: project, place and branch. While it
/// starts, the progress; after a failure, why.
pub(crate) fn above_composer(s: &State) -> Option<El> {
    if !composing(s) {
        return None;
    }
    let mut out = col().key("work-form").w_full().px(24.0).center();
    out = out.children(problem_line(s));
    if no_agent(s) && s.work.starting.is_none() {
        out = out.child(
            row()
                .key("work-no-agent")
                .w_full()
                .max_w(720.0)
                .pl(8.0)
                .gap(10.0)
                .center_y()
                .child(
                    text("Claude Code or OpenCode must be installed and signed in first.")
                        .font(body(13.0, 400.0))
                        .color(c(TEXT2))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(pill_button(
                    "work-no-agent-fix".into(),
                    "Open settings".into(),
                    false,
                    |st: &mut State| settings_page::open_at(st, settings_page::RailDest::Basics),
                )),
        );
    }
    let mut line = row()
        .key("work-pickers")
        .w_full()
        .max_w(720.0)
        .h(40.0)
        .gap(4.0)
        .center_y();
    if let Some(start) = &s.work.starting {
        line = line
            .pl(10.0)
            .gap(8.0)
            .children(mark("work-starting-mark", Status::Running))
            .child(
                text(start.what.clone())
                    .key("work-starting")
                    .font(body(13.0, 500.0))
                    .color(c(TEXT2)),
            );
        return Some(out.child(line));
    }
    let p = project(s, s.work.form.project.as_deref()?)?;
    line = line.child(picker_pill(
        s,
        Picker::Project,
        Some(Icon::Code),
        &p.name,
        "Project",
    ));
    let (icon, place): (Icon, &str) = match &s.work.form.place {
        Place::Local => (Icon::Folder, "Project folder"),
        Place::NewWorktree => (Icon::Layers, "New worktree"),
        Place::Branch(_) => (Icon::Layers, "Existing branch"),
        Place::Workspace(id) => (
            Icon::Folder,
            workspace(s, id).map_or("Workspace", |w| w.title.as_str()),
        ),
    };
    line = line.child(picker_pill(s, Picker::Place, Some(icon), place, "Where"));
    line = line.children(match &s.work.form.place {
        Place::NewWorktree => Some(picker_pill(
            s,
            Picker::Base,
            Some(Icon::GitBranch),
            &base_of(s).map_or("From the default branch".into(), |b| format!("From {b}")),
            "Start from",
        )),
        Place::Branch(b) => Some(picker_pill(
            s,
            Picker::Branch,
            Some(Icon::GitBranch),
            b.as_deref().unwrap_or("Pick a branch"),
            "Branch",
        )),
        _ => None,
    });
    Some(out.child(line))
}

/// An approval mode: its name, what it does under it, and the tick.
fn mode_row(wire: &str, label: &str, about: &str, on: bool) -> El {
    let key = format!("work-pick/{wire}");
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(8.0)
        .gap(2.0)
        .child(
            text(label.to_string())
                .key(format!("{key}/name"))
                .font(body(13.0, 500.0))
                .color(c(if on { TEXT } else { TEXT2 })),
        )
        .child(
            text(about.to_string())
                .key(format!("{key}/about"))
                .font(body(12.0, 400.0))
                .color(c(TEXT3)),
        );
    let mut r = menu_row(&key, label)
        .role("menuitemradio")
        .py(7.0)
        .shrink_by(0.0)
        .child(words);
    if on {
        r = r.child(icons::icon(
            &format!("{key}-check"),
            Icon::Check,
            14.0,
            c(TEXT),
        ));
    }
    r
}

/// Approval mode in the composer's toolbar; only coding agents have their own.
pub(crate) fn mode_pill(s: &State) -> Option<El> {
    if !in_view(s) {
        return None;
    }
    let now = mode(s);
    let label = MODES.iter().find(|m| m.0 == now).map_or("Ask", |m| m.1);
    Some(picker_pill(s, Picker::Mode, None, label, "Approvals").shrink_by(0.0))
}

fn pick_row(key: String, label: &str, on: bool, icon: Option<Icon>) -> El {
    let mut r = menu_item(
        key.clone(),
        label,
        icon.map(|i| (i, TEXT3)),
        if on { TEXT } else { TEXT2 },
    )
    .role("menuitemradio");
    if on {
        r = r.child(icons::icon(
            &format!("{key}-check"),
            Icon::Check,
            14.0,
            c(TEXT),
        ));
    }
    r
}

fn picker_view(s: &State) -> Option<El> {
    let which = s.work.picker?;
    let q = s.work.query.text.trim().to_lowercase();
    let fits = |t: &str| q.is_empty() || t.to_lowercase().contains(&q);
    let form = &s.work.form;
    let mut card = menu_card(
        "work-picker",
        if which == Picker::Mode { 280.0 } else { 260.0 },
    );
    let mut list = col()
        .key("work-picker-list")
        .w_full()
        .max_h(PICKER_LIST_MAX_H)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    // Rows of a list that can outgrow the card. It needs its height said: with only a maximum,
    // the card is measured by the whole content.
    let mut rows = None;
    match which {
        Picker::Project => {
            rows = Some(s.work.projects.iter().filter(|p| fits(&p.name)).count());
            for p in s.work.projects.iter().filter(|p| fits(&p.name)) {
                let id = p.id.clone();
                let on = form.project.as_deref() == Some(id.as_str());
                list = list.child(
                    pick_row(format!("work-pick/{}", p.id), &p.name, on, None).on_press(
                        move |st: &mut State| {
                            select_project(st, &id);
                            close_picker(st);
                        },
                    ),
                );
            }
        }
        Picker::Place => {
            let is_git = form
                .project
                .as_deref()
                .and_then(|id| project(s, id))
                .is_some_and(|p| p.is_git);
            let mut options = vec![("Project folder", Icon::Folder, Place::Local)];
            if is_git {
                let branch = match &form.place {
                    Place::Branch(b) => b.clone(),
                    _ => None,
                };
                options.push(("New worktree", Icon::Layers, Place::NewWorktree));
                options.push(("Existing branch", Icon::GitBranch, Place::Branch(branch)));
            }
            for (label, icon, place) in options {
                let on = form.place == place;
                list = list.child(
                    pick_row(format!("work-pick/{label}"), label, on, Some(icon)).on_press(
                        move |st: &mut State| {
                            st.work.form.place = place.clone();
                            close_picker(st);
                            // The one place that is not complete yet.
                            if place == Place::Branch(None) {
                                toggle_picker(st, Picker::Branch);
                            }
                        },
                    ),
                );
            }
        }
        Picker::Base | Picker::Branch => {
            let known = form.project.as_ref().and_then(|p| s.work.branches.get(p));
            let now = match &form.place {
                Place::Branch(b) => b.clone(),
                _ => base_of(s),
            };
            let shown = known.into_iter().flatten().filter(|b| fits(b));
            rows = Some(shown.clone().count());
            for b in shown {
                let name = b.clone();
                let on = now.as_ref() == Some(b);
                list = list.child(pick_row(format!("work-pick/{b}"), b, on, None).on_press(
                    move |st: &mut State| {
                        if which == Picker::Base {
                            st.work.form.base = Some(name.clone());
                        } else {
                            st.work.form.place = Place::Branch(Some(name.clone()));
                        }
                        close_picker(st);
                    },
                ));
            }
            let note = match known {
                None => Some("Looking for branches\u{2026}"),
                Some(all) if all.is_empty() => Some("No branches found"),
                _ => None,
            };
            list = list.children(note.map(|n| empty_line("work-pick-note", n)));
        }
        Picker::Mode => {
            for (wire, label, about) in MODES {
                let on = mode(s) == wire;
                list = list.child(mode_row(wire, label, about, on).on_press(
                    move |st: &mut State| {
                        st.work.mode_pick = Some(wire.to_string());
                        close_picker(st);
                    },
                ));
            }
        }
    }
    if let Some(n) = rows {
        // At least one line, for the "looking" and "no branches" notes.
        let h = n.max(1) as f32 * MENU_ROW * theme::text_scale();
        list = list.h(h.min(PICKER_LIST_MAX_H));
    }
    let long = match which {
        Picker::Project => s.work.projects.len() > 8,
        Picker::Base | Picker::Branch => true,
        _ => false,
    };
    if long {
        card = card.child(
            text_input(&s.work.query, body(13.0, 400.0))
                .key("work-picker-search")
                .label("Search")
                .placeholder("Search", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(34.0)
                .px(10.0)
                .mb(6.0)
                .radius(8.0)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER3))
                .shrink_by(0.0)
                .autofocus()
                .on_edit(|st: &mut State| &mut st.work.query),
        );
    }
    card = card.child(list);
    if which == Picker::Project {
        card = card
            .child(
                hairline_el("work-picker-div", BORDER2)
                    .mt(4.0)
                    .mb(4.0)
                    .shrink_by(0.0),
            )
            .child(
                menu_item(
                    "work-add-folder".into(),
                    "Add folder\u{2026}",
                    Some((Icon::Plus, TEXT3)),
                    TEXT2,
                )
                .on_press(add_folder),
            );
    }
    let card = dismiss_outside(
        card,
        // The pill under the card toggles it itself.
        |p: PointerEvent| p.y > p.h && p.y <= p.h + 44.0 && p.x >= 0.0 && p.x <= 200.0,
        close_picker,
    );
    Some(card.anchored(picker_key(which), Side::Top, Align::Start, 6.0))
}

// ---------------------------------------------------------------- agent view

/// In place of the composer under a CLI's own sub-agent: who talks to it, and the way there.
pub(crate) fn native_line(s: &State) -> Option<El> {
    let a = current(s).filter(|a| a.native)?;
    let parent = a.parent.clone();
    let name = parent.as_deref().map_or_else(
        || "Its parent".to_string(),
        |p| format!("\u{201c}{}\u{201d}", lineage::name(s, p)),
    );
    let mut line = row()
        .w_full()
        .max_w(720.0)
        .px(16.0)
        .py(10.0)
        .gap(12.0)
        .center_y()
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .child(
            text(format!(
                "{name} runs this agent and reads its result. You can only watch."
            ))
            .key("work-native-text")
            .font(body(13.0, 400.0))
            .color(c(TEXT2))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .wrap(),
        );
    if let Some(parent) = parent {
        line = line.child(pill_button(
            "work-native-parent".into(),
            "Open parent".into(),
            false,
            move |st: &mut State| open_session_by_id(st, &parent),
        ));
    }
    Some(
        row()
            .key("work-native")
            .w_full()
            .px(24.0)
            .pt(8.0)
            .pb(20.0)
            .center()
            .child(line),
    )
}

/// An agent's question. Every prompt needs an answer before the whole can be sent.
pub(crate) fn question_card(ses: &Session, q: &Question) -> El {
    let (sid, qid) = (ses.id.clone(), q.id.clone());
    let mut card = col()
        .key(format!("question/{}", q.id))
        .w_full()
        .max_w(560.0)
        .px(18.0)
        .py(16.0)
        .gap(16.0)
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .shadow(8.0, 24.0, c("#00000055"))
        .motion(motion::MORPH)
        .transition(enter_card())
        .enter_in_instant()
        .child(
            row()
                .gap(8.0)
                .center_y()
                .children(mark("question-mark", Status::NeedsYou))
                .child(
                    text("Needs your answer")
                        .font(body(13.0, 600.0))
                        .color(c(TEXT2)),
                ),
        );
    for (i, p) in q.prompts.iter().enumerate() {
        card = card.child(prompt_view(&sid, q, i, p));
    }
    let ready = q.answered() && !q.sent;
    let (sid2, qid2) = (sid.clone(), qid.clone());
    card = card.child(
        row()
            .key("question-buttons")
            .w_full()
            .gap(10.0)
            .child(
                pill_button(
                    "question-answer".into(),
                    if q.sent { "Sending\u{2026}" } else { "Answer" }.into(),
                    true,
                    move |st: &mut State| answer(st, &sid, &qid, false),
                )
                .disabled(!ready)
                .opacity(if ready { 1.0 } else { 0.45 }),
            )
            .child(
                pill_button(
                    "question-decline".into(),
                    "Decline".into(),
                    false,
                    move |st: &mut State| answer(st, &sid2, &qid2, true),
                )
                .disabled(q.sent),
            ),
    );
    row()
        .key(format!("question-row/{}", q.id))
        .w_full()
        .justify_start()
        .child(card)
}

fn prompt_view(sid: &str, q: &Question, i: usize, p: &Prompt) -> El {
    let mut out = col().key(format!("prompt/{i}")).w_full().gap(6.0);
    if !p.header.is_empty() {
        out = out.child(
            text(p.header.clone())
                .font(body(13.0, 500.0))
                .color(c(TEXT3)),
        );
    }
    out = out.child(
        text(p.question.clone())
            .font(body(15.0, 600.0))
            .color(c(TEXT))
            .mb(4.0)
            .wrap(),
    );
    if p.multiple && !p.options.is_empty() {
        out = out.child(
            text("Pick any that fit")
                .font(body(13.0, 400.0))
                .color(c(TEXT3)),
        );
    }
    for (n, (label, about)) in p.options.iter().enumerate() {
        let on = p.picked.contains(&n);
        let (sid, qid) = (sid.to_string(), q.id.clone());
        let key = format!("option/{i}/{n}");
        let mut tick = el()
            .key(format!("{key}-tick"))
            .size(18.0, 18.0)
            .center()
            .shrink_by(0.0)
            // Round picks one, square picks several.
            .radius(if p.multiple { 5.0 } else { 9.0 })
            .border(1.5, c(if on { TEXT } else { BORDER3 }))
            .motion(motion::SNAP);
        if on {
            tick = tick.fill(c(TEXT)).child(icons::icon(
                &format!("{key}-check"),
                Icon::Check,
                12.0,
                c(SURFACE),
            ));
        }
        let mut words = col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(text(label.clone()).font(body(14.0, 500.0)).color(c(TEXT)));
        if !about.is_empty() {
            words = words.child(
                text(about.clone())
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3))
                    .wrap(),
            );
        }
        out = out.child(
            row()
                .key(key)
                .role(if p.multiple { "checkbox" } else { "radio" })
                .label(label.clone())
                .a11y_selected(on)
                .w_full()
                .px(12.0)
                .py(9.0)
                .gap(12.0)
                .center_y()
                .radius(10.0)
                .fill(c(if on { BUBBLE_BOT } else { SURFACE2 }))
                .border(1.0, c(if on { BORDER3 } else { BORDER2 }))
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.98)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .focus_ring(1.5, 2.0, c(TEXT))
                .disabled(q.sent)
                .on_press(move |st: &mut State| pick_option(st, &sid, &qid, i, n))
                .child(tick)
                .child(words),
        );
    }
    let (sid, qid) = (sid.to_string(), q.id.clone());
    let hint = if p.options.is_empty() {
        "Your answer"
    } else {
        "Something else\u{2026}"
    };
    out.child(
        text_input(&p.other, body(14.0, 400.0))
            .key(format!("other/{i}"))
            .label(format!("{hint} \u{b7} {}", p.question))
            .placeholder(hint, c(TEXT3))
            .color(c(TEXT))
            .align_y(Align::Center)
            .w_full()
            .h(40.0)
            .px(12.0)
            .radius(10.0)
            .fill(c(SURFACE2))
            .border(1.0, c(if p.other.focused { TEXT } else { BORDER2 }))
            .motion(motion::SNAP)
            .on_edit(move |st: &mut State| other_mut(st, &sid, &qid, i)),
    )
}

// ---------------------------------------------------------------- snap scenes

/// Two projects and a family of agents that a chat started.
fn seed(s: &mut State) {
    let now = now_ms();
    let agent =
        |id: &str, w: &str, title: &str, provider: &str, status: &str, parent: Option<&str>| {
            serde_json::json!({
                "session": id, "workspace": w, "title": title, "provider": provider, "mode": "auto",
                "model": if provider == "opencode" { "opencode/big-pickle" } else { "sonnet" },
                "status": status, "parent": parent, "native": id.starts_with("native"),
                "error": (id == "a-docs").then_some("The agent stopped unexpectedly."),
                "created_at_ms": now, "updated_at_ms": now,
            })
        };
    handle(
        s,
        &serde_json::json!({
            "type": "work",
            "projects": [
                { "id": "shop", "name": "Corner shop", "path": "/code/shop", "is_git": true, "default_base": "main" },
                { "id": "notes", "name": "Notes", "path": "/code/notes", "is_git": false },
            ],
            "workspaces": [
                { "id": "w-pay", "project": "shop", "title": "Checkout rewrite", "path": "/code/shop-pay", "kind": "worktree", "branch": "work/checkout-rewrite" },
                { "id": "w-docs", "project": "shop", "title": "Refresh the docs", "path": "/code/shop-docs", "kind": "worktree", "branch": "work/docs" },
                { "id": "w-main", "project": "shop", "title": "Corner shop", "path": "/code/shop", "kind": "local", "branch": "main" },
                { "id": "w-notes", "project": "notes", "title": "Notes", "path": "/code/notes", "kind": "local" },
            ],
            "agents": [
                agent("a-lead", "w-pay", "Plan the checkout rewrite", "claude-code", "running", Some("demo-chat-1")),
                agent("a-api", "w-pay", "Payment API", "opencode", "running", Some("a-lead")),
                agent("a-form", "w-pay", "Card form", "claude-code", "awaiting_approval", Some("a-lead")),
                agent("a-test", "w-pay", "Checkout tests", "opencode", "idle", Some("a-lead")),
                agent("native-1", "w-pay", "Find every price rounding", "opencode", "running", Some("a-api")),
                agent("a-docs", "w-docs", "Refresh the docs", "opencode", "idle", None),
                agent("a-tidy", "w-main", "Tidy the README", "claude-code", "idle", None),
            ],
        }),
    );
    s.work.seen.insert("a-tidy".into(), now);
}

fn say(s: &mut State, id: &str, events: &[serde_json::Value]) {
    for ev in events {
        let seq = s.session(id).map_or(0, |x| x.seq) + 1;
        apply_delta(
            s,
            &serde_json::json!({ "session": id, "seq": seq, "event": ev }),
        );
    }
}

fn open_seeded(s: &mut State, id: &str) {
    seed(s);
    open_session_by_id(s, id);
    say(
        s,
        id,
        &[
            serde_json::json!({"type": "user_message", "turn": "w0", "text": "Move the checkout to the new payment API. Split it up if that helps."}),
            serde_json::json!({"type": "assistant_text_delta", "turn": "w0", "text": "I'll read the current flow first, then hand out the parts."}),
            serde_json::json!({"type": "assistant_message_done", "turn": "w0"}),
            serde_json::json!({"type": "tool_call_started", "turn": "w0", "call": "w1", "tool": "read", "args": {"path": "src/checkout.ts"}}),
            serde_json::json!({"type": "tool_call_finished", "turn": "w0", "call": "w1", "ok": true, "output": "ok"}),
            serde_json::json!({"type": "assistant_text_delta", "turn": "w1", "text": "Three parts can go side by side: the API, the card form and the tests. I started one agent for each."}),
            serde_json::json!({"type": "assistant_message_done", "turn": "w1"}),
        ],
    );
}

pub(crate) fn empty_scene(s: &mut State) {
    handle(s, &serde_json::json!({ "type": "work" }));
    open_new(s, None);
}

pub(crate) fn new_scene(s: &mut State) {
    seed(s);
    open_new(s, Some("shop"));
}

pub(crate) fn agent_scene(s: &mut State) {
    open_seeded(s, "a-lead");
}

pub(crate) fn question_scene(s: &mut State) {
    open_seeded(s, "a-form");
    say(
        s,
        "a-form",
        &[
            serde_json::json!({"type": "question_requested", "question": { "id": "q1", "prompts": [
                { "header": "Saved cards", "question": "Should returning customers see their saved card first?", "multiple": false, "options": [
                    { "label": "Yes, preselect it", "description": "One step less for most people" },
                    { "label": "No, always ask", "description": "" },
                ]},
                { "header": "Wallets", "question": "Which wallets do we support at launch?", "multiple": true, "options": [
                    { "label": "Apple Pay", "description": "" },
                    { "label": "Google Pay", "description": "" },
                ]},
            ]}}),
        ],
    );
    pick_option(s, "a-form", "q1", 0, 0);
}

pub(crate) fn lineage_scene(s: &mut State) {
    open_seeded(s, "native-1");
    s.work.tree = Some(0);
}

pub(crate) fn archive_scene(s: &mut State) {
    agent_scene(s);
    s.work.archive = Some(ArchiveAsk {
        workspace: "w-pay".into(),
        warnings: vec![
            "3 files have changes that are not committed.".into(),
            "2 agents are still running.".into(),
        ],
        busy: false,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Section;
    use rune::{Env, Runtime};
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader};

    type Peer = BufReader<crate::ipc::Stream>;

    /// State talking to a fake daemon; the reader sees every line it is sent.
    fn online() -> (State, Peer) {
        let mut s = demo_state();
        let (mine, peer) = crate::ipc::stream_pair();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        *s.writer.lock().unwrap() = Some(mine);
        s.demo = false;
        s.connected = true;
        (s, BufReader::new(peer))
    }

    /// The next op of this type, skipping others.
    fn sent(peer: &mut Peer, kind: &str) -> Value {
        loop {
            let mut line = String::new();
            peer.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["op"]["type"] == kind {
                return v;
            }
        }
    }

    fn rt(w: f32, h: f32, scene: fn(&mut State)) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(demo_state(), view, (w, h), env);
        r.poll = Some(poll);
        r.update(|s, _| scene(s));
        settle(&mut r);
        r
    }

    fn settle(r: &mut Runtime<State>) {
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
    }

    fn tap(r: &mut Runtime<State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        settle(r);
    }

    fn rect(r: &Runtime<State>, key: &str) -> [f32; 4] {
        r.elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("{key} shown"))
            .rect
    }

    fn has(r: &Runtime<State>, key: &str) -> bool {
        r.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn open(s: &State) -> &str {
        match &s.sel {
            Sel::Session(id) => id,
            Sel::Draft => "",
        }
    }

    #[test]
    fn one_status_per_row_and_the_badge_counts_what_waits() {
        let mut s = demo_state();
        seed(&mut s);
        let of = |s: &State, id: &str| status_of(s, agent(s, id).unwrap());
        assert_eq!(of(&s, "a-form"), Status::NeedsYou);
        assert_eq!(of(&s, "a-docs"), Status::Failed);
        assert_eq!(of(&s, "a-api"), Status::Running);
        assert_eq!(of(&s, "a-test"), Status::Done, "finished, not looked at");
        assert_eq!(of(&s, "a-tidy"), Status::Idle);
        assert_eq!(workspace_status(&s, "w-pay"), Status::NeedsYou);
        assert_eq!(workspace_status(&s, "w-notes"), Status::Idle);
        assert_eq!(waiting(&s), 1);
        open_session_by_id(&mut s, "a-test");
        assert!(tick(&mut s));
        assert_eq!(of(&s, "a-test"), Status::Idle, "opening it is looking");
        assert!(!tick(&mut s), "nothing more to do");
    }

    #[test]
    fn family_steps_and_roll_up() {
        use lineage::*;
        let mut s = demo_state();
        seed(&mut s);
        assert_eq!(
            ancestors(&s, "native-1"),
            ["demo-chat-1", "a-lead", "a-api"]
        );
        for id in ["demo-chat-1", "a-lead"] {
            assert!(waiting_below(&s, id), "{id} shows that a descendant waits");
        }
        assert!(!waiting_below(&s, "a-api") && !waiting_below(&s, "a-form"));
        open_session_by_id(&mut s, "a-api");
        assert_eq!(step(&s, Step::Parent).as_deref(), Some("a-lead"));
        assert_eq!(step(&s, Step::Child).as_deref(), Some("native-1"));
        assert_eq!(step(&s, Step::Next).as_deref(), Some("a-form"));
        assert_eq!(step(&s, Step::Previous).as_deref(), Some("a-test"), "wraps");
        open_session_by_id(&mut s, "a-docs");
        assert_eq!(step(&s, Step::Next), None, "alone in its workspace");
        // A damaged record must not hang the window.
        s.work
            .agents
            .iter_mut()
            .find(|a| a.session == "a-lead")
            .unwrap()
            .parent = Some("native-1".into());
        assert!(ancestors(&s, "a-lead").len() < 4);
        assert!(tree(&s, "a-lead").len() < 7);
    }

    #[test]
    fn start_sends_the_form_and_opens_the_agent() {
        let (mut s, mut peer) = online();
        seed(&mut s);
        open_new(&mut s, Some("shop"));
        s.draft_provider = Some("opencode".into());
        s.draft_model = Some("opencode/big-pickle".into());
        s.work.mode_pick = Some("yolo".into());
        s.work.form.base = Some("dev".into());
        s.draft = TextEdit::new("Fix the cart");
        send_current(&mut s, &mut Tx::default());
        let op = sent(&mut peer, "start_work");
        assert_eq!(
            op["op"]["placement"],
            json!({ "type": "new_worktree", "base": "dev" })
        );
        let a = &op["op"]["agent"];
        assert_eq!(a["provider"], "opencode");
        assert_eq!(a["model"], "opencode/big-pickle");
        assert_eq!(a["mode"], "yolo");
        assert_eq!(a["text"], "Fix the cart");
        assert!(s.work.starting.is_some() && s.draft.text.is_empty());
        send_current(&mut s, &mut Tx::default());
        apply_message(
            &mut s,
            &json!({ "type": "work_started", "req_id": op["req_id"],
                "workspace": { "id": "w-new", "project": "shop", "title": "Fix the cart", "path": "/x" },
                "agent": { "session": "a-new", "workspace": "w-new", "title": "Fix the cart",
                    "provider": "opencode", "mode": "yolo", "status": "running" } }),
        );
        assert_eq!(open(&s), "a-new");
        assert!(s.work.starting.is_none());
        let sub = sent(&mut peer, "subscribe");
        assert_eq!(sub["op"]["since_seq"], 0, "snapshots carry no tool calls");
        // The next workspace of this project starts from the same choices.
        open_new(&mut s, Some("shop"));
        assert_eq!(s.work.form.base.as_deref(), Some("dev"));
        assert_eq!(mode(&s), "yolo");
    }

    #[test]
    fn a_failed_start_keeps_the_draft_and_says_why() {
        let (mut s, mut peer) = online();
        seed(&mut s);
        open_new(&mut s, Some("shop"));
        s.draft = TextEdit::new("Fix the cart");
        send_current(&mut s, &mut Tx::default());
        let op = sent(&mut peer, "start_work");
        apply_message(
            &mut s,
            &json!({ "type": "error", "req_id": op["req_id"], "message": "That branch exists." }),
        );
        assert_eq!(s.draft.text, "Fix the cart");
        assert_eq!(s.work.problem.as_deref(), Some("That branch exists."));
        assert!(s.work.starting.is_none() && composing(&s));
        // Lost with the connection: the same try again is the same start, an edited one is not.
        send_current(&mut s, &mut Tx::default());
        let first = sent(&mut peer, "start_work");
        apply_message(&mut s, &json!({ "type": "_daemon", "state": "offline" }));
        assert_eq!(s.draft.text, "Fix the cart");
        s.connected = true;
        send_current(&mut s, &mut Tx::default());
        let again = sent(&mut peer, "start_work");
        assert_eq!(first["op"], again["op"]);
        apply_message(&mut s, &json!({ "type": "_daemon", "state": "offline" }));
        s.draft = TextEdit::new("Something else");
        send_current(&mut s, &mut Tx::default());
        let other = sent(&mut peer, "start_work");
        assert_ne!(
            first["op"]["idempotency_key"],
            other["op"]["idempotency_key"]
        );
    }

    #[test]
    fn no_message_makes_just_the_workspace() {
        let (mut s, mut peer) = online();
        seed(&mut s);
        open_new(&mut s, Some("notes"));
        assert_eq!(s.work.form.place, Place::Local, "no git, no worktree");
        send_current(&mut s, &mut Tx::default());
        let op = sent(&mut peer, "start_work");
        assert!(op["op"]["agent"].is_null());
        // The user has moved on: the answer must not pull them back.
        open_session_by_id(&mut s, "demo-chat-1");
        apply_message(
            &mut s,
            &json!({ "type": "work_started", "req_id": op["req_id"],
                "workspace": { "id": "w-x", "project": "notes", "title": "Notes", "path": "/x" } }),
        );
        assert_eq!(open(&s), "demo-chat-1");
        assert!(workspace(&s, "w-x").is_some());
    }

    #[test]
    fn work_changed_refetches_once_at_a_time() {
        let (mut s, mut peer) = online();
        let push = json!({ "type": "work_changed" });
        for _ in 0..3 {
            apply_message(&mut s, &push);
        }
        let first = sent(&mut peer, "list_work");
        apply_message(
            &mut s,
            &json!({ "type": "work", "req_id": first["req_id"] }),
        );
        let second = sent(&mut peer, "list_work");
        apply_message(
            &mut s,
            &json!({ "type": "work", "req_id": second["req_id"] }),
        );
        assert!(s.pending.is_empty(), "three pushes, two fetches");
        // The chat list knows nothing of coding agents and must not drop an open one.
        seed(&mut s);
        open_session_by_id(&mut s, "a-lead");
        apply_message(&mut s, &json!({ "type": "sessions", "sessions": [] }));
        assert!(s.session("a-lead").is_some());
    }

    #[test]
    fn an_old_daemon_is_said_once_without_an_error() {
        let (mut s, _peer) = online();
        on_connected(&mut s);
        let old = "invalid message: unknown variant `list_work`";
        apply_message(&mut s, &json!({ "type": "error", "message": old }));
        assert!(s.work.unsupported && s.error_note.is_empty());
    }

    #[test]
    fn questions_are_answered_prompt_by_prompt() {
        let (mut s, mut peer) = online();
        question_scene(&mut s);
        answer(&mut s, "a-form", "q1", false);
        assert!(!s.cur().unwrap().questions[0].sent, "second prompt is open");
        // One answer: another option replaces it, and so does typed text.
        pick_option(&mut s, "a-form", "q1", 0, 1);
        assert_eq!(s.cur().unwrap().questions[0].prompts[0].picked, [1]);
        other_mut(&mut s, "a-form", "q1", 0).insert("Ask once");
        pick_option(&mut s, "a-form", "q1", 1, 1);
        pick_option(&mut s, "a-form", "q1", 1, 0);
        other_mut(&mut s, "a-form", "q1", 1).insert("Link");
        answer(&mut s, "a-form", "q1", false);
        let op = sent(&mut peer, "answer_question");
        assert_eq!(
            op["op"]["answers"],
            json!([["Ask once"], ["Apple Pay", "Google Pay", "Link"]])
        );
        // Refused: it can be sent again. Declining sends no answers.
        apply_message(
            &mut s,
            &json!({ "type": "error", "req_id": op["req_id"], "message": "no" }),
        );
        answer(&mut s, "a-form", "q1", true);
        assert!(sent(&mut peer, "answer_question")["op"]["answers"].is_null());
        say(
            &mut s,
            "a-form",
            &[json!({ "type": "question_resolved", "id": "q1" })],
        );
        let ses = s.cur().unwrap();
        assert!(ses.questions.is_empty());
        assert_eq!(ses.status, "running");
    }

    #[test]
    fn archive_asks_before_it_forces() {
        let (mut s, mut peer) = online();
        agent_scene(&mut s);
        archive_workspace(&mut s, "w-pay", false);
        let op = sent(&mut peer, "archive_workspace");
        assert_eq!(op["op"]["force"], false);
        apply_message(
            &mut s,
            &json!({ "type": "work_archive", "req_id": op["req_id"], "archived": false,
                "warnings": ["3 files are not committed."] }),
        );
        assert_eq!(s.work.archive.as_ref().unwrap().warnings.len(), 1);
        assert!(workspace(&s, "w-pay").is_some());
        archive_workspace(&mut s, "w-pay", true);
        let op = sent(&mut peer, "archive_workspace");
        assert_eq!(op["op"]["force"], true);
        apply_message(
            &mut s,
            &json!({ "type": "work_archive", "req_id": op["req_id"], "archived": true }),
        );
        assert!(s.work.archive.is_none() && workspace(&s, "w-pay").is_none());
        assert!(composing(&s), "its open agent is gone");
    }

    #[test]
    fn messages_to_an_agent_carry_what_the_composer_shows() {
        let (mut s, mut peer) = online();
        agent_scene(&mut s);
        s.draft_effort = Some("auto".into());
        s.work.mode_pick = Some("ask".into());
        s.draft = TextEdit::new("/compact");
        send_current(&mut s, &mut Tx::default());
        let op = sent(&mut peer, "send_message");
        assert_eq!(op["op"]["text"], "/compact", "the agent's own command");
        assert_eq!(
            op["op"]["options"],
            json!({ "effort": "auto", "mode": "ask", "models": ["sonnet"] })
        );
    }

    #[test]
    fn rail_goes_to_work_and_back_to_the_chat() {
        let mut r = rt(1280.0, 800.0, |s| {
            seed(s);
            open_session_by_id(s, "demo-chat-1");
        });
        assert!(has(&r, "rail/work-badge"));
        assert!(has(&r, "agent-chip/a-lead"), "agents a chat started");
        tap(&mut r, "agent-chip/a-lead");
        assert_eq!(open(&r.state), "a-lead");
        assert_eq!(shell::active_section(&r.state), Some(Section::Work));
        assert!(!has(&r, "centre-bot-pill") && !has(&r, "overflow-btn"));
        tap(&mut r, "crumb/demo-chat-1");
        assert_eq!(open(&r.state), "demo-chat-1");
        tap(&mut r, "rail/work");
        assert_eq!(open(&r.state), "a-lead", "Work opens where it was left");
        tap(&mut r, "rail/chats");
        assert_eq!(open(&r.state), "demo-chat-1");
    }

    #[test]
    fn keyboard_walks_the_family() {
        let mut r = rt(1280.0, 800.0, agent_scene);
        r.update(|s, tx| {
            open_session_by_id(s, "a-api");
            tx.focus("composer", false);
        });
        settle(&mut r);
        let walk = |r: &mut Runtime<State>, key: Key| {
            r.key(rune::KeyEvent {
                key,
                mods: rune::Mods::CMD | rune::Mods::ALT,
            });
            settle(r);
        };
        walk(&mut r, Key::Up);
        assert_eq!(open(&r.state), "a-lead");
        walk(&mut r, Key::Down);
        assert_eq!(open(&r.state), "a-api", "first child");
        walk(&mut r, Key::Right);
        assert_eq!(open(&r.state), "a-form", "next sibling");
        walk(&mut r, Key::Left);
        assert_eq!(open(&r.state), "a-api");
    }

    #[test]
    fn a_chat_tree_reaches_its_agents() {
        let mut r = rt(1280.0, 800.0, |s| {
            seed(s);
            open_session_by_id(s, "demo-chat-1");
        });
        assert!(has(&r, "agent-strip") && has(&r, "tree-btn"));
        tap(&mut r, "tree-btn");
        assert!(has(&r, "tree/demo-chat-1") && has(&r, "tree/a-form"));
        tap(&mut r, "tree/a-form");
        assert_eq!(open(&r.state), "a-form");
        assert_eq!(shell::active_section(&r.state), Some(Section::Work));
        assert!(
            has(&r, "crumb/demo-chat-1"),
            "the way back is the first crumb"
        );
    }

    #[test]
    fn question_card_takes_answers() {
        let mut r = rt(1280.0, 900.0, question_scene);
        assert!(has(&r, "question/q1") && has(&r, "option/1/1") && has(&r, "question-answer"));
        tap(&mut r, "option/0/1");
        tap(&mut r, "option/1/1");
        tap(&mut r, "option/1/0");
        let q = &r.state.cur().unwrap().questions[0];
        assert_eq!(q.prompts[0].picked, [1], "one choice replaces another");
        assert_eq!(q.prompts[1].picked, [0, 1], "several fit together");
    }

    #[test]
    fn panel_lists_searches_and_folds() {
        let mut r = rt(1280.0, 900.0, new_scene);
        for key in [
            "workspace/w-pay",
            "agent/a-lead",
            "agent/a-api",
            "workspace/w-docs",
        ] {
            assert!(has(&r, key), "{key}");
        }
        assert!(
            !has(&r, "agent/a-docs"),
            "one agent needs no row of its own"
        );
        assert!(!has(&r, "agent/native-1"));
        r.update(|s, _| s.search = TextEdit::new("card form"));
        settle(&mut r);
        assert!(has(&r, "agent/a-form") && !has(&r, "agent/a-api"));
        assert!(!has(&r, "workspace/w-docs") && !has(&r, "project/notes"));
        r.update(|s, _| s.search.clear());
        settle(&mut r);
        tap(&mut r, "project/shop");
        assert!(!has(&r, "workspace/w-pay"));
        assert!(has(&r, "project/shop-mark"), "folded, it still says so");
        r.update(|s, _| {
            s.work.folded.clear();
            s.work.status = StatusFilter::NeedsApproval;
        });
        settle(&mut r);
        assert!(has(&r, "agent/a-form") && !has(&r, "workspace/w-docs"));
    }

    #[test]
    fn row_menu_renames_and_the_escape_key_closes() {
        let mut r = rt(1280.0, 900.0, new_scene);
        tap(&mut r, "workspace/w-docs-menu");
        assert!(has(&r, "work-menu"));
        tap(&mut r, "workspace/w-docs-menu");
        assert!(!has(&r, "work-menu"), "the button toggles");
        tap(&mut r, "workspace/w-docs-menu");
        tap(&mut r, "work-menu/Rename");
        assert!(has(&r, "work-rename/w-docs"));
        r.update(|s, _| {
            s.work.rename_draft = TextEdit::new("Docs");
            commit_rename(s);
        });
        assert_eq!(workspace(&r.state, "w-docs").unwrap().title, "Docs");
        tap(&mut r, "workspace/w-docs-menu");
        r.key(rune::KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::default(),
        });
        settle(&mut r);
        assert!(!has(&r, "work-menu"));
    }

    #[test]
    fn a_long_picker_list_does_not_stretch_its_card() {
        let mut r = rt(900.0, 900.0, new_scene);
        tap(&mut r, "work-pick-base");
        r.update(|s, _| {
            let many = (0..40).map(|i| format!("work/b{i}")).collect();
            s.work.branches.insert("shop".into(), many);
        });
        settle(&mut r);
        let card = rect(&r, "work-picker");
        assert!(card[3] < 320.0, "card fits its capped list: {card:?}");
    }

    #[test]
    fn mode_descriptions_sit_under_their_names() {
        let mut r = rt(900.0, 600.0, new_scene);
        tap(&mut r, "work-pick-mode");
        for (wire, ..) in MODES {
            let row = rect(&r, &format!("work-pick/{wire}"));
            let name = rect(&r, &format!("work-pick/{wire}/name"));
            let about = rect(&r, &format!("work-pick/{wire}/about"));
            assert!(name[1] + name[3] <= about[1] + 0.5, "{wire}: no overlap");
            assert!(about[0] + about[2] <= row[0] + row[2], "{wire}: inside");
            assert!(about[1] + about[3] <= row[1] + row[3], "{wire}: inside");
        }
    }

    #[test]
    fn form_pickers_change_where_it_starts() {
        let mut r = rt(900.0, 600.0, new_scene);
        assert!(has(&r, "work-pick-base"));
        tap(&mut r, "work-pick-place");
        tap(&mut r, "work-pick/Existing branch");
        assert!(has(&r, "work-picker-search"), "asks for the branch at once");
        assert!(!can_start(&r.state, true), "not before one is picked");
        r.update(|s, _| {
            s.work
                .branches
                .insert("shop".into(), vec!["fix/tax".into()]);
        });
        settle(&mut r);
        tap(&mut r, "work-pick/fix/tax");
        assert_eq!(
            r.state.work.form.place,
            Place::Branch(Some("fix/tax".into()))
        );
        tap(&mut r, "work-pick-project");
        tap(&mut r, "work-pick/notes");
        assert!(!has(&r, "work-pick-base") && !has(&r, "work-pick-branch"));
        tap(&mut r, "work-pick-mode");
        tap(&mut r, "work-pick/yolo");
        assert_eq!(mode(&r.state), "yolo");
    }

    #[test]
    fn first_run_offers_one_action() {
        let r = rt(900.0, 600.0, empty_scene);
        assert!(has(&r, "work-add-first") && !has(&r, "composer"));
    }

    #[test]
    fn a_native_agent_is_read_only_and_the_tree_opens_others() {
        let mut r = rt(900.0, 600.0, lineage_scene);
        assert!(has(&r, "work-native") && !has(&r, "composer"));
        assert!(has(&r, "crumb-more"), "three ancestors collapse");
        assert!(!has(&r, "crumb/a-lead") && has(&r, "crumb/a-api"));
        for id in ["demo-chat-1", "a-lead", "a-api", "a-form", "native-1"] {
            assert!(has(&r, &format!("tree/{id}")), "{id}");
        }
        tap(&mut r, "tree/a-form");
        assert_eq!(open(&r.state), "a-form");
        assert!(!has(&r, "tree-card") && has(&r, "composer"));
    }

    /// Thirty agents: the strip stays one line and never hides the one that waits.
    #[test]
    fn many_children_stay_usable() {
        let mut r = rt(900.0, 600.0, |s| {
            agent_scene(s);
            let child = agent(s, "a-test").unwrap().clone();
            for i in 0..30 {
                s.work.agents.push(Agent {
                    session: format!("m{i}"),
                    title: format!("Part {i} of the long migration"),
                    status: if i == 29 { "awaiting_approval" } else { "idle" }.into(),
                    ..child.clone()
                });
            }
        });
        assert!(has(&r, "agent-chip/m29") && has(&r, "agent-strip-more"));
        let strip = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("agent-strip-inner"))
            .unwrap()
            .rect;
        for e in r.elements() {
            if e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("agent-chip/"))
            {
                assert!(e.rect[0] + e.rect[2] <= strip[0] + strip[2] + 0.5);
                assert!(e.rect[2] >= 60.0, "still readable: {:?}", e.rect);
            }
        }
        tap(&mut r, "tree-btn");
        let card = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("tree-card"))
            .unwrap()
            .rect;
        assert!(card[1] + card[3] <= 600.0, "the tree scrolls: {card:?}");
    }
}
