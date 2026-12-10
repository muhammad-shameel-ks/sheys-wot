//! Variant-messages designer file: scenes `variant-messages-a|b|c`
//! (`which` = 1|2|3). Owns the whole root element for those scenes.
//!
//! The bug these scenes design against (desktop-code-audit §4): a message
//! relayed from another wot arrives as a plain user turn and renders as a
//! right-aligned white user bubble. In all three variants the relay is
//! unmistakably *not* the user: it is left/centred, bubble-free or softly
//! carded, and carries a provenance signature — a "↩" glyph plus the sender
//! name — that stays the same across variants so the eventual winner keeps
//! one recognisable "someone else said this" mark.
//!
//! Wrapping: every body uses `rich_text` / `markdown::render_inline`, whose
//! rows are `flex_wrap` word spans (audit §1: plain `text().w_full()` measures
//! at intrinsic single-line width and runs past the box). Every container is
//! also capped (`max_w`) inside the centred transcript column, so the long
//! user message wraps inside its pill instead of past the right edge.
//!
//! Motion: message containers carry `enter_rise()` and *no*
//! `enter_in_instant()` (audit §3: that call mounts elements at their final
//! state and kills the enter transition). The thinking orbit below copies
//! `main.rs::thinking_row`'s loop math but drops its `enter_in_instant()`.

use super::*;

// ---------------------------------------------------------------- helpers

/// The one accent for these variants (existing token only): teal, `ACCENTS[0]`.
fn vm_accent() -> &'static str {
    ACCENTS[0].0
}

/// Small round sender dot with the sender's initial. One accent, no face
/// loops: identity here is the initial + name, not a second colour system.
fn vm_sender_dot(key: &str, name: &str, size: f32) -> El {
    let initial = name
        .chars()
        .next()
        .map(|ch| ch.to_string())
        .unwrap_or_else(|| "?".to_string());
    el().key(key.to_string())
        .size(size, size)
        .radius(size / 2.0)
        .fill(c(vm_accent()))
        .center()
        .shrink()
        .child(
            text(initial)
                .font(body(size * 0.52, 700.0))
                .color(c("#0a0a0a")),
        )
}

/// A wrapping paragraph row from (text, bold) segments: word spans in a
/// `flex_wrap` row, the same mechanism as `rich_text`/`render_inline`.
fn vm_para(key: &str, segments: &[(&str, bool)], color: Color, size: f32) -> El {
    let mut out = row().key(key.to_string()).w_full().flex_wrap().gap(0.0);
    for (seg, bold) in segments {
        let weight = if *bold { 700.0 } else { 400.0 };
        for word in seg.split_inclusive(' ') {
            out = out.child(
                text(word.to_string())
                    .font(body(size, weight))
                    .color(color)
                    .shrink(),
            );
        }
    }
    out
}

/// The relayed-text content, identical in every variant.
const BOB_TEXT: &str = "Morning, nothing blocking on my side, the queue is clear. Ping me if something needs a second pair of hands.";

/// User: compact right pill (Grok consumer chat), wrapping inside the pill.
fn vm_user(key: &str, txt: &str) -> El {
    row()
        .key(format!("{key}-row"))
        .w_full()
        .justify_end()
        .child(
            col()
                .key(key.to_string())
                .radius(20.0)
                .fill(c("#f5f5f5"))
                .px(16.0)
                .py(10.0)
                .max_w(540.0)
                .motion(motion::MORPH)
                .transition(enter_rise())
                .child(markdown::render_inline(
                    txt,
                    c("#111111"),
                    body(15.0, 400.0),
                )),
        )
}

/// Wot reply: bubble-free left text with a bold lead-in and a list.
fn vm_wot_reply(key: &str) -> El {
    let mut list = col().key(format!("{key}-list")).w_full().gap(4.0);
    for (i, item) in [
        "Queued messages now survive a stop instead of being refused",
        "Long tool output shakes free before it can bloat the prompt",
        "Settings stays pinned at the foot of the sidebar however long the chat list grows",
    ]
    .iter()
    .enumerate()
    {
        list = list.child(
            row()
                .key(format!("{key}-li{i}"))
                .w_full()
                .gap(8.0)
                .child(
                    text("\u{2022}".to_string())
                        .key(format!("{key}-dot{i}"))
                        .font(body(15.0, 700.0))
                        .color(c(vm_accent()))
                        .shrink(),
                )
                .child(markdown::render_inline(item, c(TEXT), body(15.0, 400.0))),
        );
    }
    col()
        .key(key.to_string())
        .w_full()
        .max_w(640.0)
        .gap(8.0)
        .transition(enter_rise())
        .child(vm_para(
            &format!("{key}-lead"),
            &[
                ("Shipped this week:", true),
                (
                    " the queue fix landed Monday, and compaction now shakes old tool output free before it ever needs a model summary.",
                    false,
                ),
            ],
            c(TEXT),
            15.0,
        ))
        .child(list)
        .child(
            text("Worked 14s · read the release notes and the migration log".to_string())
                .key(format!("{key}-meta"))
                .font(body(12.0, 400.0))
                .color(c(MUTED))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

/// A-only wot reply: M5 bullet is dot + trailing space then text (the row
/// gap alone rendered as touching in the round-1 snap), M9 bullet neutral
/// `TEXT3`, M7 meta 13px `TEXT3`. B/C keep `vm_wot_reply` unchanged.
fn vm_wot_reply_a(key: &str) -> El {
    let mut list = col().key(format!("{key}-list")).w_full().gap(3.0);
    for (i, item) in [
        "Queued messages now survive a stop instead of being refused",
        "Long tool output shakes free before it can bloat the prompt",
        "Settings stays pinned at the foot of the sidebar however long the chat list grows",
    ]
    .iter()
    .enumerate()
    {
        list = list.child(
            row()
                .key(format!("{key}-li{i}"))
                .w_full()
                .gap(8.0)
                .child(
                    text("• ".to_string())
                        .key(format!("{key}-dot{i}"))
                        .font(body(15.0, 700.0))
                        .color(c(TEXT3))
                        .shrink(),
                )
                .child(markdown::render_inline(item, c(TEXT), body(15.0, 400.0))),
        );
    }
    col()
        .key(key.to_string())
        .w_full()
        .max_w(640.0)
        .gap(6.0)
        .transition(enter_rise())
        .child(vm_para(
            &format!("{key}-lead"),
            &[
                ("Shipped this week:", true),
                (
                    " the queue fix landed Monday, and compaction now shakes old tool output free before it ever needs a model summary.",
                    false,
                ),
            ],
            c(TEXT),
            15.0,
        ))
        .child(list)
        .child(
            text("Worked 14s · read the release notes and the migration log".to_string())
                .key(format!("{key}-meta"))
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

/// Thinking row: the existing orbit from `main.rs::thinking_row`, without
/// its `enter_in_instant()` so the enter transition can actually play.
/// Changing status text (not a bare spinner) per shey states.md.
fn vm_thinking(key: &str, verb: &str) -> El {
    let accent = c(vm_accent());
    let dots: [f32; 3] = [
        -std::f32::consts::FRAC_PI_2,
        std::f32::consts::FRAC_PI_6,
        std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_6,
    ];
    let mut orbit = el()
        .key(format!("{key}-orbit-rot"))
        .size(22.0, 22.0)
        .absolute(0.0, 0.0)
        .looping(LoopSpec::rotation(1.4));
    for (i, a) in dots.iter().enumerate() {
        let x = 11.0 + 7.5 * a.cos() - 2.0;
        let y = 11.0 + 7.5 * a.sin() - 2.0;
        orbit = orbit.child(
            el().key(format!("{key}-orbit-dot-{i}"))
                .absolute(x, y)
                .size(4.0, 4.0)
                .radius(2.0)
                .fill(accent),
        );
    }
    let box_el = el()
        .key(format!("{key}-orbit"))
        .size(22.0, 22.0)
        .shrink()
        .child(orbit)
        .child(
            el().key(format!("{key}-orbit-core"))
                .absolute(8.5, 8.5)
                .size(5.0, 5.0)
                .radius(2.5)
                .fill(accent)
                .looping(LoopSpec::scale(1.4, 0.0, 0.85, 1.12)),
        );
    row()
        .key(key.to_string())
        .w_full()
        .gap(10.0)
        .center_y()
        .transition(enter_rise())
        .child(box_el)
        .child(
            col()
                .key(format!("{key}-words"))
                .gap(2.0)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(verb.to_string())
                        .font(body(13.0, 500.0))
                        .color(c(TEXT3))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    text("Thought · a few seconds".to_string())
                        .font(body(12.0, 400.0))
                        .color(c(MUTED))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        )
}

/// A-only thinking row (M3/M7): single line, live verb + counting elapsed
/// ("Checking the three indexes · 12s", a >10s specimen). Production source
/// is the run's status event — the current action in plain words from the
/// daemon/agent loop, never raw tool output (M3/OQ3); this specimen shows
/// the long-wait form. Orbit motion kept (transform loops only), and no
/// `enter_in_instant()` on any animated element in this branch.
fn vm_thinking_a(key: &str, verb: &str) -> El {
    let accent = c(vm_accent());
    let dots: [f32; 3] = [
        -std::f32::consts::FRAC_PI_2,
        std::f32::consts::FRAC_PI_6,
        std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_6,
    ];
    let mut orbit = el()
        .key(format!("{key}-orbit-rot"))
        .size(22.0, 22.0)
        .absolute(0.0, 0.0)
        .looping(LoopSpec::rotation(1.4));
    for (i, a) in dots.iter().enumerate() {
        let x = 11.0 + 7.5 * a.cos() - 2.0;
        let y = 11.0 + 7.5 * a.sin() - 2.0;
        orbit = orbit.child(
            el().key(format!("{key}-orbit-dot-{i}"))
                .absolute(x, y)
                .size(4.0, 4.0)
                .radius(2.0)
                .fill(accent),
        );
    }
    let box_el = el()
        .key(format!("{key}-orbit"))
        .size(22.0, 22.0)
        .shrink()
        .child(orbit)
        .child(
            el().key(format!("{key}-orbit-core"))
                .absolute(8.5, 8.5)
                .size(5.0, 5.0)
                .radius(2.5)
                .fill(accent)
                .looping(LoopSpec::scale(1.4, 0.0, 0.85, 1.12)),
        );
    row()
        .key(key.to_string())
        .w_full()
        .gap(10.0)
        .center_y()
        .transition(enter_rise())
        .child(box_el)
        .child(
            text(verb.to_string())
                .key(format!("{key}-verb"))
                .font(body(13.5, 500.0))
                .color(c(TEXT2))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

// ------------------------------------------------------- other-wot treatments

/// A — centred notice: hairline divider, sender signature centred, then the
/// relayed text as a quiet left row. Never reads as the user's turn.
fn vm_bob_a() -> El {
    col()
        .key("vm-bob-a")
        .w_full()
        .gap(8.0)
        .transition(enter_rise())
        .child(
            row()
                .key("vm-bob-a-divider")
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    el().key("vm-bob-a-rule-l")
                        .grow(1.0)
                        .h(1.0)
                        .fill(c(BORDER2)),
                )
                .child(
                    row()
                        .key("vm-bob-a-sig")
                        .gap(7.0)
                        .center_y()
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text("\u{21a9}".to_string())
                                .font(body(12.0, 500.0))
                                .color(c(MUTED))
                                .shrink(),
                        )
                        .child(vm_sender_dot("vm-bob-a-dot", "bob", 18.0))
                        .child(
                            text("bob".to_string())
                                .font(body(12.5, 600.0))
                                .color(c(TEXT2))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            text("messaged you · 09:41".to_string())
                                .font(body(12.5, 400.0))
                                .color(c(TEXT3))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                )
                .child(
                    el().key("vm-bob-a-rule-r")
                        .grow(1.0)
                        .h(1.0)
                        .fill(c(BORDER2)),
                ),
        )
        .child(
            row()
                .key("vm-bob-a-body-row")
                .w_full()
                .justify_start()
                .child(
                    col()
                        .key("vm-bob-a-body")
                        .w_full()
                        .max_w(600.0)
                        .px(2.0)
                        .child(markdown::render_inline(
                            BOB_TEXT,
                            c(TEXT2),
                            body(14.5, 400.0),
                        )),
                ),
        )
}

/// A-only second relay (M1/OQ1, brief specimen): a different bot (mara)
/// under the same centred divider, long body clamped at a word boundary to
/// ~2 lines at 600px with a muted "Show more" affordance. Production budget
/// per M1 is 3 measured lines with Show relay / Show less; the first bob
/// relay above stays full, unchanged.
fn vm_bob_a_long() -> El {
    let full = "Checked the nightly report against staging twice, and the index on orders(created_at, status) is the only safe drop before tonight's cut; the other two are still carrying the report reads, so leave those alone until the release window closes.";
    let mut shown = String::new();
    for word in full.split_inclusive(' ') {
        if shown.len() + word.len() > 132 {
            break;
        }
        shown.push_str(word);
    }
    let shown = format!("{}…", shown.trim_end());
    col()
        .key("vm-bob-a-long")
        .w_full()
        .gap(6.0)
        .transition(enter_rise())
        .child(
            row()
                .key("vm-bob-a-long-divider")
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    el().key("vm-bob-a-long-rule-l")
                        .grow(1.0)
                        .h(1.0)
                        .fill(c(BORDER2)),
                )
                .child(
                    row()
                        .key("vm-bob-a-long-sig")
                        .gap(7.0)
                        .center_y()
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text("↩".to_string())
                                .font(body(12.0, 500.0))
                                .color(c(MUTED))
                                .shrink(),
                        )
                        .child(vm_sender_dot("vm-bob-a-long-dot", "mara", 18.0))
                        .child(
                            text("mara".to_string())
                                .font(body(12.5, 600.0))
                                .color(c(TEXT2))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            text("messaged you · 09:47".to_string())
                                .font(body(12.5, 400.0))
                                .color(c(TEXT3))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                )
                .child(
                    el().key("vm-bob-a-long-rule-r")
                        .grow(1.0)
                        .h(1.0)
                        .fill(c(BORDER2)),
                ),
        )
        .child(
            row()
                .key("vm-bob-a-long-body-row")
                .w_full()
                .justify_start()
                .child(
                    col()
                        .key("vm-bob-a-long-body")
                        .w_full()
                        .max_w(600.0)
                        .px(2.0)
                        .child(markdown::render_inline(
                            shown.as_str(),
                            c(TEXT2),
                            body(14.5, 400.0),
                        )),
                ),
        )
        .child(
            row()
                .key("vm-bob-a-long-more-row")
                .w_full()
                .justify_start()
                .child(
                    el().key("vm-bob-a-long-showmore")
                        .role("button")
                        .label("Show more".to_string())
                        .press_scale(0.97)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .shrink()
                        .child(
                            text("Show more".to_string())
                                .font(body(12.5, 600.0))
                                .color(c(TEXT3)),
                        ),
                ),
        )
}

/// A relay stack: bob's full relay (unchanged) then mara's clamped relay.
fn vm_bob_a_stack() -> El {
    col()
        .key("vm-bob-a-stack")
        .w_full()
        .gap(12.0)
        .child(vm_bob_a())
        .child(vm_bob_a_long())
}

/// B — timeline row (Linear activity): small avatar, semibold sender name,
/// muted time, plain text below the name. No bubble, no card border.
fn vm_bob_b() -> El {
    row()
        .key("vm-bob-b")
        .w_full()
        .gap(10.0)
        .transition(enter_rise())
        .child(vm_sender_dot("vm-bob-b-dot", "bob", 26.0))
        .child(
            col()
                .key("vm-bob-b-main")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .key("vm-bob-b-head")
                        .w_full()
                        .flex_wrap()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text("\u{21a9} bob".to_string())
                                .font(body(13.5, 600.0))
                                .color(c(TEXT))
                                .shrink(),
                        )
                        .child(
                            text("messaged you".to_string())
                                .font(body(12.5, 400.0))
                                .color(c(TEXT3))
                                .shrink(),
                        )
                        .child(
                            text("09:41".to_string())
                                .font(body(12.0, 400.0))
                                .color(c(MUTED))
                                .shrink(),
                        ),
                )
                .child(markdown::render_inline(
                    BOB_TEXT,
                    c(TEXT2),
                    body(14.5, 400.0),
                )),
        )
}

/// C — labelled inline card (Grok Bot handoff): full-width subtle card, a
/// "@bob" sender chip plus "messaged you" on top, body text wrapped below.
fn vm_bob_c() -> El {
    col()
        .key("vm-bob-c")
        .w_full()
        .radius(14.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .transition(enter_rise())
        .child(
            row()
                .key("vm-bob-c-top")
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .center_y()
                .child(
                    text("\u{21a9}".to_string())
                        .font(body(12.5, 500.0))
                        .color(c(MUTED))
                        .shrink(),
                )
                .child(
                    el().key("vm-bob-c-chip")
                        .h(22.0)
                        .px(9.0)
                        .center()
                        .radius(11.0)
                        .fill(c(SURFACE2))
                        .border(1.0, c(BORDER3))
                        .shrink()
                        .child(
                            text("@bob".to_string())
                                .font(body(12.0, 600.0))
                                .color(c(TEXT)),
                        ),
                )
                .child(
                    text("messaged you · relayed into this chat · 09:41".to_string())
                        .font(body(12.5, 400.0))
                        .color(c(TEXT3))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        )
        .child(markdown::render_inline(
            BOB_TEXT,
            c(TEXT2),
            body(14.5, 400.0),
        ))
}

// ------------------------------------------------------------------- chrome

fn vm_header(suffix: &str, label: &str) -> El {
    row()
        .key(format!("vm-header-{suffix}"))
        .w_full()
        .h(56.0)
        .px(16.0)
        .gap(10.0)
        .center_y()
        .child(vm_sender_dot(
            &format!("vm-header-dot-{suffix}"),
            "shey",
            28.0,
        ))
        .child(
            col()
                .key(format!("vm-header-title-{suffix}"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text("Weekly release notes".to_string())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    text("shey · bob is in this chat too".to_string())
                        .font(body(12.0, 400.0))
                        .color(c(TEXT3))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        )
        .child(
            text(label.to_string())
                .font(body(12.0, 500.0))
                .color(c(MUTED))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

/// Composer: one pill, no `+` anywhere. Trailing slot only — a neutral mic
/// circle and the single filled primary (send, in the one accent).
fn vm_composer(s: &State, suffix: &str) -> El {
    let field = text_input(&s.draft, body(15.0, 400.0))
        .key(format!("vm-composer-field-{suffix}"))
        .label("Message shey".to_string())
        .placeholder("Message shey".to_string(), c(MUTED))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(44.0)
        .px(8.0)
        .on_edit(|st: &mut State| &mut st.draft)
        .on_submit(send_current);
    let mic = el()
        .key(format!("vm-composer-mic-{suffix}"))
        .role("button")
        .label("Voice input".to_string())
        .size(38.0, 38.0)
        .center()
        .radius(19.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .shrink()
        .press_scale(0.94)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .child(
            text("\u{25cf}".to_string())
                .font(body(11.0, 700.0))
                .color(c(TEXT3)),
        );
    let send = el()
        .key(format!("vm-composer-send-{suffix}"))
        .role("button")
        .label("Send".to_string())
        .size(38.0, 38.0)
        .center()
        .radius(19.0)
        .fill(c(vm_accent()))
        .shrink()
        .press_scale(0.92)
        .token_press_motion(motion::INSTANT, motion::POP)
        .on_press(|st: &mut State, tx: &mut Tx| send_current(st, tx))
        .child(
            text("\u{2191}".to_string())
                .font(body(17.0, 700.0))
                .color(c("#0a0a0a")),
        );
    col()
        .key(format!("vm-composer-zone-{suffix}"))
        .w_full()
        .px(24.0)
        .pb(16.0)
        .pt(8.0)
        .child(
            row()
                .key(format!("vm-composer-centre-{suffix}"))
                .w_full()
                .center()
                .child(
                    row()
                        .key(format!("vm-composer-bar-{suffix}"))
                        .w_full()
                        .max_w(720.0)
                        .h(56.0)
                        .px(8.0)
                        .gap(6.0)
                        .center_y()
                        .radius(28.0)
                        .fill(c(SURFACE))
                        .border(1.0, c(BORDER2))
                        .child(field)
                        .child(mic)
                        .child(send),
                ),
        )
}

// ---------------------------------------------------------- A composer slot

/// A-only composer specimens (M2/OQ2, M4): one trailing slot that swaps
/// Mic (empty+idle) → Send (text present) → Stop (running), Grok style, plus
/// the four chat-state tiles. Display specimens only; the live slot in
/// `vm_composer_a` is the Send state. Mic is drawn shapes (capsule + base),
/// never a dot glyph; every colour below is an existing `main.rs` token.
fn vm_a_slot_specimen(key: &str, kind: &str, label: &str) -> El {
    let (fill, glyph): (Color, El) = match kind {
        "mic" => (
            c(SURFACE2),
            col()
                .key(format!("{key}-mic"))
                .gap(1.0)
                .center()
                .child(
                    el().key(format!("{key}-mic-cap"))
                        .size(7.0, 12.0)
                        .radius(3.5)
                        .fill(c(TEXT3)),
                )
                .child(
                    el().key(format!("{key}-mic-base"))
                        .size(11.0, 2.0)
                        .radius(1.0)
                        .fill(c(TEXT3)),
                ),
        ),
        "stop" => (
            c(vm_accent()),
            el().key(format!("{key}-stop"))
                .size(11.0, 11.0)
                .radius(3.0)
                .fill(c(SURFACE)),
        ),
        _ => (
            c(vm_accent()),
            text("↑".to_string())
                .key(format!("{key}-send"))
                .font(body(14.0, 700.0))
                .color(c(SURFACE)),
        ),
    };
    let mut circle = el()
        .key(format!("{key}-circle"))
        .size(28.0, 28.0)
        .radius(14.0)
        .fill(fill)
        .center()
        .shrink()
        .child(glyph);
    if kind == "mic" {
        circle = circle.border(1.0, c(BORDER2));
    }
    col()
        .key(key.to_string())
        .gap(2.0)
        .center()
        .shrink()
        .child(circle)
        .child(
            text(label.to_string())
                .font(body(11.0, 500.0))
                .color(c(TEXT3))
                .shrink(),
        )
}

fn vm_a_state_tile(key: &str, label: &str, content: El) -> El {
    col()
        .key(key.to_string())
        .radius(10.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(8.0)
        .py(6.0)
        .gap(2.0)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text(label.to_string())
                .font(body(11.0, 600.0))
                .color(c(TEXT3))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(content)
}

/// Compact specimen row above the A composer: the three slot states, then
/// Empty / Streaming / Queued / Error tiles with muted labels (M4 a–c, e).
fn vm_states_strip_a() -> El {
    let streaming = row()
        .key("vm-a-state-streaming-row")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            text("Drafting the notes…".to_string())
                .font(body(11.0, 400.0))
                .color(c(TEXT2))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            el().key("vm-a-state-streaming-caret")
                .size(6.0, 12.0)
                .radius(1.0)
                .fill(c(vm_accent()))
                .shrink(),
        );
    let queued = row()
        .key("vm-a-state-queued-row")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(
            el().key("vm-a-state-queued-chip")
                .h(16.0)
                .px(6.0)
                .center()
                .radius(8.0)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER3))
                .shrink()
                .child(
                    text("Queued".to_string())
                        .font(body(10.0, 600.0))
                        .color(c(TEXT3)),
                ),
        )
        .child(
            text("Add staging numbers".to_string())
                .font(body(11.0, 400.0))
                .color(c(TEXT2))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    let error = row()
        .key("vm-a-state-error-row")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            text("Send failed ·".to_string())
                .font(body(11.0, 400.0))
                .color(c(TEXT2))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text("Retry".to_string())
                .key("vm-a-state-error-retry")
                .font(body(11.0, 600.0))
                .color(c(vm_accent()))
                .shrink(),
        );
    row().key("vm-a-specimens").w_full().center().child(
        row()
            .key("vm-a-specimens-inner")
            .w_full()
            .max_w(720.0)
            .gap(10.0)
            .center_y()
            .child(
                row()
                    .key("vm-a-slots")
                    .gap(8.0)
                    .center_y()
                    .shrink()
                    .child(vm_a_slot_specimen("vm-a-slot-mic", "mic", "Mic"))
                    .child(vm_a_slot_specimen("vm-a-slot-send", "send", "Send"))
                    .child(vm_a_slot_specimen("vm-a-slot-stop", "stop", "Stop")),
            )
            .child(
                el().key("vm-a-specimens-divider")
                    .size(1.0, 32.0)
                    .fill(c(BORDER2))
                    .shrink(),
            )
            .child(vm_a_state_tile(
                "vm-a-state-empty",
                "Empty",
                text("Message shey to start".to_string())
                    .font(body(11.0, 400.0))
                    .color(c(TEXT2))
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            ))
            .child(vm_a_state_tile(
                "vm-a-state-streaming",
                "Streaming",
                streaming,
            ))
            .child(vm_a_state_tile("vm-a-state-queued", "Queued", queued))
            .child(vm_a_state_tile("vm-a-state-error", "Error", error)),
    )
}

/// A-only composer (M2/OQ2): ONE trailing slot button only, showing the
/// Send state; no plus, no mic beside it. Press feedback 0.97 (M6).
fn vm_composer_a(s: &State) -> El {
    let field = text_input(&s.draft, body(15.0, 400.0))
        .key("vm-a-composer-field")
        .label("Message shey".to_string())
        .placeholder("Message shey".to_string(), c(MUTED))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(44.0)
        .px(8.0)
        .on_edit(|st: &mut State| &mut st.draft)
        .on_submit(send_current);
    let slot = el()
        .key("vm-a-composer-slot")
        .role("button")
        .label("Send".to_string())
        .size(38.0, 38.0)
        .center()
        .radius(19.0)
        .fill(c(vm_accent()))
        .shrink()
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .on_press(|st: &mut State, tx: &mut Tx| send_current(st, tx))
        .child(
            text("↑".to_string())
                .font(body(17.0, 700.0))
                .color(c(SURFACE)),
        );
    col()
        .key("vm-a-composer-zone")
        .w_full()
        .px(24.0)
        .pb(10.0)
        .pt(6.0)
        .gap(8.0)
        .child(vm_states_strip_a())
        .child(
            row().key("vm-a-composer-centre").w_full().center().child(
                row()
                    .key("vm-a-composer-bar")
                    .w_full()
                    .max_w(720.0)
                    .h(56.0)
                    .px(8.0)
                    .gap(6.0)
                    .center_y()
                    .radius(28.0)
                    .fill(c(SURFACE))
                    .border(1.0, c(BORDER2))
                    .child(field)
                    .child(slot),
            ),
        )
}

// --------------------------------------------------------------------- root

pub fn variant_messages(s: &State, which: u8) -> El {
    let (suffix, label) = match which {
        1 => ("a", "A · centred notice"),
        2 => ("b", "B · timeline row"),
        _ => ("c", "C · labelled inline card"),
    };
    let relay = match which {
        1 => vm_bob_a_stack(),
        2 => vm_bob_b(),
        _ => vm_bob_c(),
    };
    let wot_reply = if which == 1 {
        vm_wot_reply_a(&format!("vm-wot-{suffix}"))
    } else {
        vm_wot_reply(&format!("vm-wot-{suffix}"))
    };
    let thinking = if which == 1 {
        vm_thinking_a(
            &format!("vm-thinking-{suffix}"),
            "Checking the three indexes · 12s",
        )
    } else {
        vm_thinking(
            &format!("vm-thinking-{suffix}"),
            "Checking the three indexes against the staging numbers",
        )
    };

    // Centred transcript column: the cap is what makes every flex_wrap row
    // above wrap inside the window instead of past its right edge.
    let transcript = col()
        .key(format!("vm-stream-{suffix}"))
        .w_full()
        .grow(1.0)
        .shrink()
        .scroll(ScrollSpec { stick_bottom: true })
        .scroll_edge_fade(16.0)
        .child(
            row()
                .key(format!("vm-stream-centre-{suffix}"))
                .w_full()
                .center()
                .child(
                    col()
                        .key(format!("vm-stream-inner-{suffix}"))
                        .w_full()
                        .max_w(720.0)
                        .px(24.0)
                        .pt(if which == 1 { 6.0 } else { 10.0 })
                        .pb(if which == 1 { 8.0 } else { 14.0 })
                        .gap(if which == 1 { 8.0 } else { 14.0 })
                        .child(
                            row()
                                .key(format!("vm-date-{suffix}"))
                                .w_full()
                                .center()
                                .child(
                                    text("Today".to_string())
                                        .font(body(12.0, 500.0))
                                        .color(c(MUTED)),
                                ),
                        )
                        .child(vm_user(
                            &format!("vm-user1-{suffix}"),
                            "Can you summarise what shipped this week, and what is still blocking the release?",
                        ))
                        .child(wot_reply)
                        .child(relay)
                        .child(vm_user(
                            &format!("vm-user2-{suffix}"),
                            "Please check the long-running migration notes I pasted earlier today and tell me exactly which of the three database indexes can be dropped safely without slowing the nightly report, because the staging numbers looked contradictory and I do not want to guess before the release cut.",
                        ))
                        .child(thinking),
                ),
        );

    col()
        .key(format!("variant-messages-{suffix}"))
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(vm_header(suffix, label))
        .child(
            el().key(format!("vm-header-divider-{suffix}"))
                .w_full()
                .h(1.0)
                .fill(c(BORDER)),
        )
        .child(transcript)
        .child(if which == 1 {
            vm_composer_a(s)
        } else {
            vm_composer(s, suffix)
        })
}
