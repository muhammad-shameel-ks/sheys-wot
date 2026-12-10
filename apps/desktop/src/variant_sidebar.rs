//! Variant-sidebar designer file: scenes `variant-sidebar-a|b`
//! (`which` = 1|2). Owns the whole root element for those scenes.
//!
//! Round 7, `which == 1` "Current sidebar, fixed": round-6 look with
//! SB26–SB28 fixed (SB24 always-compact icon row per OQ3, SB15–SB25
//! kept as-is). Layout is three zones: fixed
//! top (New chat pill + search), the sole scrolling middle (Wots rows +
//! Chats, `grow` + `shrink` + `min_h(0)`, `ScrollSpec`, stick_bottom
//! false, no edge fade, 32 generated chat rows, hard clip at its own
//! box), then the pinned bottom block painted after the scroller
//! (line-2 hairline, one compact Library/Workspace icon row, raised
//! daemon banner box when down, Settings row, user row). SB24
//! mechanism: `State` carries no window height and Rune flex cannot
//! branch on container height, so the pinned zone always ships the
//! compact icon row (54px with 13px labels under the icons, SB29)
//! directly
//! above the banner — the roster wins the space at short heights;
//! full labelled Library/Workspace rows restore in build once a height
//! query exists (build debt, see footer builder). The empty-state bot
//! is a centred floating hero: 56px avatar on a repeating translate-y
//! float over `avatar()`'s breathe/blink, name + guide static below it
//! (SB21). Dead presses are wired to scene-State toggles in `expanded`
//! (bot/chat selection, chat delete + Undo, header `…` menu, daemon
//! Retry, Persona, user menu; SB22). Exactly one plus in the whole
//! scene: drawn bars inside the neutral raised "New chat" pill.
//! Every nav/menu icon is a drawn-shape construction in a fixed 16x16
//! slot (`fixed_icon`, SB14) — no text glyphs, no dot bullets. A
//! compact bordered specimen box (menu closed/open bars + a search-open
//! row + a connected-banner line, SB26; overflow buttons de-roled,
//! SB25) sits at the bottom of the chat pane below the composer,
//! hugging its content at 360px wide (SB28), so it no longer steals
//! sidebar height or clips roster rows (SB15) and has no void.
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

/// SB21 hero float: a gentle repeating translate-y bob (±4px, 2.4s),
/// copying the main.rs blink-sequence pattern (easing into each extreme
/// so the turnarounds decelerate instead of snapping). Applied to the
/// avatar wrapper only — the name/guide below stay static and readable.
static FIXED_FLOAT_BEATS: [Beat; 3] = [
    Beat::new(0.0).translate(0.0, -4.0),
    Beat::new(1.2).translate(0.0, 4.0).easing(Easing::EASE_OUT),
    Beat::new(2.4).translate(0.0, -4.0).easing(Easing::EASE_OUT),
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

/// SB24 compact Library/Workspace icon row: one horizontal row of five
/// equal cells (Memory/Skills/MCP/Jobs/Secrets), each a drawn 16px icon
/// with its full name as a 13px label centred under it (SB29: reading
/// text never below 13px), pinned directly above the daemon banner.
/// Total height mt2 + h52 = 54px (round-5 labelled block was ~228px;
/// the 8px cell growth is offset by mt4→2 here and banner mt4→2 /
/// py8→6 in the footer, so the 800px viewport bottom stays at y625,
/// in the 2px gap below chat row 4 — clean clip, SB24).
/// Fit at 13px in the 260px sidebar: inner 232 − row px2×2 − gaps 2×4
/// = 220 / 5 = 44px per cell, so "Secrets" (widest label) fits whole
/// with no overflow. `State` carries no window height, so this compact
/// form ships at every height in the variant; the ≥1100px full labelled
/// rows are build debt pending a height query. Destination name is
/// "MCP" here and in the `…` menu alike — one term per destination,
/// everywhere (SB30). Active page: icon + label `TEXT`, else `TEXT3`.
fn fixed_icon_row(s: &State) -> El {
    let items: [(&str, FixedIcon, Page); 5] = [
        ("Memory", FixedIcon::Memory, Page::Memory),
        ("Skills", FixedIcon::Skills, Page::Skills),
        ("MCP", FixedIcon::Mcp, Page::Mcp),
        ("Jobs", FixedIcon::Jobs, Page::Jobs),
        ("Secrets", FixedIcon::Secrets, Page::Secrets),
    ];
    let mut r = row()
        .key("fixed-icon-row")
        .w_full()
        .mt(2.0)
        .px(2.0)
        .gap(2.0);
    for &(label, icon, page) in items.iter() {
        let active = s.page == page;
        let colour = if active { TEXT } else { TEXT3 };
        r = r.child(
            el().key(format!("fixed-icon-cell-{label}"))
                .role("button")
                .label(label.to_string())
                .grow(1.0)
                // h52 (SB29: taller than the round-6 h44 tune so the
                // 16px icon + 13px label breathe; the taller pinned
                // footer shrinks the scroll viewport by the same 8px,
                // and the margins below are retuned so the 800px
                // viewport bottom still lands on a chat-row boundary
                // — last row fully visible or fully hidden (SB24)).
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
                        .key(format!("fixed-icon-cell-inner-{label}"))
                        .child(
                            row()
                                .key(format!("fixed-icon-cell-icon-{label}"))
                                .center()
                                .child(fixed_icon(icon, &format!("fixed-icon-{label}"), colour)),
                        )
                        .child(
                            row()
                                .key(format!("fixed-icon-cell-label-{label}"))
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

/// SB14 drawn-shape icon family: every icon is `el()` shapes (bars,
/// rings, rotated rects) in a fixed 16x16 slot, one colour per icon,
/// `TEXT3` at rest / `TEXT` when its row is selected. No text glyphs.
#[derive(Clone, Copy)]
enum FixedIcon {
    Memory,
    Skills,
    Mcp,
    Jobs,
    Secrets,
    Settings,
    Persona,
    Search,
    Plus,
    Overflow,
    Chevron,
    ArrowUp,
}

#[allow(clippy::too_many_arguments)]
fn fi_bar(key: &str, x: f32, y: f32, w: f32, h: f32, r: f32, angle: f32, colour: &str) -> El {
    el().key(key.to_string())
        .absolute(x, y)
        .size(w, h)
        .radius(r)
        .fill(c(colour))
        .rotate(angle)
}

fn fi_ring(key: &str, x: f32, y: f32, size: f32, colour: &str) -> El {
    el().key(key.to_string())
        .absolute(x, y)
        .size(size, size)
        .radius(size / 2.0)
        .border(2.0, c(colour))
}

fn fixed_icon(kind: FixedIcon, key: &str, colour: &str) -> El {
    let mut s = el().key(key.to_string()).size(16.0, 16.0).shrink();
    match kind {
        // Memory (SB23/SB27): layered sheets, NOT menu lines — a top
        // diamond sheet (4 diagonal edges) over two wider nested V
        // sheets below, so the silhouette is stacked diamonds, never
        // three horizontal bars. Edge slope ±26.6° (dx6/dy3), stroke 2.0,
        // edges run 0.4 long so the corners close at 100% (the v1 crop
        // showed notched corners at stroke 1.9 / exact edge length).
        FixedIcon::Memory => {
            let a = 0.46365_f32; // atan(3/6)
            // Top diamond sheet: T(8,1.2) R(14,4.2) B(8,7.2) L(2,4.2).
            s = s
                .child(fi_bar(
                    &format!("{key}-t1"),
                    7.45,
                    1.7,
                    7.1,
                    2.0,
                    1.0,
                    a,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-t2"),
                    7.45,
                    4.7,
                    7.1,
                    2.0,
                    1.0,
                    -a,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-t3"),
                    1.45,
                    4.7,
                    7.1,
                    2.0,
                    1.0,
                    a,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-t4"),
                    1.45,
                    1.7,
                    7.1,
                    2.0,
                    1.0,
                    -a,
                    colour,
                ));
            // Middle sheet: wider V, L(1.6,8.2) C(8,11.2) R(14.4,8.2).
            s = s
                .child(fi_bar(
                    &format!("{key}-m1"),
                    1.15,
                    8.7,
                    7.3,
                    2.0,
                    1.0,
                    a,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-m2"),
                    7.55,
                    8.7,
                    7.3,
                    2.0,
                    1.0,
                    -a,
                    colour,
                ));
            // Bottom sheet: widest V, L(1.6,11.6) C(8,14.6) R(14.4,11.6).
            s = s
                .child(fi_bar(
                    &format!("{key}-b1"),
                    1.15,
                    12.1,
                    7.3,
                    2.0,
                    1.0,
                    a,
                    colour,
                ))
                .child(fi_bar(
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
        // Skills: star badge — upright square over a 45°-rotated square,
        // squares large + corners sharp enough that the 8 points read.
        FixedIcon::Skills => {
            s = s
                .child(fi_bar(
                    &format!("{key}-dia"),
                    2.5,
                    2.5,
                    11.0,
                    11.0,
                    0.6,
                    std::f32::consts::FRAC_PI_4,
                    colour,
                ))
                .child(fi_bar(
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
        FixedIcon::Mcp => {
            s = s
                .child(fi_bar(
                    &format!("{key}-p1"),
                    4.0,
                    1.0,
                    2.0,
                    4.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-p2"),
                    10.0,
                    1.0,
                    2.0,
                    4.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-body"),
                    2.0,
                    5.0,
                    12.0,
                    7.0,
                    2.0,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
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
        // Jobs & Runs: clock — ring, hands up + right from the centre.
        FixedIcon::Jobs => {
            s = s
                .child(fi_ring(&format!("{key}-ring"), 1.5, 1.5, 13.0, colour))
                .child(fi_bar(
                    &format!("{key}-hup"),
                    7.0,
                    3.0,
                    2.0,
                    5.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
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
        // Secrets: key — ring bow, shaft, one tooth down at the end.
        FixedIcon::Secrets => {
            s = s
                .child(fi_ring(&format!("{key}-bow"), 1.0, 4.5, 7.0, colour))
                .child(fi_bar(
                    &format!("{key}-shaft"),
                    7.0,
                    7.0,
                    8.0,
                    2.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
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
        // Settings: gear — a solid disc with eight short, chunky teeth
        // protruding past its edge (long thin teeth read as an asterisk).
        FixedIcon::Settings => {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                let cx = 8.0 + 5.25 * a.sin();
                let cy = 8.0 - 5.25 * a.cos();
                s = s.child(fi_bar(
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
            s = s.child(fi_bar(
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
        // Persona (menu): head circle + shoulders bar.
        FixedIcon::Persona => {
            s = s
                .child(fi_bar(
                    &format!("{key}-head"),
                    5.0,
                    1.0,
                    6.0,
                    6.0,
                    3.0,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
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
        // Search: magnifier — ring + diagonal handle at bottom-right.
        FixedIcon::Search => {
            s = s
                .child(fi_ring(&format!("{key}-lens"), 1.0, 1.0, 9.0, colour))
                .child(fi_bar(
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
        // New chat plus: two centred bars (the scene's only plus).
        FixedIcon::Plus => {
            s = s
                .child(fi_bar(
                    &format!("{key}-h"),
                    2.0,
                    7.0,
                    12.0,
                    2.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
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
        // Overflow: three dots in a row.
        FixedIcon::Overflow => {
            s = s
                .child(fi_bar(
                    &format!("{key}-d1"),
                    2.5,
                    6.5,
                    3.0,
                    3.0,
                    1.5,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-d2"),
                    6.5,
                    6.5,
                    3.0,
                    3.0,
                    1.5,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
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
        // Chevron right: two bars rotated ±45° meeting at a point.
        FixedIcon::Chevron => {
            s = s
                .child(fi_bar(
                    &format!("{key}-up"),
                    4.5,
                    2.0,
                    2.0,
                    7.0,
                    1.0,
                    -std::f32::consts::FRAC_PI_4,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-lo"),
                    4.5,
                    7.0,
                    2.0,
                    7.0,
                    1.0,
                    std::f32::consts::FRAC_PI_4,
                    colour,
                ));
        }
        // Composer send arrow: stem + two head bars meeting at the top.
        FixedIcon::ArrowUp => {
            s = s
                .child(fi_bar(
                    &format!("{key}-stem"),
                    7.0,
                    5.0,
                    2.0,
                    9.0,
                    1.0,
                    0.0,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-hl"),
                    4.5,
                    2.5,
                    2.0,
                    6.0,
                    1.0,
                    std::f32::consts::FRAC_PI_4,
                    colour,
                ))
                .child(fi_bar(
                    &format!("{key}-hr"),
                    9.5,
                    2.5,
                    2.0,
                    6.0,
                    1.0,
                    -std::f32::consts::FRAC_PI_4,
                    colour,
                ));
        }
    }
    s
}

/// Chat-row delete ×: two 10x2 bars rotated ±45° in a 24px slot (SB14).
fn fixed_delete_icon(key: &str, colour: &str) -> El {
    el().key(key.to_string())
        .size(24.0, 24.0)
        .shrink()
        .child(fi_bar(
            &format!("{key}-a"),
            7.0,
            11.0,
            10.0,
            2.0,
            1.0,
            std::f32::consts::FRAC_PI_4,
            colour,
        ))
        .child(fi_bar(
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

/// Branch-1 overflow-menu item (SB6, account-menu anatomy): a fixed
/// 16px drawn-icon slot + 13px label (8px gap), hover raised one step,
/// press 0.97. Rows are separated by hairlines in the card.
fn fixed_menu_item(prefix: &str, label: &str, icon: FixedIcon, page: Option<Page>) -> El {
    let key = format!("{prefix}-overflow-{label}");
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
        .child(fixed_icon(
            icon,
            &format!("{prefix}-menu-icon-{label}"),
            TEXT3,
        ))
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

/// Persona menu item (SB22): press toggles its inspected state — the row
/// fills raised, label/icon go `TEXT`, and the trailing On/Off word flips.
fn fixed_persona_item(prefix: &str, on: bool) -> El {
    let toggle = "fixed-persona-on".to_string();
    let mut item = el()
        .key(format!("{prefix}-overflow-Persona"))
        .role("button")
        .label("Persona".to_string())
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
            if !st.expanded.remove(&toggle) {
                st.expanded.insert(toggle.clone());
            }
        })
        .child(fixed_icon(
            FixedIcon::Persona,
            &format!("{prefix}-menu-icon-Persona"),
            if on { TEXT } else { TEXT3 },
        ))
        .child(
            text("Persona".to_string())
                .ml(8.0)
                .font(body(13.0, if on { 600.0 } else { 500.0 }))
                .color(if on { c(TEXT) } else { c(TEXT2) })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(if on {
                "On".to_string()
            } else {
                "Off".to_string()
            })
            .ml(8.0)
            .font(body(13.0, 400.0))
            .color(c(TEXT3))
            .shrink(),
        );
    if on {
        item = item.fill(c(BUBBLE_BOT));
    }
    item
}

/// Branch-1 overflow menu card (SB6/SB17/SB22): w220 raised card, drawn
/// icon + label rows separated by hairlines, POP entrance
/// (`.transition(enter_snap())` + `.motion(POP)`) keyed by the header
/// `…` toggle in `expanded`. Shared by the main pane and the specimen.
fn fixed_overflow_menu(prefix: &str, s: &State) -> El {
    let items: [(&str, FixedIcon, Option<Page>); 3] = [
        ("Memory", FixedIcon::Memory, Some(Page::Memory)),
        ("Skills", FixedIcon::Skills, Some(Page::Skills)),
        ("MCP", FixedIcon::Mcp, Some(Page::Mcp)),
    ];
    let mut menu = col()
        .key(format!("{prefix}-menu"))
        .w(220.0)
        .px(6.0)
        .py(6.0)
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .motion(motion::POP);
    for (i, (label, icon, page)) in items.iter().enumerate() {
        if i > 0 {
            menu = menu.child(hairline(format!("{prefix}-menu-div-{i}")));
        }
        menu = menu.child(fixed_menu_item(prefix, label, *icon, *page));
    }
    menu = menu
        .child(hairline(format!("{prefix}-menu-div-3")))
        .child(fixed_persona_item(
            prefix,
            s.expanded.contains("fixed-persona-on"),
        ));
    menu
}

/// Branch-1 search button (SB2/SB14): a drawn magnifier (16px slot) in a
/// 36px neutral circle (`SURFACE2` fill, `BORDER2` hairline) beside the
/// pill — no plus here.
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
        .child(fixed_icon(FixedIcon::Search, "fixed-search-icon", TEXT2))
}

/// Uniform wot row (SB11/SB17/SB22): every bot is the same h44 row with
/// the real `avatar()` face at 28px (breathing/blink loops from main.rs,
/// its own ACCENTS entry exactly as stored), name + one-line preview +
/// status dot. Selected = neutral `SURFACE2` fill only — colour stays in
/// the face. Press moves the selection (one `fixed-sel-bot-*` key in
/// `expanded`; the fill tweens via the row's `.motion(SNAP)`).
fn fixed_bot_row(idx: usize, bot: &Bot, selected: bool) -> El {
    let name = prettify(&bot.id);
    let running = bot.status == "running";
    let mut r = el()
        .key(format!("fixed-bot-row-{idx}"))
        .role("button")
        .label(name.clone())
        .w_full()
        .h(44.0)
        .px(10.0)
        .radius(10.0)
        .center_y()
        .hover_fill(c(SURFACE))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| {
            for i in 0..24 {
                st.expanded.remove(&format!("fixed-sel-bot-{i}"));
            }
            st.expanded.insert(format!("fixed-sel-bot-{idx}"));
        });
    if selected {
        r = r.fill(c(SURFACE2));
    }
    r.child(avatar(bot, 28.0, idx, running))
        .child(
            col()
                .key(format!("fixed-bot-text-{idx}"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .ml(10.0)
                .child(text(name).font(body(14.0, 600.0)).color(c(TEXT)).truncate())
                .child(
                    text(bot.preview.clone())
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
                    c(ACCENTS[bot.accent % ACCENTS.len()].0)
                } else {
                    c(BORDER3)
                })
                .ml(8.0)
                .shrink(),
        )
}

/// Today's chat row (SB16/SB22): status dot, title (`min_w(0)`, truncates
/// last), @bot tag pinned right. Press moves the chat selection (one
/// `fixed-sel-chat-*` key; fill tweens via `.motion(SNAP)`).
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
        .on_press(move |st: &mut State| {
            for i in 0..32 {
                st.expanded.remove(&format!("fixed-sel-chat-{i}"));
            }
            st.expanded.insert(format!("fixed-sel-chat-{idx}"));
        });
    if selected {
        // SB16: the tag pins right before the out-of-flow delete slot
        // (24px at right:4 below, x204), so the row's right padding
        // grows to 28px (tag ends at the slot's left edge x204) — no
        // in-flow spacer element, and the title keeps every pixel of
        // flex width so it truncates last (≥12 chars before ellipsis).
        r = r.fill(c(SURFACE2)).pr(28.0);
    }
    // SB16: on the selected row the dot/title/tag gaps tighten 8->4 so
    // the title (600 weight, widest text on the row) still shows
    // ≥12 chars before truncating, ahead of the pinned tag.
    let inner_gap = if selected { 4.0 } else { 8.0 };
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
                .ml(inner_gap)
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(if selected { c(TEXT) } else { c(TEXT2) })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(tag.to_string())
                .ml(inner_gap)
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
        );
    if selected {
        // SB16/SB22: delete is entirely out of flow — a 24px slot absolute
        // at the row's right edge (right:4 on the 232px row -> x=204;
        // shown here on the selected/focused row, hover/focus reveals it
        // in the real app). No spacer: the tag above pins right before
        // it via the row's pr32, so the title truncates last. Press
        // marks the row deleted (Undo strip replaces it in the list).
        let del_toggle = format!("fixed-chat-deleted-{idx}");
        r = r.child(
            el().key(format!("fixed-chat-delete-{idx}"))
                .role("button")
                .label("Delete chat".to_string())
                .absolute(204.0, 5.0)
                .size(24.0, 24.0)
                .center()
                .radius(12.0)
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    st.expanded.insert(del_toggle.clone());
                })
                .shrink()
                .child(fixed_delete_icon(
                    &format!("fixed-chat-delete-icon-{idx}"),
                    TEXT3,
                )),
        );
    }
    r
}

/// Nav row (SB14): a drawn-shape icon in a fixed 16px slot (`TEXT3` at
/// rest, `TEXT` when active), 8px gap to the label, neutral selected
/// surface. `chevron` adds a drawn trailing chevron (Settings, SB5/SB8).
fn fixed_nav_row(
    key: String,
    label: &str,
    icon: FixedIcon,
    page: Page,
    active: bool,
    chevron: bool,
) -> El {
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
        .child(fixed_icon(
            icon,
            &format!("fixed-nav-icon-{label}"),
            if active { TEXT } else { TEXT3 },
        ))
        .child(
            text(label.to_string())
                .ml(8.0)
                .font(body(13.0, if active { 600.0 } else { 500.0 }))
                .color(if active { c(TEXT) } else { c(TEXT2) })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if chevron {
        r = r.child(fixed_icon(
            FixedIcon::Chevron,
            &format!("fixed-nav-chevron-{label}"),
            TEXT3,
        ));
    }
    r
}

fn sidebar_current_fixed(s: &State) -> El {
    // Bot data from the State, in today's order. SB11: no tile row —
    // every bot is one uniform h44 row (see `fixed_bot_row`).
    let mut bot_data: Vec<Bot> = s.bots.clone();
    if bot_data.is_empty() {
        for (id, preview) in FIXED_FALLBACK_BOTS.iter() {
            let (accent, shape) = appearance(id);
            bot_data.push(Bot {
                id: (*id).to_string(),
                preview: (*preview).to_string(),
                status: "idle".to_string(),
                is_default: *id == "launch-bot",
                accent,
                shape,
                agents_md: String::new(),
            });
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
    // SB8/SB22: connected = quiet dot + "Connected" under the name;
    // daemon-down drops the subtitle entirely (the banner in the pinned
    // footer carries it). Retry (below) flips the banner to its
    // connected state, which also restores the subtitle.
    let offline = !s.connected;
    let retry_ok = s.expanded.contains("fixed-daemon-retry-ok");
    let down = offline && !retry_ok;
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
    if !down {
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
    // SB22: the trailing account-menu chevron toggles its open state
    // (raised fill + stronger border + bright icon when on).
    let user_menu_open = s.expanded.contains("fixed-user-menu-open");
    let user_menu_toggle = "fixed-user-menu-open".to_string();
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
                .fill(if user_menu_open {
                    c(BUBBLE_BOT)
                } else {
                    c(SURFACE2)
                })
                .border(
                    1.0,
                    if user_menu_open {
                        c(BORDER3)
                    } else {
                        c(BORDER2)
                    },
                )
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    if !st.expanded.remove(&user_menu_toggle) {
                        st.expanded.insert(user_menu_toggle.clone());
                    }
                })
                .shrink()
                .child(fixed_icon(
                    FixedIcon::Chevron,
                    "fixed-user-chevron",
                    if user_menu_open { TEXT } else { TEXT2 },
                )),
        );
    // SB20/SB12 pinned bottom block (solid fill, painted after the
    // scroller, so it never scrolls and nothing bleeds behind it): line-2
    // hairline, then the SB24 compact Library/Workspace icon row (54px,
    // directly above the banner so primary nav can never sit below an
    // unbounded chat list, and the roster keeps the space at short
    // heights) — then the raised banner box (`SURFACE2` fill, `BORDER2`
    // border, py8; `.transition(enter_rise())` on appear, SB17), then
    // Settings and the user row.
    let mut footer = col()
        .key("fixed-footer")
        .w_full()
        .fill(c(SIDEBAR_BG))
        .shrink()
        .pb(6.0)
        .child(
            el().key("fixed-bottom-hairline")
                .w_full()
                .h(1.0)
                .fill(c(BORDER2)),
        )
        .child(fixed_icon_row(s));
    if offline && retry_ok {
        // SB22: Retry succeeded — same banner anatomy, connected state.
        footer = footer.child(
            row()
                .key("fixed-connected-banner")
                .w_full()
                // SB29 retune: mt4→2 + py8→6 (with icon-row mt4→2)
                // offsets the +8px icon-cell growth so the 800px
                // scroll viewport bottom stays on the chat-row gap.
                .mt(2.0)
                .mb(2.0)
                .px(10.0)
                .py(6.0)
                .radius(10.0)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .center_y()
                .transition(enter_rise())
                .motion(motion::SNAP)
                .child(
                    el().key("fixed-connected-dot")
                        .size(7.0, 7.0)
                        .radius(3.5)
                        .fill(c(GREEN_OK))
                        .shrink(),
                )
                .child(
                    text("Daemon connected".to_string())
                        .ml(6.0)
                        .font(body(13.0, 400.0))
                        .color(c(TEXT2))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        );
    } else if offline {
        let retry_toggle = "fixed-daemon-retry-ok".to_string();
        footer = footer.child(
            row()
                .key("fixed-offline-banner")
                .w_full()
                // SB29 retune: mt4→2 + py8→6 (see connected banner).
                .mt(2.0)
                .mb(2.0)
                .px(10.0)
                .py(6.0)
                .radius(10.0)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .center_y()
                .transition(enter_rise())
                .motion(motion::SNAP)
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
                        .on_press(move |st: &mut State| {
                            st.expanded.insert(retry_toggle.clone());
                        })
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
                FixedIcon::Settings,
                Page::Settings,
                s.page == Page::Settings,
                true,
            )
            .mt(if offline { 2.0 } else { 8.0 }),
        )
        .child(user_row);

    // Scrolling middle (SB20): Wots + Chats only — the sole scroll zone.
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
    // SB11/SB22: no tile row — every bot is the same uniform h44 row.
    // Selection lives in `expanded` (`fixed-sel-bot-*`, default first row)
    // and moves on press, so the neutral fill can be seen to travel.
    let sel_bot = (0..bot_data.len()).find(|i| s.expanded.contains(&format!("fixed-sel-bot-{i}")));
    let mut bot_list = col().key("fixed-bot-list").w_full().mt(6.0).gap(2.0);
    for (i, bot) in bot_data.iter().enumerate() {
        let selected = sel_bot.map_or(i == 0, |sel| sel == i);
        bot_list = bot_list.child(fixed_bot_row(i, bot, selected));
    }
    middle = middle.child(bot_list);
    middle = middle.child(fixed_section_label("fixed-chats-label".into(), "Chats"));
    // SB22: chat selection likewise (`fixed-sel-chat-*`, default first);
    // a deleted chat (`fixed-chat-deleted-*`) is replaced in place by a
    // muted strip with Undo, which restores the row.
    let sel_chat =
        (0..FIXED_CHAT_TITLES.len()).find(|i| s.expanded.contains(&format!("fixed-sel-chat-{i}")));
    for (i, title) in FIXED_CHAT_TITLES.iter().enumerate() {
        if s.expanded.contains(&format!("fixed-chat-deleted-{i}")) {
            let undo_toggle = format!("fixed-chat-deleted-{i}");
            middle = middle.child(
                row()
                    .key(format!("fixed-chat-deleted-row-{i}"))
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
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        el().key(format!("fixed-chat-undo-{i}"))
                            .role("button")
                            .label("Undo delete chat".to_string())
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
                            .on_press(move |st: &mut State| {
                                st.expanded.remove(&undo_toggle);
                            })
                            .shrink()
                            .child(
                                text("Undo".to_string())
                                    .font(body(13.0, 600.0))
                                    .color(c(TEXT)),
                            ),
                    ),
            );
        } else {
            let selected = sel_chat.map_or(i == 0, |sel| sel == i);
            middle = middle.child(fixed_chat_row(
                i,
                title,
                FIXED_CHAT_TAGS[i % FIXED_CHAT_TAGS.len()],
                selected,
            ));
        }
    }
    // Library + Workspace nav is pinned in the footer block (SB20),
    // built above — never inside this scroller.

    let mut root = col()
        .key("sidebar-fixed")
        .w(260.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .pt(12.0)
        .px(14.0)
        .pb(0.0)
        // Fixed top block (SB2/SB13): traffic-light space totalling 32px
        // at the left top (pt12 + 20 spacer), then the one neutral raised
        // pill + search circle. The pill's drawn plus bars are the only
        // plus in the scene.
        .child(el().key("fixed-traffic-space").h(20.0).w_full())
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
                        // TEXT fill, APP_BG drawn-plus+label, 8px gap.
                        .fill(c(TEXT))
                        .press_scale(0.97)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|st: &mut State| new_chat(st))
                        .child(fixed_icon(FixedIcon::Plus, "fixed-new-chat-plus", APP_BG))
                        .child(
                            text("New chat".to_string())
                                .ml(8.0)
                                .font(body(13.5, 600.0))
                                .color(c(APP_BG)),
                        ),
                )
                .child(fixed_search_btn("fixed-search-btn")),
        );
    // SB17: the search field the search button toggles — enters with
    // `enter_snap()` + `.motion(SNAP)` when open, in the fixed top zone
    // (the pinned footer below never moves; the scroller absorbs it).
    if s.search_open {
        let query = if s.search.text.is_empty() {
            "Search bots and chats".to_string()
        } else {
            s.search.text.clone()
        };
        root = root.child(
            row()
                .key("fixed-search-field-row")
                .w_full()
                .mt(8.0)
                .transition(enter_snap())
                .motion(motion::SNAP)
                .child(
                    el().key("fixed-search-field")
                        .w_full()
                        .h(36.0)
                        .px(12.0)
                        .center_y()
                        .radius(18.0)
                        .fill(c(SURFACE2))
                        .border(1.0, c(BORDER2))
                        .child(fixed_icon(
                            FixedIcon::Search,
                            "fixed-search-field-icon",
                            TEXT3,
                        ))
                        .child(
                            text(query)
                                .ml(8.0)
                                .font(body(13.0, 400.0))
                                .color(if s.search.text.is_empty() {
                                    c(TEXT3)
                                } else {
                                    c(TEXT)
                                })
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                ),
        );
    }
    // Scrolling middle: the only grow child, hard-clipped at its box
    // edge (min_h(0), no fade) — content can never bleed past it.
    // Pinned bottom block: solid fill painted after the scroller, so
    // no half row can ever show behind its hairline (SB1). Never scrolls.
    root.child(fixed_scroll_middle("fixed-scroll".into(), middle))
        .child(footer)
}

/// Chat header with no pills: the wot's blob avatar, name + status, and
/// the single trailing overflow button (drawn `…` bars, SB14) which
/// toggles the overflow menu in the main pane (SB22, `fixed-header-menu-open`).
/// Main frame only — the specimen box below uses compact bars instead.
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
    let menu_open = s.expanded.contains("fixed-header-menu-open");
    let menu_toggle = "fixed-header-menu-open".to_string();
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
                .fill(if menu_open { c(SURFACE2) } else { c(SURFACE) })
                .border(1.0, if menu_open { c(BORDER3) } else { c(BORDER2) })
                .hover_fill(c(SURFACE2))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    if !st.expanded.remove(&menu_toggle) {
                        st.expanded.insert(menu_toggle.clone());
                    }
                })
                .shrink()
                .child(fixed_icon(
                    FixedIcon::Overflow,
                    &format!("{prefix}-overflow-icon"),
                    if menu_open { TEXT } else { TEXT2 },
                )),
        )
}

/// Main frame chat pane: header with the wired `…` overflow (closed by
/// default), the centred floating empty bot (SB21), and a composer whose
/// only trailing control is the send slot.
fn fixed_chat_pane(s: &State) -> El {
    let bot_id = s.display_bot();
    let bot_name = prettify(&bot_id);
    // SB21: the hero face carries the header's running state (eyes widen
    // when running), at 56px, on a repeating ±4px float wrapper over
    // `avatar()`'s own breathe/blink loops.
    let running = s.cur().map(|x| x.status == "running").unwrap_or(false);
    let empty_face_raw = match s.bots.iter().find(|b| b.id == bot_id) {
        Some(bot) => avatar(bot, 56.0, 0, running),
        None => el()
            .key("fixed-empty-face-fallback")
            .size(56.0, 56.0)
            .radius(28.0)
            .fill(c(SURFACE2))
            .shrink(),
    };
    let empty_face = el()
        .key("fixed-empty-face-float")
        .size(56.0, 56.0)
        .center()
        .shrink()
        .sequence(Sequence::new(&FIXED_FLOAT_BEATS).repeating())
        .child(empty_face_raw);
    // Header `…` menu slot (SB22): the card sits 8px under the button,
    // right-aligned with it, POP-entering when toggled open.
    let menu_slot = if s.expanded.contains("fixed-header-menu-open") {
        row()
            .key("fixed-main-menu-row")
            .w_full()
            .px(24.0)
            .pt(8.0)
            .justify_end()
            .child(fixed_overflow_menu("fixed-main", s))
    } else {
        el().key("fixed-main-menu-slot").w_full().h(0.0)
    };
    col()
        .key("fixed-chat-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(c(APP_BG))
        .child(fixed_header(s, "fixed", 56.0))
        .child(hairline("fixed-chat-hairline".into()))
        .child(menu_slot)
        .child(
            col()
                .key("fixed-chat-body")
                .w_full()
                .grow(1.0)
                .shrink()
                .px(24.0)
                // SB21: the face+name+guide group is vertically centred
                // between hairline and composer (equal grow spacers).
                .child(el().key("fixed-empty-top-space").w_full().grow(1.0))
                .child(
                    col()
                        .key("fixed-empty-state")
                        .w_full()
                        .child(
                            row()
                                .key("fixed-empty-face-row")
                                .w_full()
                                .center()
                                .child(empty_face),
                        )
                        .child(
                            // Ground shadow: scales inversely to the float
                            // (smallest while the avatar is up), paced
                            // `.fps(30)` so it self-wakes in video captures.
                            row()
                                .key("fixed-empty-shadow-row")
                                .w_full()
                                .mt(2.0)
                                .center()
                                .child(
                                    el().key("fixed-empty-shadow")
                                        .size(40.0, 7.0)
                                        .radius(3.5)
                                        .fill(c(SURFACE2))
                                        .looping(LoopSpec::scale(2.4, 0.0, 0.84, 1.06).fps(30.0)),
                                ),
                        )
                        .child(
                            row()
                                .key("fixed-empty-name-row")
                                .w_full()
                                // 2 (shadow mt) + 7 (shadow) + 7 = mt16
                                // under the avatar, as spec'd (SB21).
                                .mt(7.0)
                                .center()
                                .child(
                                    text(bot_name.clone())
                                        .font(body(15.0, 600.0))
                                        .color(c(TEXT)),
                                ),
                        )
                        .child(
                            row()
                                .key("fixed-empty-guide-row")
                                .w_full()
                                .mt(4.0)
                                .center()
                                .child(
                                    text(format!("Message {bot_name} to start"))
                                        .font(body(13.0, 400.0))
                                        .color(c(TEXT3)),
                                ),
                        ),
                )
                .child(el().key("fixed-empty-bottom-space").w_full().grow(1.0)),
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
                            // SB18: the shared 36px send slot token (white
                            // TEXT fill when a draft is present, drawn
                            // arrow); this empty draft shows its disabled
                            // specimen — dimmed fill, muted arrow.
                            el().key("fixed-composer-send")
                                .role("button")
                                .label("Send".to_string())
                                .size(36.0, 36.0)
                                .ml(8.0)
                                .center()
                                .radius(18.0)
                                .fill(c(SURFACE2))
                                .border(1.0, c(BORDER2))
                                .hover_fill(c(BUBBLE_BOT))
                                .press_scale(0.97)
                                .token_press_motion(motion::INSTANT, motion::SNAP)
                                .motion(motion::SNAP)
                                .shrink()
                                .child(fixed_icon(
                                    FixedIcon::ArrowUp,
                                    "fixed-composer-send-icon",
                                    TEXT3,
                                )),
                        ),
                ),
        )
        // SB15: specimen box docked below the composer in the chat pane
        // (shrink-hug, bodies above absorb the height) — compact menu /
        // search-open states in frame without touching sidebar height.
        .child(fixed_specimen_box(s))
}

/// Compact single-line specimen header bar: small face, the wot's name
/// once, one trailing overflow button. `open` highlights the button so
/// the second bar reads as the pressed state behind the menu card.
fn fixed_specimen_bar(s: &State, prefix: &str, open: bool) -> El {
    let bot_id = s.display_bot();
    let bot_name = prettify(&bot_id);
    let status = s
        .cur()
        .map(|x| x.status.clone())
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| "idle".into());
    let face = match s.bots.iter().find(|b| b.id == bot_id) {
        Some(bot) => avatar(bot, 22.0, 0, status == "running"),
        None => el()
            .key(format!("{prefix}-face-fallback"))
            .size(22.0, 22.0)
            .radius(11.0)
            .fill(c(SURFACE2))
            .shrink(),
    };
    row()
        .key(format!("{prefix}-bar"))
        .w_full()
        .h(44.0)
        .px(16.0)
        .gap(10.0)
        .center_y()
        .child(face)
        .child(
            text(bot_name)
                .font(body(13.5, 600.0))
                .color(c(TEXT))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            // SB25: de-roled specimen furniture — no role, no press
            // handlers (the live header `…` in `fixed_header` is the
            // wired control; these bars only picture its two states).
            el().key(format!("{prefix}-overflow-btn"))
                .size(28.0, 28.0)
                .center()
                .radius(14.0)
                .fill(if open { c(SURFACE2) } else { c(SURFACE) })
                .border(1.0, c(if open { BORDER3 } else { BORDER2 }))
                .shrink()
                .child(fixed_icon(
                    FixedIcon::Overflow,
                    &format!("{prefix}-overflow-icon"),
                    TEXT2,
                )),
        )
}

/// Specimen box (SB15/SB26/SB28): ONE bordered, rounded box hugging
/// its content at a fixed 360px (SB28: ≈ menu 220 + bar/search content,
/// no full-width void beside the right-aligned menu) — a tiny muted
/// label (specimen furniture, not app chrome), then two compact header
/// bars stacked (closed, then open with the menu card 8px under its
/// `…` button, right-aligned), one search-open field row (SB26) so the
/// open search state ships in a frame, and one de-roled connected-
/// banner line (SB26, §5.4 success state, mirroring the footer banner
/// anatomy); box `pb8` below it. No full second window, no name
/// repeated as a fake window header, nothing bleeding at the bottom
/// edge, no empty middle. Menu items reuse the SB14 drawn icons
/// (Memory layers, Skills star badge, MCP plug, Persona) at the same
/// 16px slot via the shared menu builder. Docked at the bottom of the
/// chat pane (below the composer), never in the sidebar column, so it
/// cannot starve or clip the roster.
fn fixed_specimen_box(s: &State) -> El {
    let menu = fixed_overflow_menu("fixed-specimen", s);
    row()
        .key("fixed-specimen-outer")
        .w_full()
        .px(16.0)
        .mt(8.0)
        .mb(8.0)
        .shrink()
        .child(
            col()
                .key("fixed-specimen-box")
                // SB28: hug to content (menu 220 + padding/bars) — the
                // old grow-to-pane-width box left a large empty
                // centre-left field beside the right-aligned menu.
                .w(360.0)
                .shrink()
                .pb(8.0)
                .radius(16.0)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER2))
                .child(
                    text("Menu, search-open and connected states".to_string())
                        .key("fixed-specimen-label")
                        .ml(16.0)
                        .mt(8.0)
                        .mb(2.0)
                        .font(body(12.0, 600.0))
                        .color(c(TEXT3)),
                )
                .child(
                    col()
                        .key("fixed-specimen-closed")
                        .w_full()
                        .child(fixed_specimen_bar(s, "fixed-closed", false)),
                )
                .child(
                    // SB26: the search-open field pictured at production
                    // size (same h36 pill anatomy as the sidebar top zone).
                    row()
                        .key("fixed-specimen-search")
                        .w_full()
                        .px(16.0)
                        .mt(2.0)
                        .child(
                            el().key("fixed-specimen-search-field")
                                .w_full()
                                .h(36.0)
                                .px(12.0)
                                .center_y()
                                .radius(18.0)
                                .fill(c(SURFACE2))
                                .border(1.0, c(BORDER2))
                                .child(fixed_icon(
                                    FixedIcon::Search,
                                    "fixed-specimen-search-icon",
                                    TEXT3,
                                ))
                                .child(
                                    text("Search bots and chats".to_string())
                                        .ml(8.0)
                                        .font(body(13.0, 400.0))
                                        .color(c(TEXT3))
                                        .grow(1.0)
                                        .shrink()
                                        .min_w(0.0)
                                        .truncate(),
                                ),
                        ),
                )
                .child(hairline("fixed-specimen-bar-div".into()).mt(6.0))
                .child(
                    col()
                        .key("fixed-specimen-open-wrap")
                        .w_full()
                        .child(fixed_specimen_bar(s, "fixed-open", true))
                        .child(
                            row()
                                .key("fixed-specimen-menu-row")
                                .w_full()
                                .px(16.0)
                                .pt(8.0)
                                .justify_end()
                                .child(menu),
                        ),
                )
                // SB26: connected-banner specimen — one de-roled line
                // mirroring the footer banner anatomy (green dot +
                // "Daemon connected", SURFACE2/BORDER2 box), the §5.4
                // success state beside the offline banner in the footer.
                .child(
                    row()
                        .key("fixed-specimen-banner-row")
                        .w_full()
                        .px(16.0)
                        .mt(8.0)
                        .child(
                            row()
                                .key("fixed-specimen-connected-banner")
                                .grow(1.0)
                                .px(10.0)
                                .py(8.0)
                                .radius(10.0)
                                .fill(c(SURFACE2))
                                .border(1.0, c(BORDER2))
                                .center_y()
                                .child(
                                    el().key("fixed-specimen-connected-dot")
                                        .size(7.0, 7.0)
                                        .radius(3.5)
                                        .fill(c(GREEN_OK))
                                        .shrink(),
                                )
                                .child(
                                    text("Daemon connected".to_string())
                                        .ml(6.0)
                                        .font(body(13.0, 400.0))
                                        .color(c(TEXT2))
                                        .grow(1.0)
                                        .shrink()
                                        .min_w(0.0)
                                        .truncate(),
                                ),
                        ),
                ),
        )
}

/// Branch 1 scene: main window frame (sidebar fixed in place, header
/// menu closed) at full height. The specimen box lives inside the chat
/// pane (see `fixed_chat_pane`), so this root column is the production
/// frame alone — at 800px the sidebar gets the full window height and
/// its scroller clips only at row boundaries (SB24/SB15).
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
