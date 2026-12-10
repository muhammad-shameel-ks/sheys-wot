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

// --------------------------------------------------------------------- root

pub fn variant_messages(s: &State, which: u8) -> El {
    let (suffix, label) = match which {
        1 => ("a", "A · centred notice"),
        2 => ("b", "B · timeline row"),
        _ => ("c", "C · labelled inline card"),
    };
    let relay = match which {
        1 => vm_bob_a(),
        2 => vm_bob_b(),
        _ => vm_bob_c(),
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
                        .pt(10.0)
                        .pb(14.0)
                        .gap(14.0)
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
                        .child(vm_wot_reply(&format!("vm-wot-{suffix}")))
                        .child(relay)
                        .child(vm_user(
                            &format!("vm-user2-{suffix}"),
                            "Please check the long-running migration notes I pasted earlier today and tell me exactly which of the three database indexes can be dropped safely without slowing the nightly report, because the staging numbers looked contradictory and I do not want to guess before the release cut.",
                        ))
                        .child(vm_thinking(
                            &format!("vm-thinking-{suffix}"),
                            "Checking the three indexes against the staging numbers",
                        )),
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
        .child(vm_composer(s, suffix))
}
