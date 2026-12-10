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
        .child(text(label.to_string()).font(body(12.0, 500.0)).color(fg))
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

/// Variant B: borderless row, hairline-separated. One muted meta line on
/// top (kind / stars / #id / Shared / hashtags, wrapping via spans),
/// fact text below at tighter leading, quiet text actions at the row end.
fn row_b(f: &Fact, _idx: usize, longest: bool) -> El {
    let (star_glyphs, star_color) = stars(f.importance);
    let style = rune::TextStyle::new(13.5, 400.0).lh(13.5 * 1.38);
    let shown = if longest {
        clamp_chars(f.body, 330)
    } else {
        f.body.to_string()
    };

    let mut meta = row()
        .key(format!("fact-meta-b/{}", f.id))
        .w_full()
        .flex_wrap()
        .gap(0.0);
    let seg = |key: String, txt: String, fg: Color, wt: f32| {
        text(txt).key(key).font(body(11.5, wt)).color(fg).shrink()
    };
    meta = meta
        .child(seg(
            format!("fact-kind-b/{}", f.id),
            f.kind.to_string(),
            c(TEXT2),
            600.0,
        ))
        .child(seg(
            format!("fact-sep1/{}", f.id),
            " · ".to_string(),
            c(MUTED),
            400.0,
        ))
        .child(seg(
            format!("fact-stars-b/{}", f.id),
            star_glyphs,
            c(star_color),
            400.0,
        ))
        .child(seg(
            format!("fact-sep2/{}", f.id),
            " · ".to_string(),
            c(MUTED),
            400.0,
        ))
        .child(seg(
            format!("fact-id-b/{}", f.id),
            format!("#{}", f.id),
            c(MUTED),
            400.0,
        ));
    if f.shared {
        meta = meta
            .child(seg(
                format!("fact-sep3/{}", f.id),
                " · ".to_string(),
                c(MUTED),
                400.0,
            ))
            .child(seg(
                format!("fact-shared-b/{}", f.id),
                "Shared".to_string(),
                c(GREEN_OK),
                600.0,
            ));
    }
    meta = meta
        .child(seg(
            format!("fact-sep4/{}", f.id),
            " · ".to_string(),
            c(MUTED),
            400.0,
        ))
        .child(seg(
            format!("fact-tags-b/{}", f.id),
            hashtags(f),
            c(TEXT3),
            400.0,
        ));

    let mut bottom = row()
        .key(format!("fact-bottom-b/{}", f.id))
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y()
        .child(
            text(format!("used \u{d7}{} · learned {}", f.used, f.learned))
                .key(format!("fact-used-b/{}", f.id))
                .font(body(11.5, 400.0))
                .color(c(MUTED))
                .shrink(),
        )
        .child(quiet_button(
            format!("fact-share-b/{}", f.id),
            if f.shared { "Make private" } else { "Share" },
            c(TEXT3),
        ))
        .child(quiet_button(
            format!("fact-forget-b/{}", f.id),
            "Forget",
            c(TEXT3),
        ));
    if longest && shown.len() < f.body.len() {
        bottom = bottom.child(quiet_button(
            format!("fact-showall-b/{}", f.id),
            "Show all",
            c(TEXT3),
        ));
    }

    col()
        .key(format!("fact-b/{}", f.id))
        .w_full()
        .py(12.0)
        .gap(6.0)
        .child(meta)
        .child(wrap_text(
            format!("fact-text-b/{}", f.id),
            &shown,
            c(TEXT),
            style,
        ))
        .child(bottom)
}

pub fn variant_memory(s: &State, which: u8) -> El {
    let facts = demo_facts();
    let longest_idx = facts
        .iter()
        .enumerate()
        .max_by_key(|(_, f)| f.body.chars().count())
        .map(|(i, _)| i)
        .unwrap_or(0);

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
            list = list.child(row_b(f, i, i == longest_idx));
        }
    }

    let page = col()
        .key("page-width")
        .w_full()
        .max_w(980.0)
        .px(24.0)
        .py(20.0)
        .gap(14.0)
        .child(header(s, which))
        .child(list);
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
