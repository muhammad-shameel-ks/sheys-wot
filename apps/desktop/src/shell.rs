//! The app shell: window strip, icon rail, section panel and the inset surface around the page.
//!
//! Every rail destination is one row of [`SECTIONS`]. A section either owns a list panel beside
//! the chat ([`Body::Panel`]) or is a full page ([`Body::Page`]); to add one, add its
//! [`Section`] id, its row, and for a panel one function that builds the list.

use super::*;
use crate::{R_CHIP, R_CONTROL, R_INNER, R_MENU};
use settings_page::RailDest;

/// Icon rail width.
pub(crate) const RAIL_W: f32 = 56.0;
/// Section panel width.
pub(crate) const PANEL_W: f32 = 260.0;
/// Top strip: traffic lights, window drag and the panel toggle.
pub(crate) const STRIP_H: f32 = 36.0;
/// Window background left visible right of and below the surface.
pub(crate) const INSET: f32 = 8.0;
/// Corner radius of the inset surface. Rows sit `PANEL_PAD` inside it, so their radius is
/// `SURFACE_RADIUS - PANEL_PAD`.
pub(crate) const SURFACE_RADIUS: f32 = 18.0;
const PANEL_PAD: f32 = 8.0;
pub(crate) const ROW_RADIUS: f32 = SURFACE_RADIUS - PANEL_PAD; // = R_CONTROL
/// Panel header height; equal to the chat header's, so both rows of controls share a centreline.
pub(crate) const HEADER_H: f32 = 56.0;
/// Below this width the chat column is unusable, so the panel makes room for it.
pub(crate) const MIN_MAIN_W: f32 = 400.0;
const CHAT_ROW_H: f32 = 34.0;

// ---------------------------------------------------------------- state

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Section {
    #[default]
    Chats,
    Work,
    Wots,
    Jobs,
    Memory,
    Skills,
    Mcp,
    Secrets,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum StatusFilter {
    #[default]
    All,
    Running,
    NeedsApproval,
}

impl StatusFilter {
    const ALL: [(StatusFilter, &'static str); 3] = [
        (StatusFilter::All, "All"),
        (StatusFilter::Running, "Running"),
        (StatusFilter::NeedsApproval, "Needs approval"),
    ];
}

/// One row of the virtual Chats list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChatRow {
    Group(&'static str),
    /// Index into `State::chat_order`.
    Chat(usize),
}

#[derive(Default)]
pub(crate) struct ShellState {
    /// Section whose panel is (or would be) shown. Always a panel section.
    pub section: Section,
    /// Settings content is open as a page inside the surface, not as the Settings modal.
    pub page: bool,
    /// The user hid the panel (`desktop.json` `panel_collapsed`).
    pub collapsed: bool,
    pub filter_open: bool,
    pub chat_status: StatusFilter,
    /// Chats: only this wot's.
    pub chat_bot: Option<String>,
    pub wot_status: StatusFilter,
    /// `State::chat_order` with its recency headings, for the virtual list.
    pub chat_rows: Vec<ChatRow>,
}

// ---------------------------------------------------------------- sections

enum Body {
    Panel(Panel),
    Page(RailDest),
}

struct Panel {
    list: fn(&State) -> El,
    search_hint: &'static str,
    add_label: &'static str,
    add: fn(&mut State),
    filter: Option<Filter>,
    /// How many entries wait for the user's approval (the rail badge).
    waiting: fn(&State) -> usize,
}

struct Filter {
    menu: fn(&State) -> El,
    active: fn(&State) -> bool,
}

struct SectionDef {
    id: Section,
    slug: &'static str,
    label: &'static str,
    icon: icons::Icon,
    body: Body,
}

static SECTIONS: [SectionDef; 8] = [
    SectionDef {
        id: Section::Wots,
        slug: "wots",
        label: "Wots",
        icon: icons::Icon::Bot,
        body: Body::Panel(Panel {
            list: wots_panel,
            search_hint: "Search wots",
            add_label: "New wot",
            add: wot_admin::open_new,
            filter: Some(Filter {
                menu: wots_filter_menu,
                active: |s| s.shell.wot_status != StatusFilter::All,
            }),
            waiting: |s| {
                s.bots
                    .iter()
                    .filter(|b| wot_matches_status(s, b, StatusFilter::NeedsApproval))
                    .count()
            },
        }),
    },
    SectionDef {
        id: Section::Chats,
        slug: "chats",
        label: "Chats",
        icon: icons::Icon::MessageCircle,
        body: Body::Panel(Panel {
            list: chats_panel,
            search_hint: "Search chats",
            add_label: "New chat",
            add: new_chat,
            filter: Some(Filter {
                menu: chats_filter_menu,
                active: |s| {
                    s.shell.chat_status != StatusFilter::All || chat_bot_filter(s).is_some()
                },
            }),
            waiting: |s| {
                s.sessions
                    .iter()
                    .filter(|x| x.kind.as_deref() == Some("chat") && session_needs_approval(x))
                    .count()
            },
        }),
    },
    SectionDef {
        id: Section::Work,
        slug: "work",
        label: "Work",
        icon: icons::Icon::Code,
        body: Body::Panel(Panel {
            list: work_page::panel,
            search_hint: "Search work",
            add_label: "New workspace",
            add: |s| work::open_new(s, None),
            filter: Some(Filter {
                menu: work_page::filter_menu,
                active: |s| s.work.status != StatusFilter::All,
            }),
            waiting: work::waiting,
        }),
    },
    SectionDef {
        id: Section::Jobs,
        slug: "jobs",
        label: "Jobs",
        icon: icons::Icon::Clock,
        body: Body::Page(RailDest::Jobs),
    },
    SectionDef {
        id: Section::Memory,
        slug: "memory",
        label: "Memory",
        icon: icons::Icon::Brain,
        body: Body::Page(RailDest::Memory),
    },
    SectionDef {
        id: Section::Skills,
        slug: "skills",
        label: "Skills",
        icon: icons::Icon::Sparkles,
        body: Body::Page(RailDest::Skills),
    },
    SectionDef {
        id: Section::Mcp,
        slug: "mcp",
        label: "MCP",
        icon: icons::Icon::Plug,
        body: Body::Page(RailDest::Mcp),
    },
    SectionDef {
        id: Section::Secrets,
        slug: "secrets",
        label: "Secrets",
        icon: icons::Icon::KeyRound,
        body: Body::Page(RailDest::Secrets),
    },
];

/// Whether `dest` has its own rail item (and so opens as a page, not in the Settings modal).
pub(crate) fn has_page(dest: RailDest) -> bool {
    SECTIONS
        .iter()
        .any(|d| matches!(d.body, Body::Page(p) if p == dest))
}

/// The page shown inside the surface instead of panel and chat, if any.
pub(crate) fn page(s: &State) -> Option<RailDest> {
    (s.settings_open && s.shell.page).then(|| settings_page::selected_dest(s))
}

/// The rail item that matches the screen; `None` while the Settings modal is up.
pub(crate) fn active_section(s: &State) -> Option<Section> {
    if let Some(dest) = page(s) {
        return SECTIONS
            .iter()
            .find(|d| matches!(d.body, Body::Page(p) if p == dest))
            .map(|d| d.id);
    }
    (!s.settings_open).then_some(s.shell.section)
}

/// What the side panel takes from the surface, its gap included.
fn side_width(s: &State, win_w: f32) -> f32 {
    side_panel::width(s, win_w - RAIL_W - INSET).map_or(0.0, |w| w + INSET)
}

/// Whether a panel fits beside a usable chat column (and the side panel).
fn panel_fits(s: &State, win_w: f32) -> bool {
    win_w - RAIL_W - INSET - PANEL_W - 1.0 - side_width(s, win_w) >= MIN_MAIN_W
}

pub(crate) fn panel_shown(s: &State, win_w: f32) -> bool {
    page(s).is_none() && !s.shell.collapsed && panel_fits(s, win_w)
}

fn set_collapsed(s: &mut State, collapsed: bool) {
    close_filter(s);
    if s.shell.collapsed == collapsed {
        return;
    }
    s.shell.collapsed = collapsed;
    if cfg!(test) || rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some() {
        return;
    }
    let _ = save_collapsed_at(&desktop_config_path(), collapsed);
}

pub(crate) fn save_collapsed_at(path: &std::path::Path, collapsed: bool) -> std::io::Result<()> {
    let mut map = read_desktop_map(path);
    map.insert("panel_collapsed".to_string(), serde_json::json!(collapsed));
    write_desktop_map(path, &map)
}

pub(crate) fn load_collapsed_at(path: &std::path::Path) -> bool {
    read_desktop_map(path)
        .get("panel_collapsed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Bring the panel back. In a window too narrow for both, the side panel gives way to it.
fn show_panel(s: &mut State, win_w: f32) {
    set_collapsed(s, false);
    if !panel_fits(s, win_w) {
        side_panel::close(s);
    }
}

pub(crate) fn close_filter(s: &mut State) {
    s.shell.filter_open = false;
}

/// Show `section`'s list in the panel; the search text belongs to the list it was typed for.
pub(crate) fn set_section(s: &mut State, section: Section) {
    if s.shell.section != section {
        s.shell.section = section;
        close_sidebar_search(s);
        close_filter(s);
        close_chat_menu(s);
    }
}

/// A conversation was opened: leave any page and show the section that lists it.
pub(crate) fn follow_selection(s: &mut State) {
    // A chat tab's content has no list to follow; a coding agent belongs to Work wherever it opens.
    let work_agent = s.cur().is_some_and(|x| x.kind.as_deref() == Some("work"));
    if s.id != pane::MAIN && !work_agent {
        return;
    }
    if s.shell.page {
        settings_page::close(s);
    }
    match s.cur().map(|x| x.kind.as_deref()) {
        Some(None) => set_section(s, Section::Wots),
        Some(Some("chat")) => set_section(s, Section::Chats),
        Some(Some("work")) => set_section(s, Section::Work),
        None if s.draft_persistent => set_section(s, Section::Wots),
        None => set_section(s, Section::Chats),
        // Run transcripts are in neither list.
        Some(Some(_)) => {}
    }
}

fn press_section(s: &mut State, def: &'static SectionDef, win_w: f32) {
    s.expanded.remove(HEADER_MENU_KEY);
    close_filter(s);
    match def.body {
        Body::Panel(_) => {
            if s.shell.page {
                settings_page::close(s);
            }
            if def.id == Section::Work {
                work::enter(s);
            } else {
                work::leave(s);
            }
            set_section(s, def.id);
            show_panel(s, win_w);
        }
        Body::Page(dest) => {
            close_chat_menu(s);
            settings_page::open_at(s, dest);
        }
    }
}

// ---------------------------------------------------------------- frame

/// Window background, strip, rail, and the rounded surface holding `content`.
pub(crate) fn frame(s: &State, win_w: f32, content: El) -> El {
    let mut surface = row()
        .key("surface")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(c(SHELL_BG))
        .border(1.0, c(BORDER))
        .radius(SURFACE_RADIUS)
        // Real clip: square child fills and scrollers end at the curve.
        .clip_rounded(SURFACE_RADIUS);
    if panel_shown(s, win_w) {
        surface = surface
            .child(panel(s))
            .child(divider("divider"))
            .child(content);
    } else {
        surface = surface.child(content);
    }
    let mut body = row()
        .key("shell-body")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .pr(INSET)
        .pb(INSET)
        .child(rail(s, win_w))
        .child(surface);
    if let Some(w) = side_panel::width(s, win_w - RAIL_W - INSET) {
        for part in side_panel::view(s, w) {
            body = body.child(part);
        }
    }
    col()
        .key("shell")
        .w_full()
        .h_full()
        .child(strip(s, win_w))
        .child(body)
}

/// A page's share of the surface.
pub(crate) fn page_width(s: &State, win_w: f32) -> f32 {
    win_w - RAIL_W - INSET - side_width(s, win_w)
}

/// Sidebar chat/group row height follows the text-size setting so text never clips.
fn chat_row_h() -> f32 {
    CHAT_ROW_H * theme::text_scale()
}

/// Wot preview row height follows the text-size setting (two text lines + padding).
fn wot_row_h() -> f32 {
    48.0 * theme::text_scale()
}

fn divider(key: &str) -> El {
    el().key(key.to_string())
        .w(1.0)
        .h_full()
        .fill(c(BORDER))
        .shrink_by(0.0)
}

fn strip(s: &State, win_w: f32) -> El {
    let mut strip = row()
        .key("traffic-space")
        .w_full()
        .h(STRIP_H)
        .shrink_by(0.0)
        .center_y()
        // Clear of the native traffic lights on macOS; over the rail's icons elsewhere.
        .pl(if cfg!(target_os = "macos") {
            // Traffic lights sit at fixed window points (18, 11), while the view is zoomed:
            // keep 86 window points of clearance at every scale.
            86.0 / s.appearance.scale.max(0.1)
        } else {
            14.0
        })
        .window_drag();
    // Pages have no panel to toggle.
    if page(s).is_none() {
        let shown = panel_shown(s, win_w);
        let label = if shown {
            "Hide sidebar"
        } else {
            "Show sidebar"
        };
        strip = strip.child(
            el().key("panel-toggle")
                .role("button")
                .label(label.to_string())
                .help(label)
                .size(28.0, 28.0)
                .center()
                .radius(R_CHIP)
                .hover_fill(c(SURFACE2))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .focus_ring(1.5, 2.0, c(TEXT))
                .preserve_focus_on_press(true)
                .on_press(move |st: &mut State| {
                    if shown {
                        set_collapsed(st, true);
                    } else {
                        show_panel(st, win_w);
                    }
                })
                .child(icons::icon(
                    "panel-toggle-icon",
                    icons::Icon::PanelLeft,
                    17.0,
                    c(TEXT2),
                )),
        );
    }
    strip
}

// ---------------------------------------------------------------- rail

fn rail(s: &State, win_w: f32) -> El {
    let active = active_section(s);
    let listed = panel_shown(s, win_w).then_some(s.shell.section);
    let mut rail = col()
        .key("rail")
        .w(RAIL_W)
        .h_full()
        .shrink_by(0.0)
        .center()
        // The first item's centre sits on the panel header's centreline.
        .pt((HEADER_H - RAIL_ITEM) / 2.0)
        .pb(2.0)
        .gap(6.0);
    for def in &SECTIONS {
        // Only what the panel isn't already listing needs a badge.
        let waiting = match &def.body {
            Body::Panel(p) if listed != Some(def.id) => (p.waiting)(s),
            _ => 0,
        };
        let key = format!("rail/{}", def.slug);
        let face = (def.id == Section::Wots).then(|| rail_face(s)).flatten();
        let glyph = face.unwrap_or_else(|| rail_icon(&key, def.icon, active == Some(def.id)));
        rail = rail.child(rail_item(
            &key,
            &match waiting {
                0 => def.label.to_string(),
                n => format!("{} \u{b7} {n} waiting for you", def.label),
            },
            glyph,
            active == Some(def.id),
            waiting > 0,
            move |st| press_section(st, def, win_w),
        ));
    }
    rail = rail.child(el().key("rail-grow").grow(1.0));
    if !s.connected {
        rail = rail.child(rail_item(
            "daemon-retry",
            "Daemon not reachable \u{b7} Retry",
            rail_icon("daemon-retry", icons::Icon::RefreshCw, false),
            false,
            true,
            request_reconnect,
        ));
    }
    rail = rail.child(rail_item(
        "settings-btn",
        "Settings",
        rail_icon(
            "settings-btn",
            icons::Icon::Settings,
            s.settings_open && !s.shell.page,
        ),
        s.settings_open && !s.shell.page,
        false,
        |st| {
            st.expanded.remove(HEADER_MENU_KEY);
            close_chat_menu(st);
            settings_page::toggle(st);
        },
    ));
    let (name, initials) = if s.demo {
        ("Armand Segall".to_string(), "AS".to_string())
    } else {
        cached_user_identity()
    };
    rail.child(
        el().key("user-avatar")
            .label(name.clone())
            .help(name)
            .help_side(rune::Side::Right)
            .size(30.0, 30.0)
            .mt(4.0)
            .mb(4.0)
            .radius(15.0)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER2))
            .center()
            .shrink_by(0.0)
            .child(text(initials).font(body(12.0, 600.0)).color(c(TEXT2))),
    )
}

const RAIL_ITEM: f32 = 40.0;
/// Not a size any other face is drawn at, so its accessory keys stay its own.
const RAIL_FACE: f32 = 23.0;

fn rail_icon(key: &str, icon: icons::Icon, selected: bool) -> El {
    let tint = c(if selected { TEXT } else { TEXT2 });
    icons::icon(&format!("{key}-icon"), icon, 19.0, tint)
}

/// The Wots item wears a face: a wot that waits for you, else the default one. `None` until the
/// wots are listed.
fn rail_face(s: &State) -> Option<El> {
    let waiting = |b: &Bot| wot_matches_status(s, b, StatusFilter::NeedsApproval);
    let (idx, bot) = s
        .bots
        .iter()
        .enumerate()
        .find(|(_, b)| waiting(b))
        .or_else(|| s.bots.iter().enumerate().find(|(_, b)| b.is_default))?;
    Some(
        el().key(format!("rail-face/{}", bot.id))
            .size(RAIL_FACE, RAIL_FACE)
            .child(avatar(bot, RAIL_FACE, idx, false)),
    )
}

fn rail_item(
    key: &str,
    label: &str,
    glyph: El,
    selected: bool,
    badge: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    // Light themes paint the window margin in the raised colour, so a lit item needs the next step.
    let lit = if theme::THEMES[theme::active_theme()].dark {
        SURFACE2
    } else {
        BUBBLE_BOT
    };
    let mut item = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
        .help_side(rune::Side::Right)
        .size(RAIL_ITEM, RAIL_ITEM)
        .center()
        .shrink_by(0.0)
        .radius(ROW_RADIUS)
        .hover_fill(c(lit))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .on_press(on_press)
        .child(glyph);
    if selected {
        item = item.fill(c(lit)).a11y_selected(true);
    }
    if badge {
        item = item.child(
            el().key(format!("{key}-badge"))
                .pin(None, Some(6.0), Some(6.0), None)
                .size(10.0, 10.0)
                .radius(5.0)
                .fill(c(AMBER))
                // Cut out of the icon by a ring of what is behind it.
                .border(1.5, c(if selected { lit } else { WINDOW_BG })),
        );
    }
    item
}

// ---------------------------------------------------------------- panel

fn panel(s: &State) -> El {
    let def = SECTIONS
        .iter()
        .find(|d| d.id == s.shell.section)
        .unwrap_or(&SECTIONS[0]);
    let Body::Panel(p) = &def.body else {
        return el().key("sidebar").w(PANEL_W);
    };
    let mut head = row()
        .key("panel-header")
        .w_full()
        .h(HEADER_H)
        .shrink_by(0.0)
        // Title on the rows' text inset, buttons on the rows' right edge.
        .pl(PANEL_PAD + 10.0)
        .pr(PANEL_PAD)
        .gap(6.0)
        .center_y()
        .window_drag()
        .child(icons::icon("panel-icon", def.icon, 19.0, c(TEXT)))
        .child(
            text(def.label.to_string())
                .key("panel-title")
                .ml(2.0)
                .font(body(16.0, 600.0))
                .color(c(TEXT))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if let Some(f) = &p.filter {
        let on = (f.active)(s);
        let label = if s.shell.filter_open {
            "Close filter menu".to_string()
        } else if on {
            format!("Filter {} (on)", def.label.to_lowercase())
        } else {
            format!("Filter {}", def.label.to_lowercase())
        };
        let mut btn = head_button(
            "filter-btn",
            &label,
            icons::Icon::ListFilter,
            s.shell.filter_open || on,
            |st, _| st.shell.filter_open = !st.shell.filter_open,
        );
        if s.shell.filter_open {
            // No tooltip while the menu this button opened is showing.
            btn = btn.help("");
        }
        if on {
            btn = btn.child(
                el().key("filter-on")
                    .pin(None, Some(1.0), Some(1.0), None)
                    .size(8.0, 8.0)
                    .radius(4.0)
                    .fill(c(TEXT))
                    .border(1.5, c(SHELL_BG)),
            );
        }
        head = head.child(btn);
    }
    let search_label = if s.search_open {
        "Close search"
    } else {
        p.search_hint
    };
    head = head
        .child(head_button(
            "search-btn",
            search_label,
            icons::Icon::Search,
            s.search_open,
            |st, tx| {
                if st.search_open {
                    close_sidebar_search(st);
                    st.draft.focused = true;
                    tx.focus("composer", false);
                } else {
                    st.search_open = true;
                    st.search.focused = true;
                }
            },
        ))
        .child(head_button(
            "panel-add-btn",
            p.add_label,
            icons::Icon::Plus,
            false,
            |st, _| (p.add)(st),
        ));
    let mut panel = col()
        .key("sidebar")
        .w(PANEL_W)
        .h_full()
        .shrink_by(0.0)
        .child(head);
    if s.search_open {
        // Focus ring mirrors the centre-menu search pill: 1.5px brightest
        // while the field is focused, 1px hairline otherwise.
        let (bw, bc) = if s.search.focused {
            (1.5, TEXT)
        } else {
            (1.0, BORDER2)
        };
        panel = panel.child(
            row()
                .key("search-row")
                .w_full()
                .px(PANEL_PAD)
                .pb(PANEL_PAD)
                .shrink_by(0.0)
                .transition(enter_snap())
                .motion(motion::SNAP)
                .enter_in_instant()
                .child(
                    text_input(&s.search, body(13.0, 400.0))
                        .key("search-input")
                        .label(p.search_hint)
                        .placeholder(p.search_hint, c(TEXT3))
                        .color(c(TEXT))
                        .align_y(Align::Center)
                        .grow(1.0)
                        .h(36.0)
                        .px(12.0)
                        .radius(R_CONTROL)
                        .fill(c(SURFACE2))
                        .border(bw, c(bc))
                        .motion(motion::SNAP)
                        .autofocus()
                        .on_edit(|st: &mut State| &mut st.search)
                        .on_input_key(sidebar_search_on_key),
                ),
        );
    }
    panel = panel.child(
        col()
            // Per section, so each list keeps its own scroll position.
            .key(format!("panel-scroll/{}", def.slug))
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            // Hold the first visible row in place when content above it
            // changes: the virtual list anchors inserts/removals on its
            // own, and this covers the reorders it deliberately slides
            // instead. Inert at the very top, so a bumped chat still
            // lands visibly at the top there.
            .scroll_anchor()
            .on_scroll_offset({
                let cell = s.chat_scroll_pos.clone();
                let moved = s.chat_scroll_moved.clone();
                move |pos| {
                    if let Ok(mut g) = cell.lock()
                        && (g[0] != pos.offset[0] || g[1] != pos.offset[1])
                    {
                        *g = pos.offset;
                        moved.store(true, Ordering::Relaxed);
                    }
                }
            })
            .child(
                col()
                    .key("sidebar-scroll-inner")
                    .w_full()
                    .px(PANEL_PAD)
                    .pb(PANEL_PAD)
                    .gap(2.0)
                    .child((p.list)(s)),
            ),
    );
    if s.shell.filter_open
        && let Some(f) = &p.filter
    {
        // Last child, pinned: paints and hits above the list.
        panel = panel.child(
            row()
                .key("filter-menu-row")
                .pin(None, Some(HEADER_H - 6.0), Some(PANEL_PAD), None)
                .child(dismiss_outside(
                    (f.menu)(s),
                    // The header row holds the trigger, whose own press toggles.
                    |p: PointerEvent| p.y < 0.0 && p.y >= -46.0 && (88.0..120.0).contains(&p.x),
                    close_filter,
                )),
        );
    }
    panel
}

/// Round panel-header button: one size and baseline in every section.
fn head_button(
    key: &str,
    label: &str,
    icon: icons::Icon,
    on: bool,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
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
        .on_press(on_press)
        .child(icons::icon(
            &format!("{key}-icon"),
            icon,
            16.0,
            c(if on { TEXT } else { TEXT2 }),
        ))
}

pub(crate) fn empty_line(key: &str, words: &str) -> El {
    text(words.to_string())
        .key(key.to_string())
        .ml(10.0)
        .mt(4.0)
        .font(body(13.0, 400.0))
        .color(c(TEXT3))
}

// ---------------------------------------------------------------- filter menus

const FILTER_MENU_W: f32 = 196.0;

pub(crate) fn filter_menu() -> El {
    col()
        .key("filter-menu")
        .w(FILTER_MENU_W)
        .max_h(360.0)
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

fn filter_row(
    key: String,
    label: String,
    on: bool,
    lead: Option<El>,
    pick: impl Fn(&mut State) + 'static,
) -> El {
    let mut r = el()
        .key(key.clone())
        .role("menuitemradio")
        .label(label.clone())
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .radius(R_CHIP)
        .center_y()
        .shrink_by(0.0)
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .preserve_focus_on_press(true)
        .on_press(pick);
    if let Some(lead) = lead {
        r = r.child(lead);
    }
    r = r.child(
        text(label)
            .font(body(13.0, if on { 600.0 } else { 500.0 }))
            .color(c(if on { TEXT } else { TEXT2 }))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate(),
    );
    if on {
        r = r.child(icons::icon(
            &format!("{key}-check"),
            icons::Icon::Check,
            14.0,
            c(TEXT),
        ));
    }
    r
}

pub(crate) fn status_rows(
    mut menu: El,
    now: StatusFilter,
    set: fn(&mut State, StatusFilter),
) -> El {
    for (value, label) in StatusFilter::ALL {
        menu = menu.child(filter_row(
            format!("filter-status/{label}"),
            label.to_string(),
            now == value,
            None,
            move |st| set(st, value),
        ));
    }
    menu
}

fn chats_filter_menu(s: &State) -> El {
    let menu = status_rows(filter_menu(), s.shell.chat_status, |st, v| {
        st.shell.chat_status = v
    });
    if s.bots.len() < 2 {
        return menu;
    }
    let picked = chat_bot_filter(s);
    let mut wots = col()
        .key("filter-wots")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(filter_row(
            "filter-wot-any".into(),
            "Any wot".into(),
            picked.is_none(),
            None,
            |st| st.shell.chat_bot = None,
        ));
    for (i, b) in s.bots.iter().enumerate() {
        let id = b.id.clone();
        wots = wots.child(filter_row(
            format!("filter-wot/{}", b.id),
            b.label(),
            picked == Some(b.id.as_str()),
            Some(avatar(b, 18.0, i, false)),
            move |st| st.shell.chat_bot = Some(id.clone()),
        ));
    }
    menu.child(
        hairline_el("filter-div", BORDER2)
            .mt(6.0)
            .mb(6.0)
            .shrink_by(0.0),
    )
    .child(wots)
}

fn wots_filter_menu(s: &State) -> El {
    status_rows(filter_menu(), s.shell.wot_status, |st, v| {
        st.shell.wot_status = v
    })
}

// ---------------------------------------------------------------- chats

/// The wot the Chats list is narrowed to, ignoring one that no longer exists.
fn chat_bot_filter(s: &State) -> Option<&str> {
    s.shell.chat_bot.as_deref().filter(|id| s.bot(id).is_some())
}

fn chats_panel(s: &State) -> El {
    if s.chat_order.is_empty() {
        let filtered = !sidebar_query(s).is_empty()
            || s.shell.chat_status != StatusFilter::All
            || chat_bot_filter(s).is_some();
        return empty_line(
            "chats-empty",
            if filtered {
                "No chats match"
            } else {
                "No chats yet"
            },
        );
    }
    // Virtualized: only the viewport (plus overscan) rows are built, so
    // thousands of chats cost what the visible screenful costs.
    // `chat_order_gen` bumps only when poll's recompute changes the rows,
    // letting layout skip the per-row key scan on steady frames. Recency
    // bumps rekey in place — Rune anchoring keeps the reader's row put —
    // and only a selection change reveals.
    let selected_key = match &s.sel {
        Sel::Session(id) if s.chat_order.contains(id) => Some(format!("chat/{id}")),
        _ => None,
    };
    col()
        .key("chat-list")
        .w_full()
        .gap(2.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            s.shell.chat_rows.len(),
            // Every row kind has this height; the list's 2pt gap is added
            // by the extent index on top of it for unmounted rows.
            chat_row_h(),
            |s: &State, i| match s.shell.chat_rows.get(i) {
                Some(ChatRow::Group(name)) => Cow::Owned(format!("chat-group/{name}")),
                Some(ChatRow::Chat(n)) if *n < s.chat_order.len() => {
                    Cow::Owned(format!("chat/{}", s.chat_order[*n]))
                }
                _ => Cow::Owned(format!("chat/missing-{i}")),
            },
            |s: &State, i| match s.shell.chat_rows.get(i) {
                Some(ChatRow::Group(name)) => chat_group_row(name),
                Some(ChatRow::Chat(n)) => chat_sidebar_row(s, *n),
                None => el().w_full().h(chat_row_h()),
            },
        )
        .virtual_rows_version((s.chat_order_gen, s.appearance_gen))
        .virtual_overscan(1.0, 0.5)
        .reveal_selected(true)
        .virtual_selected_row(selected_key.as_deref())
}

fn chat_group_row(name: &str) -> El {
    row()
        .key(format!("chat-group/{name}"))
        .w_full()
        .h(chat_row_h())
        .px(10.0)
        .pt(8.0)
        .center_y()
        .child(
            text(name.to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT3)),
        )
}

/// Local calendar day of an epoch-ms stamp, `offset` seconds east of UTC.
fn local_day(ms: i64, offset: i64) -> i64 {
    (ms.div_euclid(1000) + offset).div_euclid(86_400)
}

/// Heading for a chat last active on `day`. Unknown stamps (0) land in Older.
fn recency_group(day: i64, today: i64) -> &'static str {
    match today - day {
        i64::MIN..=0 => "Today",
        1 => "Yesterday",
        2..=7 => "Previous 7 days",
        _ => "Older",
    }
}

/// Order sidebar chats most-recently-active first. Ties (including the
/// all-zero stamps of an older daemon/demo seed) fall back to id
/// descending, mirroring the daemon store's
/// `ORDER BY updated_ms DESC, id DESC` so local and relisted order agree.
pub(crate) fn sort_chats_by_recency(chats: &mut Vec<&Session>) {
    chats.sort_by(|a, b| {
        b.updated_at_ms
            .cmp(&a.updated_at_ms)
            .then_with(|| b.id.cmp(&a.id))
    });
}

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
pub(crate) fn sidebar_query(s: &State) -> String {
    if s.search_lowered_for == s.search.text {
        s.search_lowered.clone()
    } else {
        s.search.text.trim().to_lowercase()
    }
}

/// Close the sidebar search, clear its query and drop the field's focus.
pub(crate) fn close_sidebar_search(s: &mut State) {
    s.search_open = false;
    s.search.clear();
    s.search.focused = false;
}

/// Sidebar-search field keys (`text_input.on_input_key`): Escape closes
/// the search, clears the query and hands typing back to the composer.
fn sidebar_search_on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(ev.key, Key::Escape) {
        close_sidebar_search(s);
        s.draft.focused = true;
        tx.focus("composer", false);
        return true;
    }
    false
}

/// Fingerprint of everything the chat order and its headings can depend on
/// (F6): per session id/kind/title + recency stamp, the local day, and the
/// filters. Titles are short; hashing them is far cheaper than the
/// collect+sort this key gates.
fn chat_order_fingerprint(s: &State, today: i64) -> u64 {
    let mut h: u64 = 0xa076_1d64_78bd_642f;
    h = fnv_mix(h, today as u64);
    h = fnv_mix(h, s.shell.chat_status as u64);
    h = fnv_str(h, chat_bot_filter(s).unwrap_or(""));
    h = fnv_mix(h, s.sessions.len() as u64);
    for ses in &s.sessions {
        h = fnv_str(h, &ses.id);
        h = fnv_mix(h, (ses.kind.as_deref() == Some("chat")) as u64);
        h = fnv_mix(h, ses.updated_at_ms as u64);
        match &ses.title {
            Some(t) => h = fnv_str(h, t),
            None => h = fnv_mix(h, 0),
        }
        h = fnv_mix(h, ses.pinned as u64);
        h = fnv_mix(h, ses.unread as u64);
        if s.shell.chat_status != StatusFilter::All {
            h = fnv_mix(h, chat_matches_status(ses, s.shell.chat_status) as u64);
        }
        if s.shell.chat_bot.is_some() {
            h = fnv_str(h, &ses.bot);
        }
    }
    h
}

fn chat_matches_status(ses: &Session, want: StatusFilter) -> bool {
    match want {
        StatusFilter::All => true,
        StatusFilter::Running => ses.status == "running" && !session_needs_approval(ses),
        StatusFilter::NeedsApproval => session_needs_approval(ses),
    }
}

/// Recompute the sidebar Chats order (`State::chat_order`): chats only,
/// narrowed by the search text and filters, most-recently-active first,
/// plus the rows with their recency headings (`ShellState::chat_rows`).
/// Runs in poll after the folds (and after the deferred-delete flush),
/// so session/search changes made by handlers or folds land here even
/// when nothing else flagged the frame changed. Bumps
/// `chat_order_gen` — the virtual list's `virtual_rows_version` — only
/// when the resulting rows actually changed; a same-order refresh
/// (e.g. a title edit, or search text that narrows to the same set)
/// leaves the version alone so layout skips the key scan. Returns
/// whether the rows changed.
pub(crate) fn refresh_chat_order(s: &mut State) -> bool {
    ensure_search_lowered(s);
    let now = now_ms();
    let offset = i64::from(rune::LocalTime::at(now).offset);
    let today = local_day(now, offset);
    // Inline rename freezes the list: it must not reorder or drop the row being renamed
    // while the user is typing.
    if s.chat_rename.is_some() {
        return false;
    }
    // Cache hit (F6): same fingerprint + same lowered query as last
    // time — the collect+sort below would produce the same rows, so
    // skip it (and keep `chat_order_gen` put).
    let fp = chat_order_fingerprint(s, today);
    if s.chat_order_seen && fp == s.chat_order_fp && s.chat_order_query == s.search_lowered {
        return false;
    }
    #[cfg(test)]
    CHAT_ORDER_RECOMPUTES.fetch_add(1, Ordering::Relaxed);
    let q = s.search_lowered.clone();
    let bot = chat_bot_filter(s);
    let chats: Vec<&Session> = s
        .sessions
        .iter()
        .filter(|x| x.kind.as_deref() == Some("chat"))
        .filter(|x| q.is_empty() || x.title.as_deref().unwrap_or("").to_lowercase().contains(&q))
        .filter(|x| bot.is_none_or(|b| x.bot == b))
        .filter(|x| chat_matches_status(x, s.shell.chat_status))
        .collect();
    let mut pinned: Vec<&Session> = chats.iter().copied().filter(|x| x.pinned).collect();
    let mut rest: Vec<&Session> = chats.into_iter().filter(|x| !x.pinned).collect();
    sort_chats_by_recency(&mut pinned);
    sort_chats_by_recency(&mut rest);
    let mut rows = Vec::with_capacity(pinned.len() + rest.len() + 5);
    let mut ordered: Vec<&Session> = Vec::with_capacity(pinned.len() + rest.len());
    if !pinned.is_empty() {
        rows.push(ChatRow::Group("Pinned"));
        for chat in pinned {
            rows.push(ChatRow::Chat(ordered.len()));
            ordered.push(chat);
        }
    }
    let mut group = "";
    for chat in rest {
        let g = recency_group(local_day(chat.updated_at_ms, offset), today);
        if g != group {
            group = g;
            rows.push(ChatRow::Group(g));
        }
        rows.push(ChatRow::Chat(ordered.len()));
        ordered.push(chat);
    }
    s.chat_order_fp = fp;
    s.chat_order_seen = true;
    s.chat_order_query = q;
    let unchanged = rows == s.shell.chat_rows
        && ordered.len() == s.chat_order.len()
        && ordered
            .iter()
            .zip(&s.chat_order)
            .all(|(chat, id)| chat.id == *id);
    if unchanged {
        return false;
    }
    let order: Vec<String> = ordered.iter().map(|chat| chat.id.clone()).collect();
    s.chat_order = order;
    s.shell.chat_rows = rows;
    s.chat_order_gen = s.chat_order_gen.wrapping_add(1);
    true
}

/// One sidebar Chats row, built by the `virtual_rows` list in `view`
/// for index `i` of `State::chat_order` (kept current by
/// `refresh_chat_order` in poll). Handlers key by session id, never
/// by index, so a row kept across a reorder still acts on its own
/// chat. The pending-deferred-delete branch renders the Undo strip
/// in the row's place (same 34pt height).
fn chat_sidebar_row(s: &State, i: usize) -> El {
    let Some(chat_id) = s.chat_order.get(i) else {
        return el().w_full().h(chat_row_h());
    };
    let Some(chat) = s.session(chat_id) else {
        return el().key(format!("chat/{chat_id}")).w_full().h(chat_row_h());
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
            .h(chat_row_h())
            .px(10.0)
            .radius(ROW_RADIUS)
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
                    .radius(R_CHIP)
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
    // The default wot answers most chats: only another one is worth naming.
    let tag = (chat.bot != s.default_bot()).then(|| s.bot_tag(&chat.bot));
    // Or an agent it started, which is a click away in the strip.
    let waiting = session_needs_approval(chat) || lineage::waiting_below(s, &chat.id);
    let selected = matches!(&s.sel, Sel::Session(id) if id == &chat.id);
    let menu_open = s.chat_menu.as_ref().is_some_and(|m| m.session == chat.id);
    let renaming = s.chat_rename.as_ref().is_some_and(|r| r.session == chat.id);
    let unread = chat.unread;
    // Wot accents are light tints: unreadable as text on a light theme.
    let dark = theme::THEMES[theme::active_theme()].dark;
    let working = s
        .bot(&chat.bot)
        .filter(|_| dark)
        .map(|b| fixed(b.look.light.as_str()))
        .unwrap_or_else(|| c(TEXT2));
    // Lead with the chat wot's blob face at the 20px sender-cluster
    // size (plain Idle face via `avatar`, roster index for the
    // breathe/blink stagger); with no such wot in the roster, an
    // 8px neutral dot centred in a 20px slot keeps the title x
    // identical across known/unknown rows.
    let leading = match s.bot(&chat.bot) {
        Some(bot) => {
            let roster_idx = s.bot_idx(&bot.id);
            let running = chat.status == "running";
            let expr = if running {
                session_expr(chat)
            } else {
                Expr::Idle
            };
            avatar_with(bot, 20.0, roster_idx, running, expr, 0)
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
        .h(chat_row_h())
        .px(10.0)
        .radius(ROW_RADIUS)
        .center_y()
        .hover_fill(c(SURFACE))
        .hover_group()
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .transition(enter_snap());
    let cid_press = cid.clone();
    r = r.on_press(move |st: &mut State| {
        // While a row is being renamed the list must not open a chat on a row press.
        if st.chat_rename.is_some() {
            return;
        }
        let was_selected = matches!(&st.sel, Sel::Session(cur) if cur == &cid_press);
        if !was_selected && st.session(&cid_press).is_some_and(|x| x.unread) {
            set_chat_unread_optimistic(st, &cid_press, false);
        }
        st.sel = Sel::Session(cid_press.clone());
        st.selected_bot = st
            .session(&cid_press)
            .map(|x| x.bot.clone())
            .unwrap_or_default();
        // Evicted history (MED 8): reopening refetches the
        // full snapshot; badges already kept working.
        refetch_evicted_session(st, &cid_press);
    });
    let sid_sec = cid.clone();
    r = r.on_secondary_press(
        move |st: &mut State, _press: rune::PointerPress, tx: &mut Tx| {
            if st.chat_rename.is_some() {
                return;
            }
            open_chat_menu(st, &sid_sec, tx);
        },
    );
    if selected {
        r = r.fill(c(SURFACE2));
    }
    // Inner gap is 8px on selected rows too (SB-B4): the trailing
    // menu is absorbed by the trailing slot only, never by the
    // icon-to-label gap.
    let inner_gap = 8.0;
    r = r.child(leading);
    if renaming {
        let field = text_input(&s.rename_draft, body(13.0, 500.0))
            .key(format!("chat-rename-input/{}", chat.id))
            .label("Rename chat")
            .color(c(TEXT))
            .align_y(Align::Center)
            .ml(inner_gap)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(26.0 * theme::text_scale())
            .px(6.0)
            .radius(R_INNER)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER3))
            .selection_style(rune::SelectionStyle::new(c(if dark {
                BORDER3
            } else {
                BUBBLE_BOT
            })))
            .motion(motion::SNAP)
            .autofocus()
            .on_edit(|st: &mut State| &mut st.rename_draft)
            .on_input_key(chat_rename_on_key)
            .on_submit(|st: &mut State, tx: &mut Tx| {
                commit_chat_rename(st, tx);
            })
            .on_focus_change(|st: &mut State, focused: bool, _tx: &mut Tx| {
                if !focused && st.chat_rename.is_some() {
                    st.chat_rename_blur_pending = true;
                }
            });
        r = r.child(field);
    } else {
        let strong = selected || unread;
        r = r.child(
            text(title.clone())
                .ml(inner_gap)
                .font(body(13.0, if strong { 600.0 } else { 500.0 }))
                .color(if strong { c(TEXT) } else { c(TEXT2) })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }
    // Trailing slot: the three-dot button takes the place of the tag/dot (same slot width, so
    // the title never shifts). It shows on hover, keyboard focus, the selected row and while the
    // menu is open. The amber needs-approval dot and "Working" win over the unread dot.
    let indicator: Option<El> = if renaming {
        None
    } else if chat.status == "running" && !waiting {
        Some(
            row()
                .key(format!("chat-activity/{}", chat.id))
                .gap(4.0)
                .center_y()
                .shrink()
                .child(
                    text("Working".to_string())
                        .font(body(13.0, 500.0))
                        .color(working)
                        .shrink(),
                )
                .child(working_dots(working)),
        )
    } else if waiting {
        Some(
            el().key(format!("chat-waiting/{}", chat.id))
                .label("Needs approval")
                .help("Needs approval")
                .size(8.0, 8.0)
                .radius(4.0)
                .fill(c(AMBER))
                .shrink_by(0.0),
        )
    } else if unread {
        Some(
            el().key(format!("chat-unread/{}", chat.id))
                .label("Unread")
                .help("Unread")
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(c(TEXT2))
                .shrink_by(0.0),
        )
    } else {
        tag.map(|t| text(t).font(body(13.0, 400.0)).color(c(TEXT3)).shrink())
    };
    let mut trail = row()
        .key(format!("chat-trail/{}", chat.id))
        .h_full()
        .min_w(24.0)
        .shrink()
        .justify_end()
        .center_y();
    if let Some(mut ind) = indicator {
        ind = ind.group_opacity(if selected || menu_open { 0.0 } else { 1.0 }, 0.0);
        trail = trail.child(ind);
    }
    if !renaming {
        let sid_btn = cid.clone();
        let btn = el()
            .key(format!("chat-menu-btn/{}", chat.id))
            .role("button")
            .label(format!("Chat actions for {title}"))
            .help(if menu_open { "" } else { "More actions" })
            .size(24.0, 24.0)
            .center()
            .radius(R_CHIP)
            .hover_fill(c(BUBBLE_BOT))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .focus_ring(1.5, 2.0, c(TEXT))
            .preserve_focus_on_press(true)
            .group_opacity(if selected || menu_open { 1.0 } else { 0.0 }, 1.0)
            .pin(None, Some((chat_row_h() - 24.0) / 2.0), Some(0.0), None)
            .on_press(move |st: &mut State, tx: &mut Tx| {
                toggle_chat_menu(st, &sid_btn, tx);
            })
            .shrink()
            .child(icons::icon(
                &format!("chat-menu-icon/{}", chat.id),
                icons::Icon::Ellipsis,
                16.0,
                c(if menu_open || selected { TEXT2 } else { TEXT3 }),
            ));
        trail = trail.child(btn);
    }
    r = r.child(trail);
    r
}

// ---------------------------------------------------------------- wots

fn wot_matches_status(s: &State, bot: &Bot, want: StatusFilter) -> bool {
    let kind = match s.bot_activity_map.get(&bot.id) {
        Some(p) => p.activity.as_ref().map(|a| a.0),
        // Before the first poll: the daemon's aggregate.
        None => bot_activity(&bot.status, &[]).map(|a| a.0),
    };
    match want {
        StatusFilter::All => true,
        StatusFilter::Running => matches!(
            kind,
            Some(
                BotActivity::Thinking
                    | BotActivity::Tool
                    | BotActivity::Editing
                    | BotActivity::Memory
            )
        ),
        StatusFilter::NeedsApproval => kind == Some(BotActivity::NeedsApproval),
    }
}

/// All rows are built: rosters are the handful of wots a user creates. Virtualize if a
/// realistic one ever exceeds ~100.
fn wots_panel(s: &State) -> El {
    let q = sidebar_query(s);
    let mut list = col().key("bot-list").w_full().gap(2.0);
    let mut rows = 0usize;
    for b in s.bots.iter().filter(|b| {
        (q.is_empty() || b.id.contains(&q) || b.label().to_lowercase().contains(&q))
            && wot_matches_status(s, b, s.shell.wot_status)
    }) {
        list = list.child(bot_row(s, b, rows));
        rows += 1;
    }
    if rows == 0 {
        let filtered = !q.is_empty() || s.shell.wot_status != StatusFilter::All;
        list = list.child(empty_line(
            "wots-empty",
            if filtered {
                "No wots match"
            } else {
                "No wots yet"
            },
        ));
    }
    list
}

/// What a wot last said (or was told), for its row's second line.
pub(crate) fn latest_line(ses: &Session) -> Option<String> {
    ses.items.iter().rev().find_map(|item| {
        let (who, text) = match item {
            Item::Assistant { text, .. } => ("", text),
            Item::User { text, .. } => ("You: ", text),
            _ => return None,
        };
        let line = text
            .lines()
            .map(|l| l.trim_start_matches(['#', '>', '*', '-', '`', ' ']).trim())
            .find(|l| !l.is_empty())?;
        let line: String = line
            .chars()
            .filter(|ch| !matches!(ch, '*' | '`'))
            .take(80)
            .collect();
        Some(format!("{who}{line}"))
    })
}

/// Uniform wot row (Sidebar winner): every wot is the same h44 row —
/// its own 28px blob face, name + one-line preview truncating in-row,
/// and a small dot that is this wot's own accent while running (data,
/// not chrome). Selected = the same neutral raised fill for every wot.
/// Wot-row highlight: only while viewing this wot's persistent
/// (kind-less, incl. legacy peer) session. A quick chat (kind=chat)
/// selected from the Chats section highlights its chat row only —
/// the wot row stays unselected even though the chat is this wot's.
pub(crate) fn bot_row_selected(s: &State, bot_id: &str) -> bool {
    match &s.sel {
        Sel::Session(id) => s.session(id).is_some_and(|x| {
            x.bot == bot_id && !matches!(x.kind.as_deref(), Some("chat" | "sub" | "job" | "work"))
        }),
        // A wot without a conversation yet opens as a draft to it.
        Sel::Draft => s.draft_persistent && s.draft_bot == bot_id,
    }
}

/// Second line of an idle wot's row: its latest message, else the newest
/// conversation's title, else when it was last active.
fn wot_subtitle(s: &State, bot: &Bot) -> String {
    let known = s.bot_activity_map.get(&bot.id);
    if let Some(line) = known.and_then(|p| p.latest.as_deref()) {
        return line.to_string();
    }
    if !bot.preview.trim().is_empty() {
        return bot.preview.clone();
    }
    match known.and_then(|p| rel_time(p.last_ms, now_ms())) {
        Some(when) => format!("Active {}", when.to_lowercase()),
        None => "No messages yet".into(),
    }
}

fn bot_row(s: &State, bot: &Bot, idx: usize) -> El {
    let selected = bot_row_selected(s, &bot.id);
    let id = bot.id.clone();
    // F11: prettified once per row (label + name text share it).
    let pretty = bot.label();
    // Needs-approval row: the click goes straight to the awaiting session
    // (a main, or a legacy peer) where the card can be answered.
    let awaiting = awaiting_approval_session(s, &bot.id);
    let mut row_el = el()
        .key(format!("botrow/{}", bot.id))
        .role("button")
        .label(pretty.clone())
        .w_full()
        .h(wot_row_h())
        .px(10.0)
        .radius(ROW_RADIUS)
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
        "running" => fixed(bot.look.light.as_str()),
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
            let bot_sessions: Vec<&Session> = s
                .sessions
                .iter()
                .filter(|x| x.bot == bot.id && feeds_wot_row(x))
                .collect();
            (
                bot_activity(&bot.status, &bot_sessions),
                activity_expr(&bot.status, &bot_sessions),
                bot_settle_gen(&bot_sessions),
            )
        }
    };
    let accent_hex = bot.look.light.as_str();
    // The wrapper always mounts so the face keeps one node path (and its
    // blink/breathe loop phase) when the row turns active or idle; only
    // the active breathe loop toggles on it.
    let mut face = el().key("botrow-face-breathe").size(28.0, 28.0).shrink();
    if ambient_animations()
        && matches!(
            activity,
            Some((
                BotActivity::Thinking
                    | BotActivity::Tool
                    | BotActivity::Editing
                    | BotActivity::Memory,
                _
            ))
        )
    {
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
        Some((_, Some(verb))) => Some(
            text(verb.clone())
                .key(format!("bot-activity/{verb}"))
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .truncate(),
        ),
        _ => Some(
            text(wot_subtitle(s, bot))
                .key("bot-preview")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .truncate(),
        ),
    };
    let dot_fill = match activity {
        Some((kind, _)) => activity_dot_fill(kind, accent_hex),
        None => dot_fill,
    };
    let dot_help = match &activity {
        Some((BotActivity::NeedsApproval, _)) => "Needs approval",
        Some((BotActivity::Error, _)) => "Paused",
        Some(_) => "Working",
        None => match bot.status.as_str() {
            "awaiting_approval" => "Needs approval",
            "paused" => "Paused",
            "running" => "Working",
            _ => "Idle",
        },
    };
    let trailing = el()
        .key("botrow-dot")
        .label(dot_help.to_string())
        .help(dot_help)
        .help_side(rune::Side::Right)
        .size(8.0, 8.0)
        .radius(4.0)
        .fill(dot_fill)
        .ml(8.0)
        .shrink();
    let mut name_col = col().grow(1.0).shrink().min_w(0.0).ml(10.0).child(
        text(pretty)
            .key("bot-name")
            .font(body(14.0, 600.0))
            .color(c(TEXT))
            .truncate(),
    );
    if let Some(p) = preview {
        name_col = name_col.child(p);
    }
    row_el.child(face).child(name_col).child(trailing)
}

// ---------------------------------------------------------------- empty chat

/// Centre of an empty transcript. A new chat greets like any assistant; the first message to
/// a wot opened from Wots shows who it goes to.
pub(crate) fn empty_chat(s: &State) -> El {
    if work::composing(s) {
        return work_page::hero(s);
    }
    let hero = col().key("empty-centre").w_full().center().gap(8.0);
    let dm = s.draft_persistent || s.cur().is_some_and(|x| x.kind.as_deref() != Some("chat"));
    let bot_id = s.display_bot();
    match s.bot(&bot_id) {
        Some(bot) if dm => hero
            .child(avatar(bot, 56.0, s.bot_idx(&bot_id), false).mb(8.0))
            .child(
                text(bot.label())
                    .key("empty-title")
                    .font(body(20.0, 600.0))
                    .color(c(TEXT)),
            )
            .child(
                text("Everything you two say stays in this one conversation.".to_string())
                    .key("empty-guide")
                    .font(body(14.0, 400.0))
                    .color(c(TEXT3)),
            ),
        _ => hero.child(
            text(s.hello.line.clone())
                .key("empty-title")
                .font(body(26.0, 600.0))
                .align(Align::Center)
                .max_w(680.0)
                .color(c(TEXT)),
        ),
    }
}

/// Snapshot seed: chats across every recency group, one running, one waiting for approval.
pub(crate) fn history_scene(s: &mut State) {
    const DAY: i64 = 86_400_000;
    let now = now_ms();
    for (i, (title, bot, age, status)) in [
        ("Rename the onboarding steps", "launch-bot", 0, "running"),
        (
            "Churn by plan, last quarter",
            "data-bot",
            0,
            "awaiting_approval",
        ),
        ("Plan the team offsite", "launch-bot", 1, "idle"),
        (
            "Trim the launch video to 30 seconds",
            "media-bot",
            1,
            "idle",
        ),
        ("Invoice reminder wording", "launch-bot", 3, "idle"),
        ("Compare two hosting quotes", "launch-bot", 5, "idle"),
        ("Hero copy options", "copy-bot", 6, "idle"),
        ("Quarterly numbers in one slide", "data-bot", 20, "idle"),
        ("Birthday dinner ideas", "launch-bot", 34, "idle"),
        ("Fix the flaky login test", "launch-bot", 41, "idle"),
    ]
    .into_iter()
    .enumerate()
    {
        s.sessions.push(Session {
            id: format!("demo-chat-h{i}"),
            bot: bot.into(),
            kind: Some("chat".into()),
            title: Some(title.into()),
            status: status.into(),
            updated_at_ms: now - age * DAY - i as i64,
            ..Default::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn rt_at(w: f32, h: f32) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(demo_state(), view, (w, h), env);
        r.poll = Some(poll);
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

    fn has(r: &Runtime<State>, key: &str) -> bool {
        r.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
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

    #[test]
    fn every_rail_item_opens_its_section_and_back_returns_to_the_chat() {
        let mut r = rt_at(1280.0, 800.0);
        for def in &SECTIONS {
            tap(&mut r, &format!("rail/{}", def.slug));
            assert_eq!(active_section(&r.state), Some(def.id), "{}", def.slug);
            match &def.body {
                Body::Panel(_) => {
                    assert_eq!(text_of(&r, "panel-title").as_deref(), Some(def.label));
                    // Work without a project offers to add one instead.
                    let beside = if def.id == Section::Work {
                        "work-add-first"
                    } else {
                        "composer"
                    };
                    assert!(has(&r, beside), "{}: content beside the panel", def.slug);
                }
                Body::Page(_) => {
                    assert!(!has(&r, "sidebar"), "{}: page has no panel", def.slug);
                    assert!(!has(&r, "panel-toggle"), "nothing to toggle on a page");
                    assert!(!has(&r, "settings-modal-card"), "{}: no modal", def.slug);
                    tap(&mut r, "settings-back");
                    assert_eq!(page(&r.state), None, "{}: back leaves it", def.slug);
                    assert_eq!(active_section(&r.state), Some(Section::Work));
                    assert!(has(&r, "work-add-first"));
                }
            }
        }
        // A panel item pressed on a page leaves the page too.
        tap(&mut r, "rail/jobs");
        tap(&mut r, "rail/chats");
        assert_eq!(page(&r.state), None);
        assert!(has(&r, "chat-list"));
    }

    #[test]
    fn sections_share_one_header_geometry() {
        let mut r = rt_at(1280.0, 800.0);
        let keys = ["panel-header", "filter-btn", "search-btn", "panel-add-btn"];
        tap(&mut r, "rail/chats");
        let chats = keys.map(|k| rect(&r, k));
        tap(&mut r, "rail/wots");
        assert_eq!(chats, keys.map(|k| rect(&r, k)));
        // The rail's first item and the chat header's controls line up with it.
        let cy = |b: [f32; 4]| b[1] + b[3] / 2.0;
        for key in ["rail/wots", "overflow-btn", "centre-bot-pill"] {
            let off = cy(rect(&r, key)) - cy(chats[1]);
            assert!(off.abs() <= 1.0, "{key} off the header line by {off}");
        }
    }

    #[test]
    fn surface_is_inset_and_side_panel_is_its_own_rounded_surface() {
        let mut r = rt_at(1400.0, 800.0);
        r.update(|s, _| jobs_page::show_rail_scene(s, 1, None, None));
        settle(&mut r);
        let s = rect(&r, "surface");
        let p = rect(&r, "side-panel");
        assert_eq!([s[0], s[1]], [RAIL_W, STRIP_H]);
        assert!((s[1] + s[3] - (800.0 - INSET)).abs() < 1.0, "{s:?}");
        for key in ["sidebar", "stream-wrap", "composer"] {
            let b = rect(&r, key);
            assert!(
                b[0] >= s[0] - 0.5
                    && b[1] >= s[1] - 0.5
                    && b[0] + b[2] <= s[0] + s[2] + 0.5
                    && b[1] + b[3] <= s[1] + s[3] + 0.5,
                "{key} inside the surface: {b:?} {s:?}"
            );
        }
        assert!(
            (p[0] - (s[0] + s[2]) - INSET).abs() < 1.5,
            "panel sits to the right of the chat with a gap: surface {s:?} panel {p:?}"
        );
        assert!(
            (p[0] + p[2] - (1400.0 - INSET)).abs() < 1.0,
            "panel right edge on the window inset: {p:?}"
        );
        assert!(
            (p[1] - STRIP_H).abs() < 0.5 && (p[1] + p[3] - (800.0 - INSET)).abs() < 1.0,
            "panel spans the surface's height: {p:?}"
        );
    }

    #[test]
    fn toggle_collapses_the_panel_and_a_rail_press_brings_it_back() {
        let mut r = rt_at(1280.0, 800.0);
        let composer = rect(&r, "composer-bar");
        tap(&mut r, "panel-toggle");
        assert!(r.state.shell.collapsed);
        assert!(!has(&r, "sidebar") && !has(&r, "divider"));
        assert!(rect(&r, "composer-bar")[0] < composer[0], "chat re-centres");
        tap(&mut r, "panel-toggle");
        assert!(has(&r, "sidebar"));
        tap(&mut r, "panel-toggle");
        tap(&mut r, "rail/wots");
        assert!(!r.state.shell.collapsed);
        assert!(has(&r, "bot-list"));
    }

    #[test]
    fn collapsed_state_round_trips_and_keeps_other_keys() {
        let dir = std::env::temp_dir().join(format!("wot-shell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("desktop.json");
        assert!(!load_collapsed_at(&path), "no file: panel shown");
        std::fs::write(&path, r#"{"other":1}"#).unwrap();
        save_collapsed_at(&path, true).unwrap();
        assert!(load_collapsed_at(&path));
        assert_eq!(
            read_desktop_map(&path).get("other"),
            Some(&serde_json::json!(1))
        );
        save_collapsed_at(&path, false).unwrap();
        assert!(!load_collapsed_at(&path));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn narrow_window_trades_the_section_panel_for_the_side_panel_and_back() {
        let mut r = rt_at(900.0, 600.0);
        assert!(
            has(&r, "sidebar"),
            "the minimum window still fits the panel"
        );
        tap(&mut r, "side-toggle");
        assert!(
            !has(&r, "sidebar") && has(&r, "side-panel"),
            "the side panel takes the room from the section panel"
        );
        assert!(!r.state.shell.collapsed, "the user's choice is untouched");
        // A section rail press gives the room back to the section panel, so the side panel gives
        // way until it is opened again.
        tap(&mut r, "rail/wots");
        assert!(
            has(&r, "sidebar") && !has(&r, "side-panel"),
            "the side panel yields to the section panel"
        );
        assert!(!r.state.side.open, "and remembers that it yielded");
    }

    #[test]
    fn rail_badges_only_sections_the_panel_is_not_showing() {
        let mut r = rt_at(1280.0, 800.0);
        r.update(|s, _| history_scene(s));
        settle(&mut r);
        assert!(!has(&r, "rail/chats-badge"), "listed beside it");
        assert!(has(&r, "rail/wots-badge"));
        tap(&mut r, "rail/wots");
        assert!(has(&r, "rail/chats-badge"));
        assert!(!has(&r, "rail/wots-badge"));
        // With the panel hidden nothing lists them: both badge.
        tap(&mut r, "panel-toggle");
        assert!(has(&r, "rail/chats-badge") && has(&r, "rail/wots-badge"));
    }

    #[test]
    fn wots_item_wears_the_default_face_or_the_one_that_waits() {
        let mut r = rt_at(1280.0, 800.0);
        let default = r.state.default_bot();
        assert!(has(&r, &format!("rail-face/{default}")));
        assert!(rect(&r, "rail/wots")[1] < rect(&r, "rail/chats")[1]);
        assert!(rect(&r, "rail/chats")[1] < rect(&r, "rail/work")[1]);
        r.update(|s, _| history_scene(s));
        settle(&mut r);
        let s = &r.state;
        let waits = s
            .bots
            .iter()
            .find(|b| wot_matches_status(s, b, StatusFilter::NeedsApproval))
            .map(|b| b.id.clone())
            .expect("the scene has a wot waiting");
        assert!(has(&r, &format!("rail-face/{waits}")));
    }

    #[test]
    fn filters_narrow_each_section() {
        let mut r = rt_at(1280.0, 800.0);
        r.update(|s, _| history_scene(s));
        settle(&mut r);
        let all = r.state.chat_order.len();
        tap(&mut r, "filter-btn");
        tap(&mut r, "filter-status/Needs approval");
        assert!(has(&r, "filter-menu"), "menu stays for a second choice");
        assert_eq!(r.state.chat_order, ["demo-chat-h1"]);
        assert!(has(&r, "filter-on"), "an active filter shows on its button");
        tap(&mut r, "filter-status/All");
        tap(&mut r, "filter-wot/data-bot");
        assert_eq!(r.state.chat_order, ["demo-chat-h1", "demo-chat-h7"]);
        tap(&mut r, "filter-wot-any");
        assert_eq!(r.state.chat_order.len(), all);
        // The trigger closes what it opened, instead of reopening it.
        tap(&mut r, "filter-btn");
        assert!(!has(&r, "filter-menu"));
        // An outside press closes the menu too.
        tap(&mut r, "filter-btn");
        r.pointer_down(800.0, 400.0);
        r.pointer_up(800.0, 400.0);
        settle(&mut r);
        assert!(!has(&r, "filter-menu"));

        tap(&mut r, "rail/wots");
        tap(&mut r, "filter-btn");
        tap(&mut r, "filter-status/Needs approval");
        assert!(has(&r, "botrow/launch-bot") && !has(&r, "botrow/data-bot"));
        // A deleted wot's filter must not hide every chat.
        r.update(|s, _| s.shell.chat_bot = Some("gone".into()));
        settle(&mut r);
        assert_eq!(r.state.chat_order.len(), all);
    }

    #[test]
    fn chats_group_by_local_day() {
        assert_eq!(local_day(0, -3600), -1, "offset moves the day boundary");
        assert_eq!(local_day(86_399_999, 0), 0);
        for (ago, name) in [
            (-1, "Today"),
            (0, "Today"),
            (1, "Yesterday"),
            (2, "Previous 7 days"),
            (7, "Previous 7 days"),
            (8, "Older"),
        ] {
            assert_eq!(recency_group(20_000 - ago, 20_000), name, "{ago} days ago");
        }
        let mut r = rt_at(1280.0, 800.0);
        r.update(|s, _| history_scene(s));
        settle(&mut r);
        let groups: Vec<_> = r
            .state
            .shell
            .chat_rows
            .iter()
            .filter_map(|row| match row {
                ChatRow::Group(name) => Some(*name),
                ChatRow::Chat(_) => None,
            })
            .collect();
        assert_eq!(groups, ["Today", "Yesterday", "Previous 7 days", "Older"]);
        for name in groups {
            assert!(has(&r, &format!("chat-group/{name}")));
        }
    }

    #[test]
    fn new_chat_greets_and_a_wot_draft_names_the_wot() {
        let mut r = rt_at(1280.0, 800.0);
        tap(&mut r, "rail/wots");
        tap(&mut r, "botrow/design-bot");
        assert_eq!(text_of(&r, "empty-title").as_deref(), Some("Design Bot"));
        assert!(bot_row_selected(&r.state, "design-bot"));
        // + in Chats starts a chat with the default wot, whatever was open.
        tap(&mut r, "rail/chats");
        tap(&mut r, "panel-add-btn");
        assert!(matches!(r.state.sel, Sel::Draft) && !r.state.draft_persistent);
        assert_eq!(r.state.draft_bot, r.state.default_bot());
        assert_eq!(
            text_of(&r, "empty-title").as_deref(),
            Some("What can I help you with?")
        );
        // + in Wots opens the new-wot flow.
        tap(&mut r, "rail/wots");
        let sel_before = r.state.draft_bot.clone();
        tap(&mut r, "panel-add-btn");
        assert_eq!(r.state.draft_bot, sel_before);
        assert!(r.state.wot_admin.open);
    }

    #[test]
    fn latest_line_is_plain_first_line() {
        let item = |text: &str| Item::Assistant {
            scan: scan_of(text),
            key: "k".into(),
            turn: "t".into(),
            text: text.into(),
            worked_s: None,
        };
        let mut ses = Session::default();
        assert_eq!(latest_line(&ses), None);
        ses.items = vec![item("old"), item("\n## **Done** with `x`\nmore")];
        assert_eq!(latest_line(&ses).as_deref(), Some("Done with x"));
    }
}
