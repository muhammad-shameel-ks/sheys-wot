//! Variant-memory designer file: scenes `variant-memory-a|b`
//! (`which` = 1|2). Owns the whole root element for those scenes.
//!
//! The overflow bug this designs against (`library.rs` fact card): plain
//! `text(...).w_full()` measures at intrinsic single-line width, so long
//! fact text runs past the card's right edge. The proven wrapping path in
//! this toolkit is the `rich_text` word-span row in `main.rs`
//! (`row().w_full().flex_wrap()` with one `text(word).shrink()` span per
//! word). `wrap_text` below copies that mechanism and adds hard-breaking
//! for unbroken tokens: any word longer than 28 chars is pre-chunked into
//! 28-char spans, so even a 60-char URL-like token wraps mid-token instead
//! of overflowing.

use super::*;

struct Fact {
    id: i64,
    kind: &'static str,
    body: &'static str,
    tags: &'static [&'static str],
    importance: u8,
    shared: bool,
    used: u32,
    learned: &'static str,
}

fn demo_facts() -> Vec<Fact> {
    vec![
        Fact {
            id: 42,
            kind: "fact",
            body: "@bob is a bot/character Shameel created himself, so he considers @bob's traits and any jokes about @bob his own to decide; assistant still declines to repeat slurs on request.",
            tags: &["bob", "boundaries"],
            importance: 3,
            shared: true,
            used: 4,
            learned: "2 days ago",
        },
        Fact {
            id: 41,
            kind: "fact",
            body: "Shameel cuts off long technical debates between wots (yo stop it), when he does drop the thread at once, clean up any scratch dirs, and briefly confirm what was decided.",
            tags: &["debates", "wots"],
            importance: 4,
            shared: false,
            used: 7,
            learned: "last week",
        },
        Fact {
            id: 43,
            kind: "preference",
            // The 60-char URL-like token below is the hard-break repro.
            body: "Saved scratch link for debugging — keep the full token whole: https://example.com/0123456789abcdef01234567/scratch-debugxy Shameel pasted it into the thread earlier today and wants it kept exactly as pasted, never shortened, summarised or guessed-at, even when the address is long; if it ever stops opening, ask him for a fresh one instead of inventing a shorter address.",
            tags: &["links", "debugging"],
            importance: 2,
            shared: true,
            used: 1,
            learned: "yesterday",
        },
        Fact {
            id: 7,
            kind: "fact",
            body: "Prefers short answers in chat; details only when asked.",
            tags: &["style"],
            importance: 2,
            shared: false,
            used: 12,
            learned: "3 weeks ago",
        },
        Fact {
            id: 9,
            kind: "preference",
            body: "Uses British English spelling in notes to the wots.",
            tags: &["language"],
            importance: 1,
            shared: true,
            used: 2,
            learned: "last month",
        },
    ]
}

fn stars(importance: u8) -> (String, &'static str) {
    if importance == 0 {
        ("☆☆☆☆☆".to_string(), MUTED)
    } else {
        let n = (importance.min(5)) as usize;
        (format!("{}{}", "★".repeat(n), "☆".repeat(5 - n)), AMBER)
    }
}

fn hashtags(f: &Fact) -> String {
    f.tags
        .iter()
        .map(|t| format!("#{t}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Word-span wrapping row (the `rich_text` mechanism): every word is its
/// own shrinkable span inside a `flex_wrap` row, so lines break at word
/// boundaries inside the parent box. Words over 28 chars are chunked into
/// 28-char spans first, which is what makes long unbroken tokens break
/// instead of running past the right edge.
fn wrap_text(key: String, source: &str, color: Color, style: rune::TextStyle) -> El {
    let mut out = row().key(key).w_full().flex_wrap().gap(0.0);
    for word in source.split_inclusive(' ') {
        let trailing_space = word.ends_with(' ');
        let core = word.trim_end_matches(' ');
        if core.is_empty() {
            continue;
        }
        if core.chars().count() <= 28 {
            out = out.child(text(word.to_string()).font(style).color(color).shrink());
            continue;
        }
        let chars: Vec<char> = core.chars().collect();
        let chunks = chars.chunks(28).len();
        for (i, chunk) in chars.chunks(28).enumerate() {
            let mut piece: String = chunk.iter().collect();
            if i + 1 == chunks && trailing_space {
                piece.push(' ');
            }
            out = out.child(text(piece).font(style).color(color).shrink());
        }
    }
    out
}

/// B2/OQ4 width-derived clamp budget (variant B only): a uniform 3-line
/// budget for every row, never a fixed char count on the longest row only.
/// budget = 3 * floor(content_width / (0.62 * font_px)), where
/// content_width = 980 page cap - 2*24 page padding - 0 row padding = 932
/// (mirrors `page-width` below; rows are py-only) and 0.62em/char is the
/// ~0.5em average glyph plus word-wrap waste. At 14px: 107 chars/line,
/// budget 321 chars, then `clamp_chars` cuts at a word boundary with "…".
fn clamp_budget_chars(font_px: f32) -> usize {
    let content_width = 980.0 - 48.0;
    ((content_width / (0.62 * font_px)).floor() as usize) * 3
}

/// Manual stand-in for a 3-line clamp (Rune has no line-clamp here):
/// character budget cut at a word boundary, ellipsis appended.
fn clamp_chars(source: &str, max_chars: usize) -> String {
    if source.chars().count() <= max_chars {
        return source.to_string();
    }
    let head: String = source.chars().take(max_chars).collect();
    match head.rfind(' ') {
        Some(at) => format!("{}\u{2026}", head[..at].trim_end()),
        None => format!("{head}\u{2026}"),
    }
}

/// Same pill as `library.rs::static_tag` (private to that module).
fn tag_pill(key: &str, label: &str, fg: &str, bg: &str) -> El {
    el().key(key.to_string())
        .h(20.0)
        .px(8.0)
        .center()
        .radius(10.0)
        .fill(c(bg))
        .border(1.0, c(BORDER2))
        .child(text(label.to_string()).font(body(10.5, 600.0)).color(c(fg)))
}

/// Quiet text button (variant B actions / "Show all").
fn quiet_button(key: String, label: &str, fg: Color) -> El {
    el().key(key)
        .role("button")
        .label(label.to_string())
        .h(26.0)
        .px(8.0)
        .center()
        .radius(13.0)
        .hover_fill(c(SURFACE2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(|_st: &mut State| {})
        .child(text(label.to_string()).font(body(13.0, 500.0)).color(fg))
}

fn header(s: &State, which: u8) -> El {
    let bot = s.display_bot();
    let bot = if bot.is_empty() {
        "default".to_string()
    } else {
        bot
    };
    let caption = if which == 1 {
        "Wrapped cards — full fact text inside each card. · variant-memory-a"
    } else {
        "Compact rows — fact text clamped on the longest item. · variant-memory-b"
    };
    let field = text_input(&s.search, body(13.0, 400.0))
        .key("mem-search")
        .label("Search facts")
        .placeholder("Search facts", c(TEXT3))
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
    row()
        .key("mem-head")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            col()
                .key("mem-head-col")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text("Memory")
                        .key("mem-title")
                        .font(body(24.0, 600.0))
                        .color(c(TEXT))
                        .shrink(),
                )
                .child(wrap_text(
                    "mem-subtitle".to_string(),
                    &format!("@{bot} · facts this wot remembers, private unless marked Shared"),
                    c(TEXT3),
                    body(12.5, 400.0),
                ))
                .child(wrap_text(
                    "mem-caption".to_string(),
                    caption,
                    c(MUTED),
                    body(11.5, 400.0),
                )),
        )
        .child(col().key("mem-search-box").w(240.0).shrink().child(field))
}

/// Variant A: card surface per fact, full text wrapping inside padding,
/// meta wrapped onto its own line(s) below the text, actions bottom-left.
fn card_a(f: &Fact, idx: usize) -> El {
    let (star_glyphs, star_color) = stars(f.importance);
    let mut top = row()
        .key(format!("fact-top/{}", f.id))
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y();
    top = top
        .child(tag_pill(
            &format!("fact-kind/{}", f.id),
            f.kind,
            TEXT2,
            SURFACE2,
        ))
        .child(
            text(star_glyphs)
                .key(format!("fact-stars/{}", f.id))
                .font(body(12.0, 400.0))
                .color(c(star_color))
                .shrink(),
        )
        .child(
            text(format!("#{}", f.id))
                .key(format!("fact-id/{}", f.id))
                .font(body(11.5, 400.0))
                .color(c(MUTED))
                .shrink(),
        );
    if f.shared {
        top = top.child(tag_pill(
            &format!("fact-shared/{}", f.id),
            "Shared",
            GREEN_OK,
            "#12251a",
        ));
    }
    let meta = format!(
        "{} · used \u{d7}{} · learned {} · {}",
        hashtags(f),
        f.used,
        f.learned,
        if f.shared { "Shared" } else { "Private" }
    );
    col()
        .key(format!("fact/{}", f.id))
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(idx as f32 * 0.03)
        .child(top)
        .child(wrap_text(
            format!("fact-text/{}", f.id),
            f.body,
            c(TEXT),
            body(13.5, 400.0),
        ))
        .child(wrap_text(
            format!("fact-meta/{}", f.id),
            &meta,
            c(TEXT3),
            body(11.5, 400.0),
        ))
        .child(
            row()
                .key(format!("fact-actions/{}", f.id))
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .center_y()
                .child(mini_pill(
                    &format!("fact-share/{}", f.id),
                    if f.shared { "Make private" } else { "Share" },
                    false,
                    |_st: &mut State| {},
                ))
                .child(mini_pill(
                    &format!("fact-forget/{}", f.id),
                    "Forget",
                    false,
                    |_st: &mut State| {},
                )),
        )
}

// ---------------------------------------------------------------- B-only
// Round-3 Memory B helpers (header, kind chip, two-tone stars, segmented
// filter, states strip). Everything in this section is variant B only;
// the variant A card/header above it is unchanged.

/// Small kind chip (identity doc §3.9 state-chip anatomy, neutral law):
/// pill, raised neutral fill, 1px border, existing codebase dingbat +
/// word. Fact = `●` (main.rs status dot) on SURFACE2/TEXT2; Preference =
/// `★` (library.rs stars) one surface step up (BUBBLE_BOT/TEXT) — a
/// subtle neutral step per kind, no hue. Forgotten rows dim the chip.
fn kind_chip_b(key: String, kind_label: &str, forgotten: bool) -> El {
    let is_preference = kind_label == "Preference";
    let glyph = if is_preference {
        "\u{2605}"
    } else {
        "\u{25CF}"
    };
    let (fill, line, glyph_fg, word_fg) = if forgotten {
        (SURFACE, BORDER, MUTED, MUTED)
    } else if is_preference {
        (BUBBLE_BOT, BORDER2, TEXT2, TEXT)
    } else {
        (SURFACE2, BORDER2, TEXT3, TEXT2)
    };
    row()
        .key(key)
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(12.0)
        .fill(c(fill))
        .border(1.0, c(line))
        .child(
            text(glyph.to_string())
                .font(body(13.0, 400.0))
                .color(c(glyph_fg))
                .shrink(),
        )
        .child(
            text(kind_label.to_string())
                .label(format!("Kind: {kind_label}"))
                .font(body(13.0, 600.0))
                .color(c(word_fg))
                .shrink(),
        )
}

/// Importance stars as labelled data (baseline B4): filled stars carry
/// weight in TEXT2, empty in TEXT3 — amber is gone, so the wot face in
/// the header is the only saturated colour on the screen. The
/// screen-reader label "Importance N of 5" is kept.
fn b_stars_b(key: String, importance: u8, forgotten: bool) -> El {
    let n = (importance.min(5)) as usize;
    let label = format!("Importance {} of 5", importance.min(5));
    if forgotten {
        return text(format!(
            "{}{}",
            "\u{2605}".repeat(n),
            "\u{2606}".repeat(5 - n)
        ))
        .key(key)
        .label(label)
        .font(body(13.0, 400.0))
        .color(c(MUTED))
        .shrink();
    }
    if n == 0 {
        return text("\u{2606}".repeat(5))
            .key(key)
            .label(label)
            .font(body(13.0, 400.0))
            .color(c(TEXT3))
            .shrink();
    }
    row()
        .key(key)
        .label(label)
        .gap(0.0)
        .center_y()
        .child(
            text("\u{2605}".repeat(n))
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .shrink(),
        )
        .child(
            text("\u{2606}".repeat(5 - n))
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
        )
}

/// Variant B page header (B2/B5/B9): the owner wot's blob avatar in its
/// own ACCENTS entry beside its name — the screen's one identity spend
/// (identity doc §1.2/§4) — no prototype caption, and search as a pill
/// with the existing search glyph (main.rs `\u{2315}`) inside it. Demo
/// owner launch-bot resolves via `appearance()` to accent 0, shape 0.
fn header_b(s: &State) -> El {
    let bot_id = s.display_bot();
    let bot_id = if bot_id.is_empty() {
        "default".to_string()
    } else {
        bot_id
    };
    let bot = s.bot(&bot_id);
    let bot_name = bot
        .map(|b| prettify(&b.id))
        .unwrap_or_else(|| prettify(&bot_id));
    let face = match bot {
        Some(b) => avatar(b, 28.0, 0, false),
        None => el()
            .key("mem-owner-face-b")
            .size(28.0, 28.0)
            .radius(14.0)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER2)),
    };
    let field = text_input(&s.search, body(13.0, 400.0))
        .key("mem-search-b")
        .label("Search facts")
        .placeholder("Search facts", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(34.0)
        .px(0.0)
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.search);
    let search_pill = row()
        .key("mem-search-pill-b")
        .w_full()
        .h(34.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(17.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .child(
            text("\u{2315}")
                .key("mem-search-glyph-b")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
        )
        .child(field);
    row()
        .key("mem-head-b")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(face)
        .child(
            col()
                .key("mem-head-col-b")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text("Memory")
                        .key("mem-title-b")
                        .font(body(24.0, 600.0))
                        .color(c(TEXT))
                        .shrink(),
                )
                .child(
                    row()
                        .key("mem-subtitle-b")
                        .flex_wrap()
                        .gap(0.0)
                        .center_y()
                        .child(
                            text(bot_name)
                                .font(body(13.0, 600.0))
                                .color(c(TEXT2))
                                .shrink(),
                        )
                        .child(
                            text(" \u{b7} private unless marked shared")
                                .font(body(13.0, 400.0))
                                .color(c(TEXT3))
                                .shrink(),
                        ),
                ),
        )
        .child(
            col()
                .key("mem-search-box-b")
                .w(240.0)
                .shrink()
                .child(search_pill),
        )
}

/// Segmented kind filter (B6, identity doc §3.2): full-width neutral
/// track, equal segments, selected segment raised one surface step
/// (BUBBLE_BOT) with TEXT label — never a wot colour. Specimen state:
/// "All facts" selected; real filtering wires in build.
fn b_segmented_filter_b() -> El {
    let seg = |key: &str, label: &str, selected: bool| {
        let mut b = el()
            .key(key.to_string())
            .role("button")
            .label(label.to_string())
            .grow(1.0)
            .h(28.0)
            .center()
            .radius(14.0)
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(|_st: &mut State| {});
        b = if selected {
            b.fill(c(BUBBLE_BOT)).hover_fill(c(BUBBLE_BOT))
        } else {
            b.hover_fill(c(SURFACE2))
        };
        b.child(
            text(label.to_string())
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(c(if selected { TEXT } else { TEXT3 })),
        )
    };
    row()
        .key("mem-filter-b")
        .w_full()
        .h(36.0)
        .px(4.0)
        .gap(4.0)
        .center_y()
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .child(seg("mem-filter-all-b", "All facts", true))
        .child(seg("mem-filter-facts-b", "Facts", false))
        .child(seg("mem-filter-preferences-b", "Preferences", false))
        .child(seg("mem-filter-shared-b", "Shared", false))
}

/// Compact states strip under the main list (B7): empty / no-results /
/// error / loading specimens at caption size, muted, with a fixed 96px
/// label column so every specimen shares one content edge. Rect bars
/// stand in for skeleton rows matching the real meta/body shape. The
/// main list above stays dominant.
fn b_states_strip_b(bot_name: &str) -> El {
    let specimen_label = |key: &str, txt: &str| {
        el().key(key.to_string()).w(96.0).shrink().child(
            text(txt.to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT3))
                .shrink(),
        )
    };
    let skeleton_row = |key: &str, body_w_full: bool| {
        let body_bar = el()
            .key(format!("{key}-body"))
            .h(12.0)
            .radius(6.0)
            .fill(c(SURFACE));
        let body_bar = if body_w_full {
            body_bar.w_full()
        } else {
            body_bar.w(320.0)
        };
        col()
            .key(key.to_string())
            .w_full()
            .gap(6.0)
            .child(
                el().key(format!("{key}-meta"))
                    .w(160.0)
                    .h(10.0)
                    .radius(5.0)
                    .fill(c(SURFACE2)),
            )
            .child(body_bar)
    };
    col()
        .key("mem-states-b")
        .w_full()
        .gap(8.0)
        .child(
            el().key("mem-states-hairline-b")
                .w_full()
                .h(1.0)
                .fill(c(BORDER)),
        )
        .child(
            row()
                .key("mem-states-head-b")
                .gap(8.0)
                .center_y()
                .child(
                    text("States")
                        .font(body(13.0, 600.0))
                        .color(c(TEXT3))
                        .shrink(),
                )
                .child(
                    text("empty \u{b7} no results \u{b7} error \u{b7} loading")
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .shrink(),
                ),
        )
        .child(
            row()
                .key("mem-state-empty-b")
                .w_full()
                .gap(12.0)
                .center_y()
                .child(specimen_label("mem-state-empty-label-b", "Empty"))
                .child(
                    col()
                        .key("mem-state-empty-body-b")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(wrap_text(
                            "mem-state-empty-text-b".to_string(),
                            &format!(
                                "No facts yet \u{2014} ask {bot_name} to remember something and it lands here."
                            ),
                            c(TEXT3),
                            body(13.0, 400.0),
                        )),
                ),
        )
        .child(
            row()
                .key("mem-state-noresults-b")
                .w_full()
                .gap(12.0)
                .center_y()
                .child(specimen_label("mem-state-noresults-label-b", "No results"))
                .child(
                    row()
                        .key("mem-state-noresults-body-b")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .flex_wrap()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text("No results for \u{201c}shameel\u{201d}.")
                                .font(body(13.0, 400.0))
                                .color(c(TEXT2))
                                .shrink(),
                        )
                        .child(quiet_button(
                            "mem-state-clear-b".to_string(),
                            "Clear search",
                            c(TEXT2),
                        )),
                ),
        )
        .child(
            row()
                .key("mem-state-error-b")
                .w_full()
                .gap(12.0)
                .center_y()
                .child(specimen_label("mem-state-error-label-b", "Error"))
                .child(
                    row()
                        .key("mem-state-error-body-b")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .flex_wrap()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text("Couldn't load memories.")
                                .font(body(13.0, 400.0))
                                .color(c(TEXT2))
                                .shrink(),
                        )
                        .child(quiet_button(
                            "mem-state-retry-b".to_string(),
                            "Retry",
                            c(TEXT2),
                        )),
                ),
        )
        .child(
            row()
                .key("mem-state-loading-b")
                .w_full()
                .gap(12.0)
                .child(specimen_label("mem-state-loading-label-b", "Loading"))
                .child(
                    col()
                        .key("mem-state-loading-body-b")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(12.0)
                        .child(skeleton_row("mem-skel-1-b", true))
                        .child(skeleton_row("mem-skel-2-b", false)),
                ),
        )
}

/// Variant B specimen states (round 2): `Collapsed` is clamped by the
/// uniform width-derived budget, `Expanded` shows the full text with
/// "Show less", `Forgotten` is the muted undo specimen (real undo wiring
/// is build work). Both toggle specimens sit in the same snap as the
/// clamped longest row.
#[derive(Clone, Copy, PartialEq)]
enum RowState {
    Collapsed,
    Expanded,
    Forgotten,
}

/// Variant B: borderless row, hairline-separated. Anatomy (identity doc
/// §4 Memory): kind chip · importance stars (labelled data) · #id ·
/// Shared word · hashtag text spans; body at 14px lh 1.5 clamped to a
/// uniform width-derived 3 lines; bottom line in two clusters —
/// recalled/learned left, actions right-aligned after a flexible spacer.
/// @mentions in fact text stay plain body colour (OQ5): the whole body
/// goes through one-colour `wrap_text`, never `MENTION`.
/// Motion (animation-audit.md §2, applied): `enter_snap` entrance with a
/// per-row stagger. `enter_in_instant` does not cancel the transition —
/// it enables the entrance in Tx::instant commits; first-frame specimen
/// rows still land at their final state by design, and Rune applies
/// Reduce Motion to the transition itself. Show all/less swaps layout
/// instantly, no height tween (transform/opacity only).
fn row_b(f: &Fact, idx: usize, state: RowState, owner_accent: &str) -> El {
    let forgotten = state == RowState::Forgotten;
    // B9 type lock: body 14/400 lh 1.5 via the `body()` token; meta and
    // actions are caption 13px.
    let style = body(14.0, 400.0);
    // Every row passes through the same width-derived 3-line budget;
    // the button appears only when the budget actually cuts.
    let clamped = clamp_chars(f.body, clamp_budget_chars(14.0));
    let is_clamped = clamped.chars().count() < f.body.chars().count();
    let shown = if state == RowState::Expanded || !is_clamped {
        f.body.to_string()
    } else {
        clamped
    };
    let meta_dim = if forgotten { c(MUTED) } else { c(TEXT3) };
    // One naming style (B5 copy note): kinds are title case like headings.
    let mut kind_label = f.kind.to_string();
    if let Some(first) = kind_label.get_mut(0..1) {
        first.make_ascii_uppercase();
    }

    // Meta line, one pattern every row (identity doc §5.2): kind chip ·
    // stars · #id · Shared · hashtags, separators always " · " in
    // TEXT3. The chip leads the line, so every row's left edge aligns.
    let seg = |key: String, txt: String, fg: Color, wt: f32| {
        text(txt).key(key).font(body(13.0, wt)).color(fg).shrink()
    };
    let sep = |key: String| seg(key, " \u{b7} ".to_string(), meta_dim, 400.0);
    let mut meta = row()
        .key(format!("fact-meta-b/{}", f.id))
        .w_full()
        .flex_wrap()
        .gap(0.0)
        .center_y()
        .child(kind_chip_b(
            format!("fact-kind-b/{}", f.id),
            &kind_label,
            forgotten,
        ))
        .child(sep(format!("fact-sep1/{}", f.id)))
        .child(b_stars_b(
            format!("fact-stars-b/{}", f.id),
            f.importance,
            forgotten,
        ))
        .child(sep(format!("fact-sep2/{}", f.id)))
        .child(seg(
            format!("fact-id-b/{}", f.id),
            format!("#{}", f.id),
            meta_dim,
            400.0,
        ));
    // "Shared" is a word in TEXT2 semibold, never green (identity §4).
    // A forgotten row does not repeat that here: it says "Forgotten"
    // once, on its bottom line (B1).
    if !forgotten && f.shared {
        meta = meta.child(sep(format!("fact-sep3/{}", f.id))).child(seg(
            format!("fact-shared-b/{}", f.id),
            "Shared".to_string(),
            c(TEXT2),
            600.0,
        ));
    }
    meta = meta.child(seg(
        format!("fact-sep4/{}", f.id),
        " · ".to_string(),
        meta_dim,
        400.0,
    ));
    // One span per hashtag so the meta line wraps word by word inside
    // the row instead of one tag string running past the right edge.
    for (ti, tag) in f.tags.iter().enumerate() {
        if ti > 0 {
            meta = meta.child(seg(
                format!("fact-tagsep-b/{}/{}", f.id, ti),
                " ".to_string(),
                meta_dim,
                400.0,
            ));
        }
        meta = meta.child(seg(
            format!("fact-tag-b/{}/{}", f.id, ti),
            format!("#{tag}"),
            meta_dim,
            400.0,
        ));
    }

    // Bottom line, two clusters (B3): meta left, actions right-aligned
    // as one cluster after a flexible spacer — never trailing the text
    // at irregular gaps. Inside the cluster the gap token is 8px, with
    // one extra 8px spacer before Forget (16px total: destructive sits
    // away from the share action, identity doc §3.6/states.md), and Show
    // all/less attached at the cluster's right edge.
    let mut bottom = row()
        .key(format!("fact-bottom-b/{}", f.id))
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y();
    if forgotten {
        // B1: the fact prints once, muted, in the body above. This line
        // is only "Forgotten" + Undo — no quoted repeat, no other
        // actions. Undo in the OWNER wot's accent is the owner-context
        // spend allowed by identity doc §1.2 (resolved from that bot's
        // own ACCENTS entry by the caller); other actions stay neutral.
        bottom = bottom
            .child(
                text("Forgotten")
                    .key(format!("fact-forgotten-b/{}", f.id))
                    .font(body(13.0, 600.0))
                    .color(c(MUTED))
                    .shrink(),
            )
            .child(el().key(format!("fact-undo-spacer-b/{}", f.id)).grow(1.0))
            .child(quiet_button(
                format!("fact-undo-b/{}", f.id),
                "Undo",
                c(owner_accent),
            ));
    } else {
        let mut actions = row()
            .key(format!("fact-actions-b/{}", f.id))
            .gap(8.0)
            .center_y()
            .child(quiet_button(
                format!("fact-share-b/{}", f.id),
                if f.shared {
                    "Make private"
                } else {
                    "Make shared"
                },
                c(TEXT3),
            ))
            .child(el().key(format!("fact-share-gap-b/{}", f.id)).w(8.0))
            .child(quiet_button(
                format!("fact-forget-b/{}", f.id),
                "Forget",
                c(TEXT3),
            ));
        if state == RowState::Expanded {
            actions = actions.child(quiet_button(
                format!("fact-showless-b/{}", f.id),
                "Show less",
                c(TEXT3),
            ));
        } else if is_clamped {
            actions = actions.child(quiet_button(
                format!("fact-showall-b/{}", f.id),
                "Show all",
                c(TEXT3),
            ));
        }
        bottom = bottom
            .child(
                text(format!(
                    "recalled \u{d7}{} \u{b7} learned {}",
                    f.used, f.learned
                ))
                .key(format!("fact-used-b/{}", f.id))
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
            )
            .child(
                el().key(format!("fact-actions-spacer-b/{}", f.id))
                    .grow(1.0),
            )
            .child(actions);
    }

    col()
        .key(format!("fact-b/{}", f.id))
        .w_full()
        .py(12.0)
        .gap(8.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(idx as f32 * 0.03)
        .child(meta)
        .child(wrap_text(
            format!("fact-text-b/{}", f.id),
            &shown,
            if forgotten { c(MUTED) } else { c(TEXT) },
            style,
        ))
        .child(bottom)
}

pub fn variant_memory(s: &State, which: u8) -> El {
    let facts = demo_facts();
    // B-only owner context (identity doc §1): the display wot's own
    // ACCENTS entry — demo launch-bot resolves to accent 0 via
    // `appearance()` — used only for its header face and the forgotten
    // row's Undo. Neutral TEXT2 fallback when no bot is in context;
    // never a literal global accent. Shared facts carry no sharer bot
    // in the demo data model (no sharer field), so they stay neutral.
    let (owner_accent_b, owner_name_b) = if which == 2 {
        let bot_id_b = s.display_bot();
        let bot_id_b = if bot_id_b.is_empty() {
            "default".to_string()
        } else {
            bot_id_b
        };
        (
            s.bot(&bot_id_b)
                .map(|b| ACCENTS[b.accent % ACCENTS.len()].0)
                .unwrap_or(TEXT2),
            s.bot(&bot_id_b)
                .map(|b| prettify(&b.id))
                .unwrap_or_else(|| prettify(&bot_id_b)),
        )
    } else {
        (TEXT2, String::new())
    };

    let mut list = col()
        .key(if which == 1 {
            "mem-cards-a"
        } else {
            "mem-rows-b"
        })
        .w_full()
        .gap(if which == 1 { 12.0 } else { 0.0 });
    for (i, f) in facts.iter().enumerate() {
        if which == 1 {
            list = list.child(card_a(f, i));
        } else {
            if i > 0 {
                list = list.child(
                    el().key(format!("fact-hairline/{}", f.id))
                        .w_full()
                        .h(1.0)
                        .fill(c(BORDER)),
                );
            }
            // Round-2 specimens in one snap: #43 (longest) stays
            // collapsed under the uniform clamp with "Show all", #42 is
            // the expanded full-text specimen with "Show less", and #7
            // is the forgotten muted specimen with "Undo".
            let state = match f.id {
                42 => RowState::Expanded,
                7 => RowState::Forgotten,
                _ => RowState::Collapsed,
            };
            list = list.child(row_b(f, i, state, owner_accent_b));
        }
    }

    let mut page = col()
        .key("page-width")
        .w_full()
        .max_w(980.0)
        .px(24.0)
        .py(20.0)
        .gap(14.0)
        .child(if which == 2 {
            header_b(s)
        } else {
            header(s, which)
        });
    if which == 2 {
        page = page.child(b_segmented_filter_b());
    }
    page = page.child(list);
    if which == 2 {
        page = page.child(b_states_strip_b(&owner_name_b));
    }
    col()
        .key("variant-memory")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(
            col()
                .key("mem-scroll")
                .w_full()
                .grow(1.0)
                .shrink()
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_edge_fade(16.0)
                .child(page),
        )
}
