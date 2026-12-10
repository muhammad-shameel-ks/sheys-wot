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

/// B2/OQ4 + B17 width-derived clamp budget (variant B only): a uniform
/// 3-line budget for every row, never a fixed char count on the longest
/// row only. budget = 3 * floor(content_width / (0.55 * font_px)), where
/// 0.55em/char is the ~0.5em average glyph plus word-wrap waste, and
/// `clamp_chars` cuts at a word boundary with "…".
///
/// B17 tiers: the page column below is `w_full().max_w(980).px(24)` and
/// rows are py-only, so content width is min(window, 980) - 48. There is
/// no measured-width signal to read at build time (grep of `main.rs`:
/// `State` carries no width/viewport field — the same missing-query gap
/// as OQ3's height query), so the budget uses the narrower of the two
/// framed tiers instead of assuming the cap: wide 980-48 = 932 and
/// narrow 800-48 = 752. At 14px the narrow tier gives 97 chars/line,
/// budget 291. The old wide-only budget (321 at 0.62em/char) made #43
/// wrap to 4 lines in the 800w frame; the narrower tier holds the
/// clamp to exactly 3 measured lines at 800w (URL hard-breaks inside
/// the row there) and still fills 3 lines at the wide cap, URL whole
/// on line 1 (both snaps eyeballed). A truly measured clamp remains
/// build debt.
fn clamp_budget_chars(font_px: f32) -> usize {
    let wide: f32 = 980.0 - 48.0;
    let narrow: f32 = 800.0 - 48.0;
    let content_width = wide.min(narrow);
    ((content_width / (0.55 * font_px)).floor() as usize) * 3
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

/// Quiet text button (variant B actions / "Show all"). B-only: every
/// B caller passes a real `on_press` (B10 wiring); `raised` is the
/// neutral pill used for Undo (B13).
fn quiet_button(
    key: String,
    label: &str,
    fg: Color,
    raised: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let mut b = el()
        .key(key)
        .role("button")
        .label(label.to_string())
        .h(26.0)
        .px(8.0)
        .center()
        .radius(13.0)
        .press_scale(0.97)
        // B18: Undo (the only raised button) pops on press and enters
        // with enter_snap when the Forget swap mounts it; every other
        // quiet action keeps the SNAP press.
        .token_press_motion(
            motion::INSTANT,
            if raised { motion::POP } else { motion::SNAP },
        )
        .motion(motion::SNAP)
        .on_press(on_press);
    b = if raised {
        b.fill(c(SURFACE2))
            .border(1.0, c(BORDER2))
            .hover_fill(c(BUBBLE_BOT))
            .transition(enter_snap())
    } else {
        b.hover_fill(c(SURFACE2))
    };
    b.child(
        text(label.to_string())
            .font(body(13.0, if raised { 600.0 } else { 500.0 }))
            .color(fg),
    )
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
// Round-3/4/5 Memory B helpers (header, kind chip, two-tone stars, segmented
// filter, states specimen box). Everything in this section is variant B only;
// the variant A card/header above it is unchanged.
//
// Round-4 wiring (B10): no main.rs edits — variant fns take `&State`,
// elements carry `on_press` closures taking `&mut State` (the main.rs
// toggle pattern), and `s.expanded` is the toggle store. Keys:
// `varmem:showall:<id>`, `varmem:seg:<all|facts|preferences|shared>`,
// `varmem:forget:<id>`, `varmem:priv:<id>`, plus `varmem:clear`,
// `varmem:retry`, `varmem:chat` for the states-strip specimens. Render
// reads `contains()` each frame; specimen defaults are folded into the
// render (42 expanded, 7 forgotten, All facts, 42 shared) so the snap
// matches round 3 without seeding State.

/// Centred variant of `wrap_text` (B21, variant B only): same word-span
/// wrapping, but each wrapped line centres inside the row so the Empty
/// tile's guide text sits centred under the floating bot.
fn wrap_text_centered_b(key: String, source: &str, color: Color, style: rune::TextStyle) -> El {
    let mut out = row().key(key).w_full().flex_wrap().gap(0.0).center();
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

/// Toggle one wiring key (main.rs expanded-toggle pattern).
fn toggle_key_b(st: &mut State, key: &str) {
    if !st.expanded.remove(key) {
        st.expanded.insert(key.to_string());
    }
}

/// B12 reveal state for one row: #42's specimen default is revealed,
/// every other row's default is hidden; the `varmem:reveal:<id>` key
/// flips its row (`actions_revealed` in `row_b` mirrors this).
fn actions_revealed_b(s: &State, id: i64) -> bool {
    (id == 42) ^ s.expanded.contains(&format!("varmem:reveal:{id}"))
}

/// B12 press toggle (exclusive, like moving hover/focus between
/// rows): flip this row; when it turns revealed, force every other
/// demo row hidden (#42 hidden = its key present, others = absent).
fn toggle_actions_revealed_b(st: &mut State, id: i64) {
    let key = format!("varmem:reveal:{id}");
    let now_revealed = !actions_revealed_b(st, id);
    toggle_key_b(st, &key);
    if now_revealed {
        for other in [42i64, 41, 43, 7, 9] {
            if other == id {
                continue;
            }
            let other_key = format!("varmem:reveal:{other}");
            let want_key = other == 42;
            if want_key != st.expanded.contains(&other_key) {
                toggle_key_b(st, &other_key);
            }
        }
    }
}

/// Effective shared state: demo value flipped by the priv toggle (B10).
fn effective_shared_b(s: &State, f: &Fact) -> bool {
    f.shared ^ s.expanded.contains(&format!("varmem:priv:{}", f.id))
}

/// Selected filter segment (B10/B15). Default `all`; the press handler
/// clears every seg key then inserts the pressed one, so exactly one
/// key is present after any press.
fn selected_segment_b(s: &State) -> &'static str {
    if s.expanded.contains("varmem:seg:shared") {
        "shared"
    } else if s.expanded.contains("varmem:seg:preferences") {
        "preferences"
    } else if s.expanded.contains("varmem:seg:facts") {
        "facts"
    } else {
        "all"
    }
}

/// Drawn 16px kind icon (B14, avatar-shape vocabulary): Fact = filled
/// circle, Preference = filled diamond (rotated square, as in the
/// avatar sparkle/diamond shapes). No text glyphs.
fn kind_icon_b(key: String, is_preference: bool, fg: &str) -> El {
    let shape = if is_preference {
        el().key(format!("{key}-shape"))
            .absolute(4.0, 4.0)
            .size(8.0, 8.0)
            .radius(2.0)
            .fill(c(fg))
            .rotate(std::f32::consts::FRAC_PI_4)
    } else {
        el().key(format!("{key}-shape"))
            .absolute(3.5, 3.5)
            .size(9.0, 9.0)
            .radius(4.5)
            .fill(c(fg))
    };
    el().key(key).size(16.0, 16.0).shrink().child(shape)
}

/// Drawn 16px search icon (B14): ring + rotated handle bar, TEXT3.
/// Keyed by caller so the header pill and the focused-search specimen
/// pill (B18) can each own one without key collisions.
fn search_icon_b(key: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .child(
            el().key(format!("{key}-ring"))
                .absolute(1.5, 1.5)
                .size(10.0, 10.0)
                .radius(5.0)
                .border(1.5, c(TEXT3)),
        )
        .child(
            el().key(format!("{key}-handle"))
                .absolute(9.0, 9.0)
                .size(6.0, 2.0)
                .radius(1.0)
                .fill(c(TEXT3))
                .rotate(std::f32::consts::FRAC_PI_4),
        )
}

/// Small kind chip (identity doc §3.9 state-chip anatomy, neutral law):
/// pill, raised neutral fill, 1px border, drawn 16px kind icon + word
/// (B14). Fact on SURFACE2/TEXT2; Preference one surface step up
/// (BUBBLE_BOT/TEXT) — a subtle neutral step per kind, no hue.
/// Forgotten rows dim the chip.
fn kind_chip_b(key: String, kind_label: &str, forgotten: bool) -> El {
    let is_preference = kind_label == "Preference";
    let (fill, line, glyph_fg, word_fg) = if forgotten {
        (SURFACE, BORDER, MUTED, MUTED)
    } else if is_preference {
        (BUBBLE_BOT, BORDER2, TEXT2, TEXT)
    } else {
        (SURFACE2, BORDER2, TEXT3, TEXT2)
    };
    let icon_key = format!("{key}-icon");
    row()
        .key(key)
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(12.0)
        .fill(c(fill))
        .border(1.0, c(line))
        .child(kind_icon_b(icon_key, is_preference, glyph_fg))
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
/// with the drawn 16px search icon (B14) inside it. Demo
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
    // B18 search focus step: the icon is the focus-specimen toggle
    // (no focus callback exists in the harness patterns); pressing it
    // flips `varmem:searchfocus` and the pill steps border/fill on
    // SNAP — a neutral TEXT ring, never a wot colour (identity §1.5.5).
    // The labelled focused frame lives in the states specimen box.
    let search_focused_b = s.expanded.contains("varmem:searchfocus");
    let focus_key_b = "varmem:searchfocus".to_string();
    let search_icon_btn = el()
        .key("mem-search-iconbtn-b")
        .role("button")
        .label("Toggle search focus specimen")
        .size(16.0, 16.0)
        .shrink()
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| toggle_key_b(st, &focus_key_b))
        .child(search_icon_b("mem-search-icon-b"));
    let search_pill = row()
        .key("mem-search-pill-b")
        .w_full()
        .h(34.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(17.0)
        .fill(c(if search_focused_b {
            BUBBLE_BOT
        } else {
            SURFACE2
        }))
        .border(
            if search_focused_b { 1.5 } else { 1.0 },
            c(if search_focused_b { TEXT } else { BORDER2 }),
        )
        .motion(motion::SNAP)
        .child(search_icon_btn)
        .child(field);
    row()
        .key("mem-head-b")
        .w_full()
        .flex_wrap()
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
            // B17: search grows to the 240px cap at wide widths and
            // shrinks (`min_w(0)`) instead of squeezing the title out
            // at narrow widths; the header row wraps under flex_wrap.
            col()
                .key("mem-search-box-b")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .max_w(240.0)
                .child(search_pill),
        )
}

/// Segmented kind filter (B6/B10/B15, identity doc §3.2): full-width
/// neutral track, equal segments, selected segment raised one surface
/// step (BUBBLE_BOT) with TEXT label — never a wot colour. Segments are
/// state, not buttons: no press scale (B15); selection moves on SNAP.
/// Wired (B10): a press clears every `varmem:seg:*` key and inserts the
/// pressed one; `variant_memory` filters the list from the same keys.
fn b_segmented_filter_b(s: &State) -> El {
    let selected = selected_segment_b(s);
    let sel_idx: usize = match selected {
        "facts" => 1,
        "preferences" => 2,
        "shared" => 3,
        _ => 0,
    };
    // Transparent label buttons on top; the raised pill behind them is
    // one stable-keyed element whose slot is set by grow-weighted
    // spacers either side. Changing selection only changes the spacer
    // weights, so the pill itself (same key, same parent) slides to
    // its new slot: the track reflows (REFLOW) and the pill tweens on
    // SNAP — selection slides instead of swapping discretely (B18).
    let seg = |key: &str, id: &'static str, label: &str| {
        let is_selected = selected == id;
        let pressed_key = format!("varmem:seg:{id}");
        el().key(key.to_string())
            .role("button")
            .label(label.to_string())
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(28.0)
            .center()
            .radius(14.0)
            .motion(motion::SNAP)
            .on_press(move |st: &mut State| {
                for other in ["all", "facts", "preferences", "shared"] {
                    st.expanded.remove(&format!("varmem:seg:{other}"));
                }
                st.expanded.insert(pressed_key.clone());
            })
            .child(
                text(label.to_string())
                    .font(body(13.0, if is_selected { 600.0 } else { 500.0 }))
                    .color(c(if is_selected { TEXT } else { TEXT3 }))
                    .shrink(),
            )
    };
    let mut pill_row = row()
        .key("mem-filter-pillrow-b")
        .w_full()
        .h(36.0)
        .px(4.0)
        .gap(4.0)
        .center_y()
        .motion(motion::REFLOW);
    if sel_idx > 0 {
        pill_row = pill_row.child(
            el().key("mem-filter-pill-sp-before-b")
                .grow(sel_idx as f32)
                .h(28.0),
        );
    }
    pill_row = pill_row.child(
        el().key("mem-filter-pill-b")
            .grow(1.0)
            .h(28.0)
            .radius(14.0)
            .fill(c(BUBBLE_BOT))
            .motion(motion::SNAP)
            .transition(enter_snap()),
    );
    if sel_idx < 3 {
        pill_row = pill_row.child(
            el().key("mem-filter-pill-sp-after-b")
                .grow((3 - sel_idx) as f32)
                .h(28.0),
        );
    }
    let label_row = row()
        .key("mem-filter-labels-b")
        .w_full()
        .h(36.0)
        .px(4.0)
        .gap(4.0)
        .center_y()
        .child(seg("mem-filter-all-b", "all", "All facts"))
        .child(seg("mem-filter-facts-b", "facts", "Facts"))
        .child(seg(
            "mem-filter-preferences-b",
            "preferences",
            "Preferences",
        ))
        .child(seg("mem-filter-shared-b", "shared", "Shared"));
    el().key("mem-filter-b")
        .w_full()
        .h(36.0)
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .motion(motion::REFLOW)
        .child(pill_row.absolute(0.0, 0.0))
        .child(label_row.absolute(0.0, 0.0))
}

/// Gentle float for the Empty specimen's centred owner bot (B11):
/// y 0 -> -4 -> 0 over 2.4s, repeating (the blink Sequence pattern).
/// B19 clip gap (variant B only): normal-flow separation between the
/// flexible list area and the specimen box below it, tuned (tree-
/// verified) so the 1280x800 frame's hard clip lands just past the
/// hairline after fact #41 — that row fully visible incl. its bottom
/// line and hairline, #43 fully below the clip in its top padding,
/// no fade ghost, no mid-body cut. The specimen box follows in the
/// same root column flow; at taller heights the grow(1) list area
/// absorbs the extra height.
const MEM_B_CLIP_GAP_B: f32 = 58.0;

static FLOAT_BEATS_B: [Beat; 3] = [
    Beat::new(0.0).translate(0.0, 0.0),
    Beat::new(1.2).translate(0.0, -4.0),
    Beat::new(2.4).translate(0.0, 0.0),
];

/// States specimen box (B11/B16/B18, round-6 B19 restructure): the
/// four states are NOT part of the product page. A bordered specimen
/// box below the list area in normal root flow (hard-clipped above
/// it, never overlapping scroll content) holds four mini frames;
/// each frame shows the list area *replaced* by that state (Empty /
/// No results / Error / Loading), clearly labelled specimen, outside
/// the main list flow — the main list above stays a clean product
/// page. State buttons left-align to the frame padding (B11). Empty
/// centres the floating owner bot at the 56px hero token (B21: face +
/// 15/600 name mt12 + centred guide + centred action, one group;
/// avatar breathe/blink + the float sequence above). Loading is
/// real-row-shaped skeleton bars (72x24
/// chip bar, meta bar, body bars, bottom bar) at SURFACE2 pulsing on
/// LoopSpec::opacity .fps(30) (B16/B18; Rune holds loops under
/// reduced motion, so the same frame is the static RM specimen).
/// Clear/Retry/Go to chat stay wired toggles (B10). The box header
/// also carries the labelled focused-search pill frame (B18), whose
/// press toggles the main search pill's focus step.
fn b_states_specimen_b(s: &State, bot_name: &str) -> El {
    let chat_done = s.expanded.contains("varmem:chat");
    let clear_done = s.expanded.contains("varmem:clear");
    let retry_done = s.expanded.contains("varmem:retry");
    // Owner bot face at hero size for the Empty frame (identity §2 +
    // B21: the one 56px hero token, same float sequence at the new size).
    let bot_id_s = s.display_bot();
    let bot_id_s = if bot_id_s.is_empty() {
        "default".to_string()
    } else {
        bot_id_s
    };
    let face56 = match s.bot(&bot_id_s) {
        Some(b) => avatar(b, 56.0, 0, false),
        None => el()
            .key("mem-state-empty-face-fallback-b")
            .size(56.0, 56.0)
            .radius(28.0)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER2)),
    };
    let face_float = el()
        .key("mem-state-empty-face-float-b")
        .size(56.0, 56.0)
        .sequence(Sequence::new(&FLOAT_BEATS_B).repeating())
        .child(face56);
    // Skeleton bar (B16/B18): SURFACE2, opacity pulse paced at fps30
    // so it self-wakes and keeps moving; phase offsets wave down rows.
    let bar = |key: &str, width: Option<f32>, height: f32, phase: f64| {
        let mut b = el()
            .key(key.to_string())
            .h(height)
            .radius(height / 2.0)
            .fill(c(SURFACE2))
            .looping(LoopSpec::opacity(1.6, phase, 0.55, 1.0).fps(30.0));
        b = match width {
            Some(w) => b.w(w),
            None => b.w_full(),
        };
        b
    };
    let tile = |key: &str, label: &str, alert: bool, search: bool, content: El| {
        let mut head = row().key(format!("{key}-head")).gap(8.0).center_y();
        if alert {
            head = head.child(
                el().key(format!("{key}-dot"))
                    .size(8.0, 8.0)
                    .radius(4.0)
                    .fill(c(RED))
                    .looping(LoopSpec::opacity(1.1, 0.0, 0.3, 1.0).fps(30.0)),
            );
        }
        if search {
            head = head.child(search_icon_b(&format!("{key}-searchicon")));
        }
        head = head.child(
            text(label.to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT3))
                .shrink(),
        );
        col()
            .key(key.to_string())
            .grow(1.0)
            .shrink()
            .min_w(150.0)
            .px(10.0)
            .py(10.0)
            .gap(8.0)
            .radius(12.0)
            .fill(c(APP_BG))
            .border(1.0, c(BORDER2))
            .motion(motion::SNAP)
            .child(head)
            .child(
                el().key(format!("{key}-rule"))
                    .w_full()
                    .h(1.0)
                    .fill(c(BORDER)),
            )
            .child(content)
    };
    let chat_key = "varmem:chat".to_string();
    let empty_body = col()
        .key("mem-state-empty-b")
        .w_full()
        .gap(6.0)
        .child(
            row()
                .key("mem-state-empty-face-row-b")
                .w_full()
                .center()
                .child(face_float),
        )
        .child(
            // B21: name 15/600 with mt12 under the hero (col gap 6 +
            // this row's mt 6), centred with the face above it.
            row()
                .key("mem-state-empty-name-row-b")
                .w_full()
                .mt(6.0)
                .center()
                .child(
                    text(bot_name.to_string())
                        .font(body(15.0, 600.0))
                        .color(c(TEXT))
                        .shrink(),
                ),
        )
        // B21: guide centred under the bot (centred wrapped block at
        // the tile text width), not left-aligned to the tile edge.
        .child(wrap_text_centered_b(
            "mem-state-empty-text-b".to_string(),
            &format!(
                "No facts yet \u{2014} ask {bot_name} to remember something and it lands here."
            ),
            c(TEXT3),
            body(13.0, 400.0),
        ))
        .child(
            // B21: the action centres with the face+name+guide group so
            // the tile reads as one centred empty state.
            row()
                .key("mem-state-empty-btnrow-b")
                .w_full()
                .center()
                .child(quiet_button(
                    "mem-state-chat-b".to_string(),
                    if chat_done {
                        "Chat opened"
                    } else {
                        "Go to chat"
                    },
                    c(TEXT2),
                    false,
                    move |st: &mut State| toggle_key_b(st, &chat_key),
                )),
        );
    let clear_key = "varmem:clear".to_string();
    let noresults_body = col()
        .key("mem-state-noresults-b")
        .w_full()
        .gap(6.0)
        .child(wrap_text(
            "mem-state-noresults-text-b".to_string(),
            if clear_done {
                "Search cleared \u{2014} showing all facts."
            } else {
                "No results for \u{201c}shameel\u{201d}."
            },
            if clear_done { c(TEXT3) } else { c(TEXT2) },
            body(13.0, 400.0),
        ))
        .child(
            row()
                .key("mem-state-noresults-btnrow-b")
                .w_full()
                .justify_start()
                .child(quiet_button(
                    "mem-state-clear-b".to_string(),
                    if clear_done {
                        "Undo clear"
                    } else {
                        "Clear search"
                    },
                    c(TEXT2),
                    false,
                    move |st: &mut State| toggle_key_b(st, &clear_key),
                )),
        );
    let retry_key = "varmem:retry".to_string();
    let error_body = col()
        .key("mem-state-error-b")
        .w_full()
        .gap(6.0)
        .child(wrap_text(
            "mem-state-error-text-b".to_string(),
            if retry_done {
                "Memories loaded."
            } else {
                "Couldn't load memories."
            },
            if retry_done { c(TEXT3) } else { c(TEXT2) },
            body(13.0, 400.0),
        ))
        .child(wrap_text(
            "mem-state-error-sub-b".to_string(),
            if retry_done {
                "Showing everything again."
            } else {
                "Nothing was changed. Try again."
            },
            c(TEXT3),
            body(13.0, 400.0),
        ))
        .child(
            row()
                .key("mem-state-error-btnrow-b")
                .w_full()
                .justify_start()
                .child(quiet_button(
                    "mem-state-retry-b".to_string(),
                    if retry_done { "Loaded" } else { "Retry" },
                    c(TEXT2),
                    false,
                    move |st: &mut State| toggle_key_b(st, &retry_key),
                )),
        );
    // B16: skeleton rows in the real row's shape (72x24 chip bar +
    // meta bar / two body bars / bottom bar) at SURFACE2 on APP_BG,
    // pulsing via the bar helper's fps30 opacity loop (B18).
    let skeleton_row = |suffix: &str, phase: f64, with_bottom: bool| {
        let mut r = col()
            .key(format!("mem-skel-row-{suffix}-b"))
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .key(format!("mem-skel-meta-row-{suffix}-b"))
                    .gap(8.0)
                    .center_y()
                    .child(bar(
                        &format!("mem-skel-chip-{suffix}-b"),
                        Some(72.0),
                        24.0,
                        phase,
                    ))
                    .child(bar(
                        &format!("mem-skel-meta-{suffix}-b"),
                        Some(56.0),
                        10.0,
                        phase,
                    )),
            )
            .child(bar(
                &format!("mem-skel-body1-{suffix}-b"),
                None,
                12.0,
                phase,
            ))
            .child(bar(
                &format!("mem-skel-body2-{suffix}-b"),
                Some(120.0),
                12.0,
                phase,
            ));
        if with_bottom {
            r = r.child(bar(
                &format!("mem-skel-bottom-{suffix}-b"),
                Some(72.0),
                10.0,
                phase,
            ));
        }
        r
    };
    let loading_body = col()
        .key("mem-state-loading-b")
        .w_full()
        .gap(8.0)
        .child(skeleton_row("1", 0.0, true))
        .child(
            el().key("mem-skel-hairline-b")
                .w_full()
                .h(1.0)
                .fill(c(BORDER)),
        )
        .child(skeleton_row("2", 0.4, false));
    // Labelled focused-search frame (B18): same pill anatomy as the
    // header search, shown in its focused step (TEXT ring on
    // BUBBLE_BOT, motion SNAP). Pressing it toggles the main pill.
    let focus_toggle2 = "varmem:searchfocus".to_string();
    let focused_pill = row()
        .key("mem-search-focused-specimen-b")
        .role("button")
        .label("Search facts, focused frame")
        .w(200.0)
        .shrink()
        .min_w(0.0)
        .h(34.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(17.0)
        .fill(c(BUBBLE_BOT))
        .border(1.5, c(TEXT))
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| toggle_key_b(st, &focus_toggle2))
        .child(search_icon_b("mem-search-icon-focused-b"))
        .child(
            text("Search facts")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
        );
    col()
        .key("mem-states-specimen-b")
        .w_full()
        .max_w(980.0)
        .px(24.0)
        .py(10.0)
        .child(
            col()
                .key("mem-states-box-b")
                .w_full()
                .radius(12.0)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER2))
                .px(12.0)
                .py(10.0)
                .gap(10.0)
                .motion(motion::SNAP)
                .child(
                    row()
                        .key("mem-states-box-head-b")
                        .w_full()
                        .flex_wrap()
                        .gap(12.0)
                        .center_y()
                        .child(
                            col()
                                .key("mem-states-box-headcol-b")
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text("State frames \u{2014} specimen only")
                                        .font(body(13.0, 600.0))
                                        .color(c(TEXT2))
                                        .shrink(),
                                )
                                .child(wrap_text(
                                    "mem-states-box-sub-b".to_string(),
                                    "Each frame replaces the list in the real page \u{b7} pill at right shows search focused",
                                    c(TEXT3),
                                    body(13.0, 400.0),
                                )),
                        )
                        .child(focused_pill),
                )
                .child(
                    row()
                        .key("mem-states-frames-b")
                        .w_full()
                        .flex_wrap()
                        .gap(12.0)
                        .child(tile(
                            "mem-state-empty-tile-b",
                            "Empty",
                            false,
                            false,
                            empty_body,
                        ))
                        .child(tile(
                            "mem-state-noresults-tile-b",
                            "No results",
                            false,
                            true,
                            noresults_body,
                        ))
                        .child(tile(
                            "mem-state-error-tile-b",
                            "Error",
                            true,
                            false,
                            error_body,
                        ))
                        .child(tile(
                            "mem-state-loading-tile-b",
                            "Loading",
                            false,
                            false,
                            loading_body,
                        )),
                ),
        )
}

/// Variant B row states (round 4, B10): specimen defaults folded into
/// the render — #42 expanded, #7 forgotten, everything else collapsed —
/// each flipped by its `varmem:*` toggle key in `s.expanded`.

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
/// Reduce Motion to the transition itself. The row container carries
/// `motion::REFLOW` so Show all/less height changes and the
/// Forget/Undo bottom-line swap reflow smoothly instead of jumping;
/// the bottom line itself enters on `enter_snap` (B18).
/// Wiring (B10): Show all/less, Make shared/private and Forget/Undo all
/// toggle `varmem:*` keys. Reveal (B12, honest interim): the kit has
/// per-button `hover_fill` but no group-hover callback (main.rs: "no
/// per-element hover state in the view"), so true hover reveal cannot
/// be wired in this harness and is NOT faked with a dimmed specimen.
/// Instead Share/Forget render only while the row is revealed —
/// pressing the row's meta line or body toggles `varmem:reveal:<id>`
/// exclusively (revealing one row hides the others, like moving
/// focus; #42 specimen defaults revealed so one frame shows both
/// states), and a revealed row carries the SURFACE focused fill. Show
/// all/less stays pinned whenever the row can expand/collapse and
/// Undo stays pinned on forgotten rows (identity §4/OQ2); real
/// group hover/focus reveal remains build debt (B12/B20).
fn row_b(s: &State, f: &Fact, idx: usize) -> El {
    let showall_key = format!("varmem:showall:{}", f.id);
    let forget_key = format!("varmem:forget:{}", f.id);
    let priv_key = format!("varmem:priv:{}", f.id);
    let expanded_toggled = s.expanded.contains(&showall_key);
    let is_expanded = (f.id == 42) ^ expanded_toggled;
    // B12 specimen default: #42 starts revealed (like its expanded
    // default) so the snap shows revealed + hidden rows side by side;
    // pressing meta/body flips it exclusively (see the fn doc above).
    let actions_revealed = actions_revealed_b(s, f.id);
    let forgotten = (f.id == 7) ^ s.expanded.contains(&forget_key);
    let shared_now = effective_shared_b(s, f);
    // B9 type lock: body 14/400 lh 1.5 via the `body()` token; meta and
    // actions are caption 13px.
    let style = body(14.0, 400.0);
    // Every row passes through the same width-derived 3-line budget;
    // the toggle appears when the budget cuts, the row is expanded, or
    // its toggle was pressed (#42 specimen stays reversible).
    let clamped = clamp_chars(f.body, clamp_budget_chars(14.0));
    let is_clamped = clamped.chars().count() < f.body.chars().count();
    let shown = if is_expanded || !is_clamped {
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
    // B12: pressing the meta line toggles this row's revealed state
    // (the harness stand-in for hover/focus-within; no group-hover
    // callback exists — see the fn doc). The body press below does
    // the same, so most of the row toggles; the bottom-line buttons
    // keep their own presses.
    let fid = f.id;
    let mut meta = row()
        .key(format!("fact-meta-b/{}", f.id))
        .w_full()
        .flex_wrap()
        .gap(0.0)
        .center_y()
        .on_press(move |st: &mut State| toggle_actions_revealed_b(st, fid))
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
    if !forgotten && shared_now {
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
        .center_y()
        // B18: bottom line enters on enter_snap so the Forget -> Undo
        // swap (and row mount) fades/slides instead of cutting.
        .transition(enter_snap());
    if forgotten {
        // B1/B10/B13: the fact prints once, muted, in the body above.
        // This line is only "Forgotten" + Undo wired to the same forget
        // toggle, so Undo restores the row. Undo is a neutral raised
        // pill (SURFACE2 fill, TEXT label) — no saturated text spend.
        let undo_key = forget_key.clone();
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
                c(TEXT),
                true,
                move |st: &mut State| toggle_key_b(st, &undo_key),
            ));
    } else {
        let priv_toggle = priv_key.clone();
        let forget_toggle = forget_key.clone();
        // B12: Share/Forget exist only while the row is revealed —
        // absent (never dimmed) when hidden, so this is a real
        // toggle specimen, not a hover fake. Show all/less below
        // stays pinned in both states (identity §4/OQ2).
        let mut actions = row()
            .key(format!("fact-actions-b/{}", f.id))
            .gap(8.0)
            .center_y();
        if actions_revealed {
            actions = actions
                .child(quiet_button(
                    format!("fact-share-b/{}", f.id),
                    if shared_now {
                        "Make private"
                    } else {
                        "Make shared"
                    },
                    c(TEXT2),
                    false,
                    move |st: &mut State| toggle_key_b(st, &priv_toggle),
                ))
                .child(el().key(format!("fact-share-gap-b/{}", f.id)).w(8.0))
                .child(quiet_button(
                    format!("fact-forget-b/{}", f.id),
                    "Forget",
                    c(TEXT3),
                    false,
                    move |st: &mut State| toggle_key_b(st, &forget_toggle),
                ));
        }
        if is_clamped || is_expanded || expanded_toggled {
            let showall_toggle = showall_key.clone();
            actions = actions.child(quiet_button(
                format!("fact-showtoggle-b/{}", f.id),
                if is_expanded { "Show less" } else { "Show all" },
                c(TEXT3),
                false,
                move |st: &mut State| toggle_key_b(st, &showall_toggle),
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

    // B12: the body press toggles reveal too (same exclusive toggle
    // as the meta press above); bottom-line buttons keep their own.
    let mut row_el = col()
        .key(format!("fact-b/{}", f.id))
        .w_full()
        .py(12.0)
        .gap(8.0)
        // B18: REFLOW (not SNAP) so Show all/less layout/height
        // changes animate; the enter stagger token is unchanged.
        .motion(motion::REFLOW)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(idx as f32 * 0.03)
        .child(meta)
        .child(
            wrap_text(
                format!("fact-text-b/{}", f.id),
                &shown,
                if forgotten { c(MUTED) } else { c(TEXT) },
                style,
            )
            .on_press(move |st: &mut State| toggle_actions_revealed_b(st, fid)),
        )
        .child(bottom);
    // B12 focused-row state: a revealed row carries one surface step
    // (SURFACE fill, row radius) so focus-within reads at a glance;
    // hidden rows keep the borderless hairline anatomy unchanged.
    if actions_revealed {
        row_el = row_el.fill(c(SURFACE)).radius(10.0);
    }
    row_el
}

pub fn variant_memory(s: &State, which: u8) -> El {
    let facts = demo_facts();
    // B-only owner name for the states-specimen copy. The header face
    // resolves the wot's own ACCENTS entry inside `avatar()`; no other
    // element spends it (B13: Undo is neutral now).
    let owner_name_b = if which == 2 {
        let bot_id_b = s.display_bot();
        let bot_id_b = if bot_id_b.is_empty() {
            "default".to_string()
        } else {
            bot_id_b
        };
        s.bot(&bot_id_b)
            .map(|b| prettify(&b.id))
            .unwrap_or_else(|| prettify(&bot_id_b))
    } else {
        String::new()
    };
    let segment_b = if which == 2 {
        selected_segment_b(s)
    } else {
        "all"
    };

    let mut list = col()
        .key(if which == 1 {
            "mem-cards-a"
        } else {
            "mem-rows-b"
        })
        .w_full()
        .gap(if which == 1 { 12.0 } else { 0.0 });
    let mut shown_b = 0usize;
    for (i, f) in facts.iter().enumerate() {
        if which == 1 {
            list = list.child(card_a(f, i));
        } else {
            // B10: the wired segment filters the list (by kind, or by
            // effective shared state so Make private leaves the Shared
            // view). Default All facts shows every round-3 specimen.
            let show_row = match segment_b {
                "facts" => f.kind == "fact",
                "preferences" => f.kind == "preference",
                "shared" => effective_shared_b(s, f),
                _ => true,
            };
            if !show_row {
                continue;
            }
            if shown_b > 0 {
                list = list.child(
                    el().key(format!("fact-hairline/{}", f.id))
                        .w_full()
                        .h(1.0)
                        .fill(c(BORDER)),
                );
            }
            // Specimen defaults in one snap (row_b folds them in):
            // #43 collapsed/clamped, #42 expanded, #7 forgotten.
            list = list.child(row_b(s, f, shown_b));
            shown_b += 1;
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
        // Round-5 order (B11): clean product page only — header,
        // filter, facts list. The four state frames live in the
        // bordered specimen box docked below the scroll area,
        // outside this list flow.
        page = page.child(b_segmented_filter_b(s));
    }
    page = page.child(list);
    // B19 (variant B only): the list area is the root column's flexible
    // child with a HARD clip at its box boundary — no scroll-edge fade
    // in this frame, so no row ghosts through the boundary. A tuned
    // normal-flow gap (`MEM_B_CLIP_GAP_B`) puts that boundary on the
    // hairline after #41 at 800px, and the state-frames specimen box
    // sits below the list area in the same flow (never docked over
    // scroll content). Variant A keeps its fade and flow unchanged.
    let mut mem_scroll = col()
        .key("mem-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if which != 2 {
        mem_scroll = mem_scroll.scroll_edge_fade(16.0);
    }
    let mut root = col()
        .key("variant-memory")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(mem_scroll.child(page));
    if which == 2 {
        root = root
            .child(el().key("mem-list-clip-gap-b").w_full().h(MEM_B_CLIP_GAP_B))
            .child(b_states_specimen_b(s, &owner_name_b));
    }
    root
}
