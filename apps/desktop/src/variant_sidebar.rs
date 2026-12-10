//! Variant-sidebar designer file: scenes `variant-sidebar-a|b`
//! (`which` = 1|2). Owns the whole root element for those scenes.
//!
//! A "Linear shell" (docs/research/linear-app.md): fixed top block (wot
//! switcher, the one filled "New chat" row, search), a scrolling middle
//! (Chats then Wots, 30+ generated rows), and a pinned bottom block
//! (connection line + Settings). The middle is the only `grow+shrink`
//! child and carries the `ScrollSpec`, so it absorbs all overflow and
//! Settings can never be pushed off screen — the old sidebar's bug.
//!
//! B "Grok Bot roster" (docs/research/grok-chat.md Bot section): one
//! circle plus button + search icon on top, then pinned bots, all bots,
//! chats in the scroll middle, and a pinned account block at the bottom
//! ("you@machine" with the open Settings menu stub above it). The
//! "New bot" row's plus is a text glyph inside a plain (non-button) row:
//! the circle is the only plus *button*.
//!
//! Both chat panes are clean: bot name + status in the header, and
//! Memory/Skills/MCP/Persona live in the open "..." overflow menu stub.
//! Colours are existing `main.rs` tokens only; the single accent
//! (`MENTION`) is spent on the one create action per variant.

use super::*;

const PLUS: &str = "+";
const SEARCH_GLYPH: &str = "\u{2315}"; // ⌕, same glyph the real sidebar uses
const CHEVRON: &str = "\u{2304}"; // ⌄
const GEAR: &str = "\u{2699}\u{FE0E}"; // ⚙ (text presentation)

const TIMES: [&str; 6] = ["now", "5m", "1h", "2h", "Yesterday", "Mon"];

const CHAT_TITLES: [&str; 24] = [
    "Launch email subject lines",
    "Refactor the sidebar scrolling and settings pinning so long chat histories never push Settings off screen again",
    "Weekly numbers and churn",
    "Pendel Arc press list",
    "Q3 receipts to chase",
    "Hero section notes",
    "Schedule the social posts",
    "Morning briefing routine",
    "LinkedIn post draft",
    "Fix the onboarding flow",
    "Compare three pricing pages",
    "Review the PRD edits",
    "Video clips to cut",
    "Inbox triage rules",
    "Travel options for the workshop",
    "Metrolist playlist audit",
    "Daemon socket path on macOS",
    "Skill review follow-ups",
    "Memory dedupe pass",
    "MCP server shortlist",
    "Compaction summary check",
    "Guard spend-cap settings",
    "Secret vault host allowlists",
    "Design review comments",
];

const WOT_IDS: [&str; 12] = [
    "launch-bot",
    "data-bot",
    "media-bot",
    "design-bot",
    "copy-bot",
    "expense-bot",
    "research-bot",
    "mail-bot",
    "calendar-bot",
    "travel-bot",
    "finance-bot",
    "social-bot",
];

fn initial(label: &str) -> String {
    label
        .chars()
        .next()
        .map(|ch| ch.to_uppercase().collect())
        .unwrap_or_else(|| "?".into())
}

fn section_label(key: String, label: &str, mt: f32) -> El {
    text(label.to_string())
        .key(key)
        .ml(10.0)
        .mt(mt)
        .mb(2.0)
        .font(body(11.0, 600.0))
        .color(c(MUTED))
}

fn avatar_circle(key: String, label: &str) -> El {
    el().key(key)
        .size(24.0, 24.0)
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .center()
        .shrink()
        .child(text(initial(label)).font(body(11.0, 600.0)).color(c(TEXT2)))
}

fn plain_row_inner(key: String) -> El {
    el().key(key)
        .w_full()
        .h(34.0)
        .px(10.0)
        .radius(10.0)
        .center_y()
        .hover_fill(c(SURFACE))
        .press_scale(0.99)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
}

/// A row: neutral avatar dot, name (truncates, never overflows), muted time.
fn named_row(prefix: &str, kind: &str, idx: usize, name: &str, time: &str, selected: bool) -> El {
    let mut r = plain_row_inner(format!("{prefix}-{kind}-row-{idx}"))
        .role("button")
        .label(name.to_string())
        .on_press(|_st: &mut State| {});
    if selected {
        r = r.fill(c(SURFACE2));
    }
    r.child(avatar_circle(format!("{prefix}-{kind}-avatar-{idx}"), name))
        .child(
            text(name.to_string())
                .ml(9.0)
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(if selected { c(TEXT) } else { c(TEXT2) })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(time.to_string())
                .ml(8.0)
                .font(body(11.5, 400.0))
                .color(c(MUTED))
                .shrink(),
        )
}

/// Grok-Bot roster row: status dot, name, unread chip only where real.
fn bot_row(prefix: &str, idx: usize, name: &str, running: bool, unread: u32, selected: bool) -> El {
    let mut r = plain_row_inner(format!("{prefix}-bot-row-{idx}"))
        .role("button")
        .label(name.to_string())
        .on_press(|_st: &mut State| {});
    if selected {
        r = r.fill(c(SURFACE2));
    }
    r = r
        .child(
            el().key(format!("{prefix}-bot-dot-{idx}"))
                .size(8.0, 8.0)
                .radius(4.0)
                .fill(if running { c(GREEN_OK) } else { c(BORDER3) })
                .shrink(),
        )
        .child(
            text(name.to_string())
                .ml(10.0)
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(if selected { c(TEXT) } else { c(TEXT2) })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if unread > 0 {
        r = r.child(
            el().key(format!("{prefix}-bot-unread-{idx}"))
                .h(20.0)
                .px(7.0)
                .ml(8.0)
                .center()
                .radius(10.0)
                .fill(c(BUBBLE_BOT))
                .shrink()
                .child(
                    text(unread.to_string())
                        .font(body(11.0, 600.0))
                        .color(c(TEXT)),
                ),
        );
    }
    r
}

fn settings_row(key: String) -> El {
    el().key(key)
        .role("button")
        .label("Settings".to_string())
        .w_full()
        .h(36.0)
        .px(10.0)
        .radius(10.0)
        .center_y()
        .hover_fill(c(SURFACE2))
        .press_scale(0.99)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(|st: &mut State| {
            st.page = Page::Settings;
        })
        .child(
            text(GEAR.to_string())
                .font(body(14.0, 400.0))
                .color(c(TEXT2))
                .shrink(),
        )
        .child(
            text("Settings".to_string())
                .ml(9.0)
                .font(body(13.0, 500.0))
                .color(c(TEXT2))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

fn hairline(key: String) -> El {
    el().key(key).w_full().h(1.0).fill(c(BORDER))
}

fn scroll_middle(key: String, inner: El) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .shrink()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(16.0)
        .child(inner)
}

fn menu_item(prefix: &str, label: &str, page: Option<Page>) -> El {
    let key = format!("{prefix}-overflow-{label}");
    let mut item = el()
        .key(key)
        .role("button")
        .label(label.to_string())
        .w_full()
        .h(32.0)
        .px(10.0)
        .radius(8.0)
        .center_y()
        .hover_fill(c(SURFACE2))
        .press_scale(0.99)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .child(
            text(label.to_string())
                .font(body(13.0, 500.0))
                .color(c(TEXT2))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    item = match page {
        Some(p) => item.on_press(move |st: &mut State| {
            st.page = p;
        }),
        None => item.on_press(|_st: &mut State| {}),
    };
    item
}

/// Clean chat pane: header carries bot name + status and a "..." overflow
/// (shown open as a stub so it is clear where Memory/Skills/MCP/Persona
/// went). No pills. The composer stub deliberately has no plus.
fn chat_pane(s: &State, prefix: &str) -> El {
    let bot_id = s.default_bot();
    let bot_name = prettify(&bot_id);
    let status = s
        .cur()
        .map(|x| x.status.clone())
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| "idle".into());
    col()
        .key(format!("{prefix}-chat-pane"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(c(APP_BG))
        .child(
            row()
                .key(format!("{prefix}-chat-header"))
                .w_full()
                .h(56.0)
                .px(18.0)
                .gap(10.0)
                .center_y()
                .child(
                    el().key(format!("{prefix}-chat-status-dot"))
                        .size(8.0, 8.0)
                        .radius(4.0)
                        .fill(if status == "running" {
                            c(GREEN_OK)
                        } else {
                            c(BORDER3)
                        })
                        .shrink(),
                )
                .child(
                    col()
                        .key(format!("{prefix}-chat-head-text"))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text(bot_name.clone())
                                .font(body(14.0, 600.0))
                                .color(c(TEXT))
                                .truncate(),
                        )
                        .child(
                            text(format!("{status} · @{bot_id}"))
                                .font(body(11.5, 400.0))
                                .color(c(MUTED))
                                .truncate(),
                        ),
                )
                .child(
                    el().key(format!("{prefix}-overflow-btn"))
                        .role("button")
                        .label("More actions for this wot".to_string())
                        .size(32.0, 32.0)
                        .center()
                        .radius(16.0)
                        .fill(c(SURFACE))
                        .border(1.0, c(BORDER2))
                        .hover_fill(c(SURFACE2))
                        .press_scale(0.96)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .child(
                            text("...".to_string())
                                .font(body(13.0, 600.0))
                                .color(c(TEXT2)),
                        ),
                ),
        )
        .child(hairline(format!("{prefix}-chat-hairline")))
        .child(
            row()
                .key(format!("{prefix}-overflow-row"))
                .w_full()
                .px(18.0)
                .mt(8.0)
                .justify_end()
                .child(
                    col()
                        .key(format!("{prefix}-overflow-menu"))
                        .w(200.0)
                        .px(6.0)
                        .py(6.0)
                        .gap(2.0)
                        .radius(12.0)
                        .fill(c(SURFACE))
                        .border(1.0, c(BORDER2))
                        .child(menu_item(prefix, "Memory", Some(Page::Memory)))
                        .child(menu_item(prefix, "Skills", Some(Page::Skills)))
                        .child(menu_item(prefix, "MCP servers", Some(Page::Mcp)))
                        .child(menu_item(prefix, "Persona", None)),
                ),
        )
        .child(
            col()
                .key(format!("{prefix}-chat-body"))
                .w_full()
                .grow(1.0)
                .shrink()
                .px(24.0)
                .pt(24.0)
                .child(
                    row()
                        .key(format!("{prefix}-chat-stub"))
                        .w_full()
                        .center()
                        .child(
                            text(format!("Chat with {bot_name}"))
                                .font(body(15.0, 500.0))
                                .color(c(TEXT3))
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                ),
        )
        .child(
            row()
                .key(format!("{prefix}-composer-row"))
                .w_full()
                .px(24.0)
                .pt(8.0)
                .pb(18.0)
                .child(
                    el().key(format!("{prefix}-composer"))
                        .w_full()
                        .h(44.0)
                        .px(16.0)
                        .center_y()
                        .radius(22.0)
                        .fill(c(SURFACE))
                        .border(1.0, c(BORDER2))
                        .child(
                            text(format!("Message {bot_name}…"))
                                .font(body(13.5, 400.0))
                                .color(c(TEXT3))
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                ),
        )
}

fn sidebar_a(s: &State) -> El {
    let p = "a";
    let default_name = prettify(&s.default_bot());
    let conn = if s.conn_label.is_empty() {
        "connected".to_string()
    } else {
        s.conn_label.clone()
    };

    let mut middle = col()
        .key("a-scroll-inner")
        .w_full()
        .pt(10.0)
        .pb(8.0)
        .gap(2.0);
    middle = middle.child(section_label("a-chats-label".into(), "Chats", 0.0));
    for (i, title) in CHAT_TITLES.iter().enumerate() {
        middle = middle.child(named_row(
            p,
            "chat",
            i,
            title,
            TIMES[i % TIMES.len()],
            i == 0,
        ));
    }
    middle = middle.child(section_label("a-wots-label".into(), "Wots", 12.0));
    for (i, wot) in WOT_IDS.iter().enumerate() {
        middle = middle.child(named_row(
            p,
            "wot",
            i,
            &prettify(wot),
            TIMES[(i + 2) % TIMES.len()],
            false,
        ));
    }

    col()
        .key("sidebar-a")
        .w(260.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .pt(14.0)
        .px(14.0)
        .pb(10.0)
        // Fixed top block: switcher, the one filled New chat, search.
        .child(el().key("a-traffic-space").h(26.0).w_full())
        .child(
            el().key("a-switcher")
                .role("button")
                .label(format!("Switch wot, current: {default_name}"))
                .w_full()
                .h(34.0)
                .px(10.0)
                .radius(10.0)
                .center_y()
                .hover_fill(c(SURFACE))
                .press_scale(0.99)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|_st: &mut State| {})
                .child(avatar_circle("a-switcher-avatar".into(), &default_name))
                .child(
                    text(default_name.clone())
                        .ml(9.0)
                        .font(body(13.5, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    text(CHEVRON.to_string())
                        .font(body(13.0, 500.0))
                        .color(c(TEXT3))
                        .shrink(),
                ),
        )
        .child(
            el().key("a-new-chat")
                .role("button")
                .label("New chat".to_string())
                .w_full()
                .h(36.0)
                .mt(8.0)
                .center()
                .radius(10.0)
                .fill(c(MENTION))
                .press_scale(0.98)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|st: &mut State| new_chat(st))
                .child(
                    text(PLUS.to_string())
                        .font(body(16.0, 600.0))
                        .color(c("#111111")),
                )
                .child(
                    text("New chat".to_string())
                        .ml(7.0)
                        .font(body(13.5, 600.0))
                        .color(c("#111111")),
                ),
        )
        .child(
            el().key("a-search")
                .role("button")
                .label("Search bots and chats".to_string())
                .w_full()
                .h(34.0)
                .mt(8.0)
                .px(10.0)
                .radius(10.0)
                .center_y()
                .fill(c(SURFACE))
                .border(1.0, c(BORDER2))
                .hover_fill(c(SURFACE2))
                .press_scale(0.99)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|_st: &mut State| {})
                .child(
                    text(SEARCH_GLYPH.to_string())
                        .font(body(14.0, 400.0))
                        .color(c(TEXT3))
                        .shrink(),
                )
                .child(
                    text("Search".to_string())
                        .ml(8.0)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        )
        // Scrolling middle: the only grow/shrink child, so it alone overflows.
        .child(scroll_middle("a-scroll".into(), middle))
        // Pinned bottom block: never scrolls away.
        .child(hairline("a-bottom-hairline".into()))
        .child(
            row()
                .key("a-connection")
                .w_full()
                .h(28.0)
                .px(10.0)
                .center_y()
                .child(
                    el().key("a-connection-dot")
                        .size(7.0, 7.0)
                        .radius(3.5)
                        .fill(if s.connected { c(GREEN_OK) } else { c(BORDER3) })
                        .shrink(),
                )
                .child(
                    text(conn)
                        .ml(8.0)
                        .font(body(11.5, 400.0))
                        .color(c(MUTED))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        )
        .child(settings_row("a-settings".into()))
}

fn sidebar_b(s: &State) -> El {
    let _ = s;
    let p = "b";
    let unread = |idx: usize| match idx {
        0 => 2,
        3 => 1,
        7 => 4,
        _ => 0,
    };

    let mut middle = col()
        .key("b-scroll-inner")
        .w_full()
        .pt(10.0)
        .pb(8.0)
        .gap(2.0);
    middle = middle.child(section_label("b-pinned-label".into(), "Pinned bots", 0.0));
    for (i, wot) in WOT_IDS.iter().take(3).enumerate() {
        middle = middle.child(bot_row(p, i, &prettify(wot), i < 2, unread(i), i == 0));
    }
    middle = middle.child(section_label("b-all-bots-label".into(), "All bots", 12.0));
    for (i, wot) in WOT_IDS.iter().skip(3).enumerate() {
        let idx = i + 3;
        middle = middle.child(bot_row(
            p,
            idx,
            &prettify(wot),
            idx % 4 == 0,
            unread(idx),
            false,
        ));
    }
    // Plain row, not a button: the plus glyph here is row data, so the
    // circle above stays the only plus button on screen.
    middle = middle.child(
        el().key("b-new-bot-row")
            .w_full()
            .h(36.0)
            .px(10.0)
            .radius(10.0)
            .center_y()
            .child(
                el().key("b-new-bot-glyph-box")
                    .size(20.0, 20.0)
                    .center()
                    .shrink()
                    .child(
                        text(PLUS.to_string())
                            .font(body(15.0, 600.0))
                            .color(c(TEXT2)),
                    ),
            )
            .child(
                text("New bot".to_string())
                    .ml(6.0)
                    .font(body(13.0, 500.0))
                    .color(c(TEXT2))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            ),
    );
    middle = middle.child(section_label("b-chats-label".into(), "Chats", 12.0));
    for (i, title) in CHAT_TITLES.iter().enumerate() {
        middle = middle.child(named_row(
            p,
            "chat",
            i,
            title,
            TIMES[i % TIMES.len()],
            false,
        ));
    }

    col()
        .key("sidebar-b")
        .w(260.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .pt(14.0)
        .px(14.0)
        .pb(10.0)
        // Fixed top: the one circle plus button, search icon, tooltip stub.
        .child(el().key("b-traffic-space").h(26.0).w_full())
        .child(
            row()
                .key("b-top-row")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    el().key("b-new-chat-circle")
                        .role("button")
                        .label("New chat".to_string())
                        .size(36.0, 36.0)
                        .center()
                        .radius(18.0)
                        .fill(c(MENTION))
                        .press_scale(0.94)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|st: &mut State| new_chat(st))
                        .child(
                            text(PLUS.to_string())
                                .font(body(18.0, 600.0))
                                .color(c("#111111")),
                        ),
                )
                .child(icon_circle(
                    "b-search-btn",
                    SEARCH_GLYPH,
                    "Search bots and chats",
                    36.0,
                    |_| {},
                )),
        )
        .child(
            text("New chat".to_string())
                .key("b-new-chat-tooltip")
                .ml(4.0)
                .mt(4.0)
                .font(body(11.0, 400.0))
                .color(c(MUTED)),
        )
        // Scrolling middle: pinned bots, all bots, chats.
        .child(scroll_middle("b-scroll".into(), middle))
        // Pinned bottom: open account-menu stub (Settings inside), then account.
        .child(hairline("b-bottom-hairline".into()))
        .child(
            col()
                .key("b-account-menu")
                .w_full()
                .mt(8.0)
                .px(6.0)
                .py(6.0)
                .gap(2.0)
                .radius(12.0)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER2))
                .child(settings_row("b-menu-settings".into()))
                .child(
                    el().key("b-menu-sign-out")
                        .role("button")
                        .label("Sign out".to_string())
                        .w_full()
                        .h(32.0)
                        .px(10.0)
                        .radius(10.0)
                        .center_y()
                        .hover_fill(c(SURFACE2))
                        .press_scale(0.99)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|_st: &mut State| {})
                        .child(
                            text("Sign out".to_string())
                                .font(body(13.0, 500.0))
                                .color(c(TEXT2))
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                ),
        )
        .child(
            el().key("b-account-row")
                .role("button")
                .label("Account: you@machine".to_string())
                .w_full()
                .h(36.0)
                .mt(4.0)
                .px(10.0)
                .radius(10.0)
                .center_y()
                .hover_fill(c(SURFACE))
                .press_scale(0.99)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|_st: &mut State| {})
                .child(avatar_circle("b-account-avatar".into(), "you@machine"))
                .child(
                    text("you@machine".to_string())
                        .ml(9.0)
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        )
}

pub fn variant_sidebar(s: &State, which: u8) -> El {
    let sidebar = if which == 1 {
        sidebar_a(s)
    } else {
        sidebar_b(s)
    };
    let prefix = if which == 1 { "a" } else { "b" };
    row()
        .key(format!("variant-sidebar-{prefix}"))
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(sidebar)
        .child(chat_pane(s, prefix))
}
