//! Variant-sidebar designer file: scenes `variant-sidebar-a|b`
//! (`which` = 1|2). Owns the whole root element for those scenes.
//!
//! Round 3, `which == 1` "Current sidebar, fixed": today's sidebar order
//! and look kept (search + New chat on top, blob tiles / bot rows, Chats,
//! Library and Workspace nav) with the round-2 flaws fixed in place. The
//! middle (Wots, Chats, Library, Workspace) is the only scrolling column
//! (`grow` + `shrink` + `min_h(0)`, `ScrollSpec`, stick_bottom false, no
//! edge fade, 32 generated chat rows), so it clips hard at its own box —
//! never behind the pinned bottom block, which is a solid-filled column
//! (hairline on top, offline banner when down, Settings row, user row)
//! painted after the scroller. Exactly one plus glyph in the whole scene:
//! inside the neutral raised "New chat" pill. The main chat header leads
//! with the wot's own blob avatar, name + status, and one trailing
//! overflow button; the second frame strip below (same width, full-width
//! hairline above it) shows that same header with the menu open
//! (Memory, Skills, MCP servers, Persona; icon glyph + label rows
//! separated by hairlines inside a rounded card).
//!
//! B "Grok Bot roster" (docs/research/grok-chat.md Bot section): one
//! circle plus button + search icon on top, then pinned bots, all bots,
//! chats in the scroll middle, and a pinned account block at the bottom
//! ("you@machine" with the open Settings menu stub above it). The
//! "New bot" row's plus is a text glyph inside a plain (non-button) row:
//! the circle is the only plus *button*. Unchanged from round 1.
//!
//! Colours are existing `main.rs` tokens only. Branch 1 has no global
//! accent: the New chat pill is the neutral raised inverse pill (`TEXT`
//! fill, `APP_BG` label/glyph), and saturated colour appears only inside
//! each wot's own blob avatar / running dot (`ACCENTS[bot.accent]`, used
//! exactly as stored, no remapping) plus small semantic status dots;
//! branch 2 keeps its round-1 look.

use super::*;

const PLUS: &str = "+";
const SEARCH_GLYPH: &str = "\u{2315}"; // ⌕, same glyph the real sidebar uses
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

/// Branch 1 only: 32 generated chat rows so the scrolling middle must
/// overflow and prove the pinned bottom block stays put.
const FIXED_CHAT_TITLES: [&str; 32] = [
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
    "Onboarding email variants",
    "Pricing page heatmap notes",
    "Support inbox routing rules",
    "Release notes for v2.4",
    "Workshop travel and hotels",
    "README quickstart rewrite",
    "Weekly metrics review",
    "Launch checklist sign-off",
];

const FIXED_CHAT_TAGS: [&str; 4] = ["@launch-bot", "@design-bot", "@copy-bot", "@expense-bot"];

/// Fallback bot rows, used only if the demo State carries no bots.
const FIXED_FALLBACK_BOTS: [(&str, &str); 6] = [
    ("launch-bot", "I drafted the launch email subject lines"),
    ("design-bot", "I reviewed the PRD and left comments"),
    ("copy-bot", "I updated all the launch copy"),
    ("expense-bot", "I found 7 receipts missing"),
    ("data-bot", "Weekly numbers are ready to review"),
    ("media-bot", "Video clips are queued for cutting"),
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

/// Branch-1 section label (SB7): one style everywhere — 13px/600
/// plain-case `TEXT3`, inset aligned with the row content edge above it,
/// one `mt16 mb6` rhythm between sections.
fn fixed_section_label(key: String, label: &str) -> El {
    text(label.to_string())
        .key(key)
        .ml(10.0)
        .mt(16.0)
        .mb(6.0)
        .font(body(13.0, 600.0))
        .color(c(TEXT3))
}

/// Branch-1 scrolling middle (SB1): `grow` + `min_h(0)` so the flex column
/// gives this box exactly the leftover height, and the scroller clips its
/// content at that box edge. No edge fade: the old 16px fade left a ghost
/// half-row straddling the footer hairline. The solid pinned footer below
/// (painted after this) covers anything residual.
fn fixed_scroll_middle(key: String, inner: El) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(inner)
}

/// Branch-1 overflow-menu item (SB6, account-menu anatomy): a 16px glyph
/// slot + 13px label row, hover raised one step, press 0.97. Rows are
/// separated by hairlines in the card (see `fixed_open_strip`).
fn fixed_menu_item(prefix: &str, label: &str, glyph: &str, page: Option<Page>) -> El {
    let key = format!("{prefix}-overflow-{label}");
    let glyph = glyph.to_string();
    let mut item = el()
        .key(key)
        .role("button")
        .label(label.to_string())
        .w_full()
        .h(32.0)
        .px(8.0)
        .radius(8.0)
        .center_y()
        .hover_fill(c(SURFACE2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .child(
            el().key(format!("{prefix}-menu-glyph-{label}"))
                .size(16.0, 16.0)
                .center()
                .shrink()
                .child(text(glyph).font(body(14.0, 400.0)).color(c(TEXT3))),
        )
        .child(
            text(label.to_string())
                .ml(8.0)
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

/// Branch-1 search button (SB2): the `⌕` glyph centred at 18px in a 36px
/// neutral circle (`SURFACE2` fill, `BORDER2` hairline) beside the pill —
/// no plus glyph here.
fn fixed_search_btn(key: &str) -> El {
    el().key(key.to_string())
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
        .child(
            text(SEARCH_GLYPH.to_string())
                .font(body(18.0, 400.0))
                .color(c(TEXT2)),
        )
}

/// Blob avatar in the current app's spirit: the bot's rounded shape in
/// its own accent colour with the two dark eyes. The accent is used
/// exactly as stored (`ACCENTS[bot.accent]`) — no remapping, so a blue
/// wot wears blue.
fn blob_avatar_fixed(key: String, accent_idx: usize, shape_idx: usize, size: f32) -> El {
    let idx = accent_idx % ACCENTS.len();
    let (light, base) = ACCENTS[idx];
    let eye_w = (size * 0.1).max(3.0);
    let eye_h = (size * 0.18).max(5.0);
    let eyes = row()
        .key(format!("{key}-eyes"))
        .gap(4.0)
        .center()
        .child(
            el().key(format!("{key}-eye-l"))
                .w(eye_w)
                .h(eye_h)
                .radius(eye_w / 2.0)
                .fill(c(APP_BG))
                .shrink(),
        )
        .child(
            el().key(format!("{key}-eye-r"))
                .w(eye_w)
                .h(eye_h)
                .radius(eye_w / 2.0)
                .fill(c(APP_BG))
                .shrink(),
        );
    let blob = el()
        .key(key)
        .size(size, size)
        .center()
        .gradient(c(light), c(base))
        .shrink()
        .child(eyes);
    match shape_idx % 6 {
        1 => blob.radius(size * 0.28).rotate(-0.21),
        3 => blob.radius(size * 0.24).rotate(std::f32::consts::FRAC_PI_4),
        4 => blob.w(size * 0.52).h(size * 0.88).radius(size * 0.26),
        _ => blob.radius(size / 2.0),
    }
}

/// Today's bot tile (first three bots), same size and density.
fn fixed_tile(
    key: String,
    name: &str,
    accent: usize,
    shape: usize,
    selected: bool,
    idx: usize,
) -> El {
    let mut t = el()
        .key(key)
        .role("button")
        .label(name.to_string())
        .grow(1.0)
        .h(60.0)
        .center()
        .radius(18.0)
        .hover_fill(c(SURFACE))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(|_st: &mut State| {});
    if selected {
        // Selection ring in this wot's OWN accent (identity lives here).
        t = t
            .fill(c(SURFACE2))
            .border(2.0, c(ACCENTS[accent % ACCENTS.len()].0));
    }
    t.child(blob_avatar_fixed(
        format!("fixed-tile-face-{idx}"),
        accent,
        shape,
        40.0,
    ))
}

/// Today's two-line bot row: blob, name, preview, status dot.
fn fixed_bot_row(
    idx: usize,
    name: &str,
    preview: &str,
    accent: usize,
    shape: usize,
    running: bool,
) -> El {
    el().key(format!("fixed-bot-row-{idx}"))
        .role("button")
        .label(name.to_string())
        .w_full()
        .h(48.0)
        .px(10.0)
        .radius(12.0)
        .center_y()
        .hover_fill(c(SURFACE))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(|_st: &mut State| {})
        .child(blob_avatar_fixed(
            format!("fixed-bot-face-{idx}"),
            accent,
            shape,
            34.0,
        ))
        .child(
            col()
                .key(format!("fixed-bot-text-{idx}"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .ml(10.0)
                .child(
                    text(name.to_string())
                        .font(body(14.0, 600.0))
                        .color(c(TEXT))
                        .truncate(),
                )
                .child(
                    text(preview.to_string())
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .truncate(),
                ),
        )
        .child(
            el().key(format!("fixed-bot-dot-{idx}"))
                .size(8.0, 8.0)
                .radius(4.0)
                // Running = this wot's own accent (data); idle stays neutral.
                .fill(if running {
                    c(ACCENTS[accent % ACCENTS.len()].0)
                } else {
                    c(BORDER3)
                })
                .ml(8.0)
                .shrink(),
        )
}

/// Today's chat row: status dot, title (truncates in-row), @bot tag.
fn fixed_chat_row(idx: usize, title: &str, tag: &str, selected: bool) -> El {
    let mut r = el()
        .key(format!("fixed-chat-row-{idx}"))
        .role("button")
        .label(title.to_string())
        .w_full()
        .h(34.0)
        .px(10.0)
        .radius(10.0)
        .center_y()
        .hover_fill(c(SURFACE))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(|_st: &mut State| {});
    if selected {
        r = r.fill(c(SURFACE2));
    }
    r = r
        .child(
            el().key(format!("fixed-chat-dot-{idx}"))
                .size(8.0, 8.0)
                .radius(4.0)
                .fill(if selected { c(TEXT2) } else { c(BORDER3) })
                .shrink(),
        )
        .child(
            text(title.to_string())
                .ml(8.0)
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(if selected { c(TEXT) } else { c(TEXT2) })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(tag.to_string())
                .ml(8.0)
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
        );
    if selected {
        // Delete as a real 24px hit target (was a bare 10px glyph).
        r = r.child(
            el().key(format!("fixed-chat-delete-{idx}"))
                .role("button")
                .label("Delete chat".to_string())
                .size(24.0, 24.0)
                .ml(4.0)
                .center()
                .radius(12.0)
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|_st: &mut State| {})
                .shrink()
                .child(
                    text("\u{2715}".to_string())
                        .font(body(12.0, 500.0))
                        .color(c(TEXT3)),
                ),
        );
    }
    r
}

/// Today's nav row, dot included, with a neutral selected surface. The
/// leading dot is the honest existing glyph for these rows (no fake gear
/// icon asset exists in this app); `chevron` adds the reference-style
/// trailing chevron where a row opens something (Settings, SB5/SB8).
fn fixed_nav_row(key: String, label: &str, page: Page, active: bool, chevron: bool) -> El {
    let mut r = el()
        .key(key)
        .role("button")
        .label(label.to_string())
        .w_full()
        .h(34.0)
        .px(10.0)
        .radius(10.0)
        .center_y()
        .hover_fill(c(SURFACE))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| {
            st.page = page;
        });
    if active {
        r = r.fill(c(SURFACE2));
    }
    r = r
        .child(
            el().key(format!("fixed-nav-dot-{label}"))
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(if active { c(TEXT2) } else { c(BORDER3) })
                .shrink(),
        )
        .child(
            text(label.to_string())
                .ml(9.0)
                .font(body(13.0, if active { 600.0 } else { 500.0 }))
                .color(if active { c(TEXT) } else { c(TEXT2) })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if chevron {
        r = r.child(
            text("\u{203a}".to_string())
                .ml(8.0)
                .font(body(14.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
        );
    }
    r
}

fn sidebar_current_fixed(s: &State) -> El {
    // Bot data from the State, in today's order: the first three bots
    // as the tile row, the rest as two-line bot rows below it.
    let mut bot_data: Vec<(String, String, usize, usize, bool)> = Vec::new();
    for b in &s.bots {
        bot_data.push((
            prettify(&b.id),
            b.preview.clone(),
            b.accent,
            b.shape as usize,
            b.status == "running",
        ));
    }
    if bot_data.is_empty() {
        for (i, (id, preview)) in FIXED_FALLBACK_BOTS.iter().enumerate() {
            bot_data.push((
                prettify(id),
                preview.to_string(),
                i,
                match i {
                    1 => 1,
                    3 => 4,
                    _ => 0,
                },
                false,
            ));
        }
    }

    let user_name = if s.demo {
        "Armand Segall".to_string()
    } else {
        std::env::var("USER")
            .ok()
            .filter(|x| !x.is_empty())
            .unwrap_or_else(|| "wot user".into())
    };
    let mut initials: String = if s.demo {
        "AS".into()
    } else {
        user_name
            .split([' ', '_', '-'])
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase()
    };
    if initials.is_empty() {
        initials = "W".into();
    }
    // SB8: connected = quiet dot + "Connected" under the name; daemon-down
    // drops the subtitle entirely (the banner above the footer carries it).
    let offline = !s.connected;
    let mut user_text = col()
        .key("fixed-user-text")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .ml(10.0)
        .child(
            text(user_name)
                .font(body(13.5, 500.0))
                .color(c(TEXT))
                .truncate(),
        );
    if !offline {
        user_text = user_text.child(
            row()
                .key("fixed-user-conn")
                .mt(2.0)
                .center_y()
                .child(
                    el().key("fixed-user-conn-dot")
                        .size(7.0, 7.0)
                        .radius(3.5)
                        .fill(c(GREEN_OK))
                        .shrink(),
                )
                .child(
                    text("Connected".to_string())
                        .ml(6.0)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .shrink(),
                ),
        );
    }
    let user_row = row()
        .key("fixed-user-row")
        .w_full()
        .mt(6.0)
        .px(10.0)
        .center_y()
        .child(
            el().key("fixed-user-avatar")
                .size(32.0, 32.0)
                .radius(16.0)
                .fill(c(SURFACE2))
                .center()
                .shrink()
                .child(text(initials).font(body(13.0, 700.0)).color(c(TEXT2))),
        )
        .child(user_text)
        .child(
            // Reference bottom-row trailing raised action: neutral 28px button.
            el().key("fixed-user-menu")
                .role("button")
                .label("Account menu".to_string())
                .size(28.0, 28.0)
                .ml(8.0)
                .center()
                .radius(14.0)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|_st: &mut State| {})
                .shrink()
                .child(
                    text("\u{203a}".to_string())
                        .font(body(15.0, 400.0))
                        .color(c(TEXT2)),
                ),
        );
    // SB8 daemon-down banner: calm, pinned inside the solid footer just
    // below its top hairline, with a neutral Retry pill — never a subtitle.
    // Solid pinned block (SB1): hairline on its top edge, banner (when
    // offline) inside it below the hairline, then Settings + user rows.
    let mut footer = col()
        .key("fixed-footer")
        .w_full()
        .fill(c(SIDEBAR_BG))
        .shrink()
        .pb(6.0)
        .child(hairline("fixed-bottom-hairline".into()));
    if offline {
        footer = footer.child(
            row()
                .key("fixed-offline-banner")
                .w_full()
                .h(26.0)
                .mt(4.0)
                .mb(4.0)
                .px(10.0)
                .center_y()
                .child(
                    el().key("fixed-offline-dot")
                        .size(7.0, 7.0)
                        .radius(3.5)
                        .fill(c(AMBER))
                        .shrink(),
                )
                .child(
                    text("Daemon not reachable".to_string())
                        .ml(6.0)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT2))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    el().key("fixed-offline-retry")
                        .role("button")
                        .label("Retry connection".to_string())
                        .h(24.0)
                        .px(8.0)
                        .ml(6.0)
                        .center()
                        .radius(12.0)
                        .fill(c(SURFACE2))
                        .border(1.0, c(BORDER2))
                        .hover_fill(c(BUBBLE_BOT))
                        .press_scale(0.97)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|_st: &mut State| {})
                        .shrink()
                        .child(
                            text("Retry".to_string())
                                .font(body(13.0, 600.0))
                                .color(c(TEXT)),
                        ),
                ),
        );
    }
    footer = footer
        .child(
            fixed_nav_row(
                "fixed-settings".into(),
                "Settings",
                Page::Settings,
                s.page == Page::Settings,
                true,
            )
            .mt(6.0),
        )
        .child(user_row);

    // Scrolling middle: Wots, Chats, Library, Workspace.
    let mut middle = col()
        .key("fixed-scroll-inner")
        .w_full()
        .pt(0.0)
        .pb(16.0)
        .gap(2.0);
    // Words-only text button: today's "New wot" job, with no glyph — the
    // only plus in the shell is inside the New chat pill. Section rhythm
    // matches every other section (SB7): mt16/mb6, 13px/600 TEXT3 label.
    middle = middle.child(
        row()
            .key("fixed-wots-head")
            .w_full()
            .mt(16.0)
            .mb(6.0)
            .center_y()
            .child(
                text("Wots".to_string())
                    .font(body(13.0, 600.0))
                    .color(c(TEXT3))
                    .ml(10.0),
            )
            .child(el().key("fixed-wots-head-grow").grow(1.0))
            .child(
                el().key("fixed-new-wot")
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
                    .on_press(|st: &mut State| {
                        wot_admin::open_new(st);
                    })
                    .child(
                        text("New wot".to_string())
                            .font(body(13.0, 500.0))
                            .color(c(TEXT2)),
                    ),
            ),
    );
    if !bot_data.is_empty() {
        let mut tiles = row().key("fixed-tiles").w_full().gap(8.0).mt(6.0);
        for (i, (name, _, accent, shape, _)) in bot_data.iter().take(3).enumerate() {
            tiles = tiles.child(fixed_tile(
                format!("fixed-tile-{i}"),
                name,
                *accent,
                *shape,
                i == 0,
                i,
            ));
        }
        middle = middle.child(tiles);
    }
    let mut bot_list = col().key("fixed-bot-list").w_full().mt(6.0).gap(2.0);
    for (i, (name, preview, accent, shape, running)) in bot_data.iter().skip(3).enumerate() {
        bot_list = bot_list.child(fixed_bot_row(
            i + 3,
            name,
            preview,
            *accent,
            *shape,
            *running,
        ));
    }
    middle = middle.child(bot_list);
    middle = middle.child(fixed_section_label("fixed-chats-label".into(), "Chats"));
    for (i, title) in FIXED_CHAT_TITLES.iter().enumerate() {
        middle = middle.child(fixed_chat_row(
            i,
            title,
            FIXED_CHAT_TAGS[i % FIXED_CHAT_TAGS.len()],
            i == 0,
        ));
    }
    middle = middle.child(fixed_section_label("fixed-library-label".into(), "Library"));
    middle = middle.child(fixed_nav_row(
        "fixed-nav-memory".into(),
        "Memory",
        Page::Memory,
        s.page == Page::Memory,
        false,
    ));
    middle = middle.child(fixed_nav_row(
        "fixed-nav-skills".into(),
        "Skills",
        Page::Skills,
        s.page == Page::Skills,
        false,
    ));
    middle = middle.child(fixed_nav_row(
        "fixed-nav-mcp".into(),
        "MCP servers",
        Page::Mcp,
        s.page == Page::Mcp,
        false,
    ));
    middle = middle.child(fixed_section_label(
        "fixed-workspace-label".into(),
        "Workspace",
    ));
    middle = middle.child(fixed_nav_row(
        "fixed-nav-jobs".into(),
        "Jobs",
        Page::Jobs,
        s.page == Page::Jobs,
        false,
    ));
    middle = middle.child(fixed_nav_row(
        "fixed-nav-secrets".into(),
        "Secrets",
        Page::Secrets,
        s.page == Page::Secrets,
        false,
    ));

    col()
        .key("sidebar-fixed")
        .w(260.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .pt(12.0)
        .px(14.0)
        .pb(0.0)
        // Fixed top block (SB2): traffic-light space totalling ~52px at the
        // left top (pt12 + 40 spacer, as in the current app), then the one
        // neutral raised pill + search circle. The pill's plus is the only
        // plus glyph in the scene.
        .child(el().key("fixed-traffic-space").h(40.0).w_full())
        .child(
            row()
                .key("fixed-top-row")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    el().key("fixed-new-chat")
                        .role("button")
                        .label("New chat".to_string())
                        .grow(1.0)
                        .h(36.0)
                        .center()
                        .radius(18.0)
                        // Neutral raised inverse pill (identity §3.6/SB3):
                        // TEXT fill, APP_BG glyph+label, 8px glyph gap.
                        .fill(c(TEXT))
                        .press_scale(0.97)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|st: &mut State| new_chat(st))
                        .child(
                            text(PLUS.to_string())
                                .font(body(16.0, 600.0))
                                .color(c(APP_BG)),
                        )
                        .child(
                            text("New chat".to_string())
                                .ml(8.0)
                                .font(body(13.5, 600.0))
                                .color(c(APP_BG)),
                        ),
                )
                .child(fixed_search_btn("fixed-search-btn")),
        )
        // Scrolling middle: the only grow child, hard-clipped at its box
        // edge (min_h(0), no fade) — content can never bleed past it.
        .child(fixed_scroll_middle("fixed-scroll".into(), middle))
        // Pinned bottom block: solid fill painted after the scroller, so
        // no half row can ever show behind its hairline (SB1). Never scrolls.
        .child(footer)
}

/// Chat header with no pills: the wot's blob avatar, name + status, and
/// the single trailing overflow button. Used closed (main frame) and with
/// the menu open (strip frame) so both frames read as the same header.
fn fixed_header(s: &State, prefix: &str, height: f32) -> El {
    let bot_id = s.display_bot();
    let bot_name = prettify(&bot_id);
    let status = s
        .cur()
        .map(|x| x.status.clone())
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| "idle".into());
    let status_word = match status.chars().next() {
        Some(f) => f.to_uppercase().collect::<String>() + status.get(1..).unwrap_or(""),
        None => status.clone(),
    };
    // SB10: the header leads with this wot's real blob avatar (its own
    // ACCENTS[bot.accent] gradient), not a neutral dot.
    let head_avatar = match s.bots.iter().find(|b| b.id == bot_id) {
        Some(bot) => avatar(bot, 28.0, 0, status == "running"),
        None => el()
            .key(format!("{prefix}-chat-avatar-fallback"))
            .size(28.0, 28.0)
            .radius(14.0)
            .fill(c(SURFACE2))
            .shrink(),
    };
    row()
        .key(format!("{prefix}-chat-header"))
        .w_full()
        .h(height)
        .px(24.0)
        .gap(10.0)
        .center_y()
        .child(head_avatar)
        .child(
            col()
                .key(format!("{prefix}-chat-head-text"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(bot_name)
                        .font(body(14.0, 600.0))
                        .color(c(TEXT))
                        .truncate(),
                )
                .child(
                    text(format!("{status_word} · @{bot_id}"))
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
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
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .shrink()
                .child(
                    text("\u{2026}".to_string())
                        .font(body(15.0, 600.0))
                        .color(c(TEXT2)),
                ),
        )
}

/// Main frame chat pane: header closed ("…" only, no menu, no pills)
/// and a composer whose only trailing control is the send slot.
fn fixed_chat_pane(s: &State) -> El {
    let bot_name = prettify(&s.display_bot());
    col()
        .key("fixed-chat-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(c(APP_BG))
        .child(fixed_header(s, "fixed", 56.0))
        .child(hairline("fixed-chat-hairline".into()))
        .child(
            col()
                .key("fixed-chat-body")
                .w_full()
                .grow(1.0)
                .shrink()
                .px(24.0)
                .pt(24.0)
                .child(
                    text(format!("Chat with {bot_name}"))
                        .font(body(15.0, 500.0))
                        .color(c(TEXT3))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        )
        .child(
            row()
                .key("fixed-composer-row")
                .w_full()
                .px(24.0)
                .pt(8.0)
                .pb(18.0)
                .child(
                    el().key("fixed-composer")
                        .w_full()
                        .h(44.0)
                        .px(16.0)
                        .center_y()
                        .radius(22.0)
                        .fill(c(SURFACE))
                        .border(1.0, c(BORDER2))
                        .child(
                            text(format!("Message {bot_name}\u{2026}"))
                                .font(body(13.5, 400.0))
                                .color(c(TEXT3))
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            el().key("fixed-composer-send")
                                .role("button")
                                .label("Send".to_string())
                                .size(32.0, 32.0)
                                .ml(8.0)
                                .center()
                                .radius(16.0)
                                .fill(c(SURFACE2))
                                .border(1.0, c(BORDER2))
                                .hover_fill(c(BUBBLE_BOT))
                                .press_scale(0.97)
                                .token_press_motion(motion::INSTANT, motion::SNAP)
                                .motion(motion::SNAP)
                                .shrink()
                                .child(
                                    text("\u{2191}".to_string())
                                        .font(body(15.0, 600.0))
                                        .color(c(TEXT2)),
                                ),
                        ),
                ),
        )
}

/// Second smaller frame strip: the same header with the overflow menu
/// open, listing where the old header pills went.
fn fixed_open_strip(s: &State) -> El {
    // SB6 account-menu anatomy at small scale: w220 rounded card, glyph +
    // label rows, hairline between items, anchored right under the `…`
    // button (8px below the header row, right edge aligned to it).
    let items: [(&str, &str, Option<Page>); 4] = [
        ("Memory", "\u{2630}", Some(Page::Memory)),
        ("Skills", "\u{2726}", Some(Page::Skills)),
        ("MCP servers", "\u{2b22}", Some(Page::Mcp)),
        ("Persona", "\u{25ce}", None),
    ];
    let mut menu = col()
        .key("fixed-open-menu")
        .w(220.0)
        .px(6.0)
        .py(6.0)
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2));
    for (i, (label, glyph, page)) in items.iter().enumerate() {
        if i > 0 {
            menu = menu.child(hairline(format!("fixed-open-menu-div-{i}")));
        }
        menu = menu.child(fixed_menu_item("fixed-open", label, glyph, *page));
    }
    col()
        .key("fixed-open-strip")
        .w_full()
        .fill(c(APP_BG))
        .child(hairline("fixed-strip-hairline".into()))
        .child(fixed_header(s, "fixed-open", 44.0))
        .child(
            row()
                .key("fixed-open-menu-row")
                .w_full()
                .px(24.0)
                .mt(6.0)
                .pb(8.0)
                .justify_end()
                .child(menu),
        )
}

/// Branch 1 scene: main window frame (sidebar fixed in place, header
/// menu closed) with the open-menu strip frame below it, so one snap
/// proves both header states at once.
fn current_sidebar_scene(s: &State) -> El {
    col()
        .key("variant-sidebar-fixed")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(
            row()
                .key("fixed-main-frame")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .child(sidebar_current_fixed(s))
                .child(el().key("fixed-divider").w(1.0).h_full().fill(c(BORDER)))
                .child(fixed_chat_pane(s)),
        )
        .child(fixed_open_strip(s))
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
    if which == 1 {
        return current_sidebar_scene(s);
    }
    let prefix = "b";
    row()
        .key(format!("variant-sidebar-{prefix}"))
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(sidebar_b(s))
        .child(chat_pane(s, prefix))
}
