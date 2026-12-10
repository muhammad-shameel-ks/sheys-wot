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

/// A-only sender identities (identity-system law, supersedes round-2 teal):
/// each sender wears THEIR OWN `ACCENTS[bot.accent]` face via `main.rs
/// avatar()` — shey 0 teal/circle, bob 3 blue/squircle, mara 2 pink/blob.
/// No global `ACCENTS[0]` chrome anywhere in the A branch.
fn vm_bot_a(id: &str, accent: usize, shape: u8) -> Bot {
    Bot {
        id: id.into(),
        preview: String::new(),
        status: "idle".into(),
        is_default: false,
        accent,
        shape,
        agents_md: String::new(),
    }
}

fn vm_shey_bot_a() -> Bot {
    vm_bot_a("shey", 0, 0)
}

fn vm_bob_bot_a() -> Bot {
    vm_bot_a("bob", 3, 1)
}

fn vm_mara_bot_a() -> Bot {
    vm_bot_a("mara", 2, 2)
}

fn vm_accent_a(idx: usize) -> &'static str {
    ACCENTS[idx % ACCENTS.len()].0
}

/// A-only wot reply (baseline M1/M2/M5, round-4 M11/M17): shey presence
/// (20px blob + name in neutral `TEXT`) once per run, then bubble-free body —
/// colour stays on the blob face only, never on the name text. Bullets: the
/// dot is its own 6px element centred in a fixed 14px slot, 8px row gap to
/// the words — no glyph, no trailing-space hack. Internal gaps 4 (compacted
/// round-4 so the long user pill fits the same frame). Meta 13px `TEXT3`
/// (type lock: body 15 / caption 13 / header 13.5).
fn vm_wot_reply_a(key: &str) -> El {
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
                    el().key(format!("{key}-dot{i}-slot"))
                        .size(14.0, 22.0)
                        .center()
                        .shrink()
                        .child(
                            el().key(format!("{key}-dot{i}"))
                                .size(6.0, 6.0)
                                .radius(3.0)
                                .fill(c(TEXT2)),
                        ),
                )
                .child(markdown::render_inline(item, c(TEXT), body(15.0, 400.0))),
        );
    }
    col()
        .key(key.to_string())
        .w_full()
        .max_w(640.0)
        .gap(4.0)
        .transition(enter_rise())
        .child(
            row()
                .key(format!("{key}-presence"))
                .gap(8.0)
                .center_y()
                .shrink()
                .child(avatar(&vm_shey_bot_a(), 20.0, 0, false))
                .child(
                    text("shey".to_string())
                        .key(format!("{key}-name"))
                        .font(body(13.0, 600.0))
                        .color(c(TEXT))
                        .shrink(),
                ),
        )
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

/// A-only thinking row (baseline M8): single line, live verb + counting
/// elapsed ("Checking the three indexes · 12s", a >10s specimen). Production
/// source is the run's status event — the current action in plain words from
/// the daemon/agent loop, never raw tool output; this specimen shows the
/// long-wait form. Orbit dots/core take the chat owner's (shey's) own accent
/// — identity law Signature B, never global teal chrome. Motion (animation
/// audit): orbit rotation+scale loops kept on transform only; no
/// `enter_in_instant()` here (audit: the flag enables entrances in instant
/// commits and is inert/first-frame-instant in scenes — removing it is not
/// the fix; live daemon mounts need the poll's `tx.animated()` rescue, a
/// build item). The verb string here is a labelled specimen; production
/// feeds verb+elapsed from the run status event (M16). Orbit rotation is
/// paced `.fps(30)` (audit §6 P0-3) so the loop self-wakes on its own timer.
/// Reduced-motion static mark: Rune freezes the scale loop under RM by
/// design (audit §3 G1); a static-under-RM branch plus RM on/off orbit-crop
/// film remain build items (no RM switch exists in this harness).
fn vm_thinking_a(key: &str, verb: &str) -> El {
    let accent = c(vm_accent_a(0));
    let dots: [f32; 3] = [
        -std::f32::consts::FRAC_PI_2,
        std::f32::consts::FRAC_PI_6,
        std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_6,
    ];
    let mut orbit = el()
        .key(format!("{key}-orbit-rot"))
        .size(22.0, 22.0)
        .absolute(0.0, 0.0)
        .looping(LoopSpec::rotation(1.4).fps(30.0));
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
        .gap(12.0)
        .center_y()
        .transition(enter_rise())
        .child(box_el)
        .child(
            text(verb.to_string())
                .key(format!("{key}-verb"))
                .font(body(13.0, 500.0))
                .color(c(TEXT2))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

// ------------------------------------------------------- other-wot treatments

/// A — centred notice (baseline M1, round-4 M11): hairline divider, sender
/// signature centred with bob's REAL avatar (accent 3 blue, 18px) and his
/// name in neutral `TEXT` — colour stays on the blob face only — rest muted
/// 13px; then the full short relay, quiet left row, no button (it fits).
/// Never reads as the user's turn.
fn vm_bob_a() -> El {
    col()
        .key("vm-bob-a")
        .w_full()
        .gap(4.0)
        .transition(enter_rise())
        .child(
            row()
                .key("vm-bob-a-divider")
                .w_full()
                .gap(12.0)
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
                        .gap(6.0)
                        .center_y()
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text("\u{21a9}".to_string())
                                .font(body(13.0, 500.0))
                                .color(c(TEXT3))
                                .shrink(),
                        )
                        .child(avatar(&vm_bob_bot_a(), 18.0, 1, false))
                        .child(
                            text("bob".to_string())
                                .font(body(13.0, 600.0))
                                .color(c(TEXT))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            text("messaged you · 09:41".to_string())
                                .font(body(13.0, 400.0))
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
                .child(col().key("vm-bob-a-body").w_full().max_w(600.0).child(
                    markdown::render_inline(BOB_TEXT, c(TEXT2), body(15.0, 400.0)),
                )),
        )
}

/// A-only second relay (baseline M9/M1, round-4 M11/M15): mara (accent 2
/// pink, real 18px blob, name in neutral `TEXT`) under the same centred
/// divider. Long body clamped at a word boundary to 3 lines: the budget is
/// derived from the measured body width below (chars/line at 15px × 3), and
/// production recomputes it from the laid-out width on resize. A real 13px
/// neutral "Show relay" pill button sits below; wiring it to toggle the full
/// body in place (no height tween) needs a scene state field, a build item.
/// Bob's short relay above stays full.
fn vm_bob_a_long() -> El {
    let full = "Checked the nightly report against staging twice, and the index on orders(created_at, status) is the only safe drop before tonight's cut; the other two are still carrying the report reads, so leave those alone until the release window closes.";
    // (budget derived from the 600px body width below — M15)
    // Measured-width clamp (M15): 15px body averages ~8.8px/char, so the
    // 600px body fits ~68 chars/line; 3 lines ≈ 204 chars, cut on a word.
    let body_w = 600.0;
    let char_w = 8.8;
    let budget = ((body_w / char_w) as usize) * 3;
    let mut shown = String::new();
    for word in full.split_inclusive(' ') {
        if shown.len() + word.len() > budget {
            break;
        }
        shown.push_str(word);
    }
    let shown = format!("{}…", shown.trim_end());
    col()
        .key("vm-bob-a-long")
        .w_full()
        .gap(4.0)
        .transition(enter_rise())
        .child(
            row()
                .key("vm-bob-a-long-divider")
                .w_full()
                .gap(12.0)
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
                        .gap(6.0)
                        .center_y()
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text("↩".to_string())
                                .font(body(13.0, 500.0))
                                .color(c(TEXT3))
                                .shrink(),
                        )
                        .child(avatar(&vm_mara_bot_a(), 18.0, 2, false))
                        .child(
                            text("mara".to_string())
                                .font(body(13.0, 600.0))
                                .color(c(TEXT))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(
                            text("messaged you · 09:47".to_string())
                                .font(body(13.0, 400.0))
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
                .child(col().key("vm-bob-a-long-body").w_full().max_w(600.0).child(
                    markdown::render_inline(shown.as_str(), c(TEXT2), body(15.0, 400.0)),
                )),
        )
        .child(
            row()
                .key("vm-bob-a-long-more-row")
                .w_full()
                .justify_start()
                .child(
                    el().key("vm-bob-a-long-showrelay")
                        .role("button")
                        .label("Show relay".to_string())
                        .h(28.0)
                        .px(12.0)
                        .center()
                        .radius(14.0)
                        .fill(c(SURFACE2))
                        .border(1.0, c(BORDER2))
                        .hover_fill(c(BUBBLE_BOT))
                        .shrink()
                        .press_scale(0.97)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .child(
                            text("Show relay".to_string())
                                .font(body(13.0, 600.0))
                                .color(c(TEXT2)),
                        ),
                ),
        )
}

/// A relay stack: bob's full short relay then mara's 3-line clamped relay.
fn vm_bob_a_stack() -> El {
    col()
        .key("vm-bob-a-stack")
        .w_full()
        .gap(4.0)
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

/// A-only header (baseline M1/M7, round-4 M11): real shey avatar (accent 0,
/// 28px — the blob carries the colour), title `TEXT` 13.5/600, subline with
/// "shey" in neutral `TEXT2` + rest `TEXT3` 13px (meta floor). Same 24px
/// inset as the transcript column; no designer label in the production
/// frame. B/C keep `vm_header` unchanged.
fn vm_header_a() -> El {
    row()
        .key("vm-header-a")
        .w_full()
        .h(56.0)
        .px(24.0)
        .gap(12.0)
        .center_y()
        .child(avatar(&vm_shey_bot_a(), 28.0, 0, false))
        .child(
            col()
                .key("vm-header-title-a")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Weekly release notes".to_string())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key("vm-header-sub-a")
                        .gap(4.0)
                        .center_y()
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text("shey".to_string())
                                .font(body(13.0, 600.0))
                                .color(c(TEXT2))
                                .shrink(),
                        )
                        .child(
                            text("· bob is in this chat too".to_string())
                                .font(body(13.0, 400.0))
                                .color(c(TEXT3))
                                .shrink()
                                .min_w(0.0)
                                .truncate(),
                        ),
                ),
        )
}

/// A-only user pill (baseline M6, round-4 M18): neutral inverse by TOKEN —
/// `TEXT` fill, `APP_BG` text, zero hex literals (shared `vm_user` keeps its
/// literals; B/C unchanged). User stays the only right-aligned pill, neutral
/// light. The second pill in the A sample is a long 3-line message wrapping
/// inside the 540px cap (with a long unbroken token), proving the wrap.
fn vm_user_a(key: &str, txt: &str) -> El {
    row()
        .key(format!("{key}-row"))
        .w_full()
        .justify_end()
        .child(
            col()
                .key(key.to_string())
                .radius(20.0)
                .fill(c(TEXT))
                .px(16.0)
                .py(6.0)
                .max_w(540.0)
                .motion(motion::MORPH)
                .transition(enter_rise())
                .child(markdown::render_inline(txt, c(APP_BG), body(15.0, 400.0))),
        )
}

// ---------------------------------------------------------- A composer slot

/// A-only quiet/main pill button for specimen tiles (baseline M3/M10,
/// round-4 M13): h26 (state-chip height), radius pill, 13px label, press
/// 0.97, hover one step on both variants. `primary` = neutral raised
/// inverse (`TEXT` fill, `APP_BG` label — the global-primary pattern, never
/// a wot accent) hovering to `TEXT2`; quiet = `SURFACE2` fill, `BORDER2`
/// hairline, hover one surface step lighter (`BUBBLE_BOT`).
fn vm_a_button(key: &str, label: &str, primary: bool) -> El {
    let mut btn = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .h(26.0)
        .px(10.0)
        .center()
        .radius(13.0)
        .shrink()
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP);
    let fg = if primary { APP_BG } else { TEXT2 };
    btn = if primary {
        btn.fill(c(TEXT)).hover_fill(c(TEXT2))
    } else {
        btn.fill(c(SURFACE2))
            .border(1.0, c(BORDER2))
            .hover_fill(c(BUBBLE_BOT))
    };
    btn.child(text(label.to_string()).font(body(13.0, 600.0)).color(c(fg)))
}

/// A-only remove icon button (queued tile): 26px quiet circle, drawn cross
/// (two 12×2 bars rotated ±45°) in `TEXT3` — a real hit target, not a glyph.
fn vm_a_remove_button(key: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label("Remove queued message".to_string())
        .size(26.0, 26.0)
        .center()
        .radius(13.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .hover_fill(c(BUBBLE_BOT))
        .shrink()
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .child(
            el().key(format!("{key}-bar-a"))
                .absolute(7.0, 12.0)
                .size(12.0, 2.0)
                .radius(1.0)
                .fill(c(TEXT3))
                .rotate(0.785),
        )
        .child(
            el().key(format!("{key}-bar-b"))
                .absolute(7.0, 12.0)
                .size(12.0, 2.0)
                .radius(1.0)
                .fill(c(TEXT3))
                .rotate(-0.785),
        )
}

/// Drawn arrow-up (round-4 M14): shaft bar + two head bars rotated ±45°,
/// built from `el()` shapes — no text glyph, no claimed asset (the review's
/// icon evidence found no asset library in `main.rs`; drawn shapes are the
/// law). `color` is the caller's token, never a literal.
fn vm_a_arrow_up(key: &str, color: Color) -> El {
    el().key(key.to_string())
        .size(20.0, 20.0)
        .shrink()
        .child(
            el().key(format!("{key}-shaft"))
                .absolute(9.0, 3.0)
                .size(2.0, 13.0)
                .radius(1.0)
                .fill(color),
        )
        .child(
            el().key(format!("{key}-head-l"))
                .absolute(2.0, 4.0)
                .size(9.0, 2.0)
                .radius(1.0)
                .fill(color)
                .rotate(-0.785),
        )
        .child(
            el().key(format!("{key}-head-r"))
                .absolute(9.0, 4.0)
                .size(9.0, 2.0)
                .radius(1.0)
                .fill(color)
                .rotate(0.785),
        )
}

/// A-only composer slot specimens (baseline M4, round-4 M14): ONE 36px slot
/// token for Mic → Send → Stop, same size as the live slot in
/// `vm_composer_a`. Send = neutral raised inverse (`TEXT` fill, dark drawn
/// arrow), never teal — this chat is shey's, but the slot stays neutral per
/// brief; Mic/Stop = quiet `SURFACE2` circles. All three glyphs are drawn
/// shapes (mic capsule + stem + base, arrow bars, stop square), never text.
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
                        .size(8.0, 13.0)
                        .radius(4.0)
                        .fill(c(TEXT3)),
                )
                .child(
                    el().key(format!("{key}-mic-stem"))
                        .size(2.0, 3.0)
                        .radius(1.0)
                        .fill(c(TEXT3)),
                )
                .child(
                    el().key(format!("{key}-mic-base"))
                        .size(12.0, 2.0)
                        .radius(1.0)
                        .fill(c(TEXT3)),
                ),
        ),
        "stop" => (
            c(SURFACE2),
            el().key(format!("{key}-stop"))
                .size(11.0, 11.0)
                .radius(3.0)
                .fill(c(TEXT)),
        ),
        _ => (c(TEXT), vm_a_arrow_up(&format!("{key}-send"), c(APP_BG))),
    };
    let mut circle = el()
        .key(format!("{key}-circle"))
        .size(36.0, 36.0)
        .radius(18.0)
        .fill(fill)
        .center()
        .shrink()
        .child(glyph);
    if kind != "send" {
        circle = circle.border(1.0, c(BORDER2));
    }
    row()
        .key(key.to_string())
        .gap(6.0)
        .center_y()
        .shrink()
        .child(circle)
        .child(
            text(label.to_string())
                .font(body(13.0, 500.0))
                .color(c(TEXT3))
                .shrink(),
        )
}

/// A-only state tile (baseline M3/M5, round-4 compacted): single row —
/// fixed 68px caption slot (13px `TEXT3`, never truncated: labels are short
/// by design) + content that wraps instead of truncating. Uniform `px(12)
/// py(6)` (slimmer round-4 so every specimen still fits one frame beside the
/// restored long pill), radius 12 (card role), hairline `BORDER2`.
/// `width` 0 = grow to fill the row.
fn vm_a_state_tile(key: &str, label: &str, content: El, width: f32) -> El {
    let mut tile = row()
        .key(key.to_string())
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(12.0)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .shrink()
        .min_w(0.0);
    tile = if width > 0.0 {
        tile.w(width)
    } else {
        tile.grow(1.0)
    };
    tile.child(
        el().key(format!("{key}-label-slot"))
            .size(68.0, 20.0)
            .shrink()
            .child(
                text(label.to_string())
                    .font(body(13.0, 600.0))
                    .color(c(TEXT3)),
            ),
    )
    .child(content)
}

/// Specimen strip above the A composer (baseline M3/M4/M10, round-2 M4):
/// three rows inside the 720px column, tiles `px(12) py(6)`, 13px caption
/// and body throughout, copy short enough to fit one line — nothing
/// truncates mid-word; content rows `flex_wrap` instead. Row 1: slot states
/// (36px token) + Empty + Streaming (caret loops per animation audit P1,
/// `TEXT3` like `main.rs`'s stream caret — not an accent). Row 2: Queued
/// (message + Send now + remove icon, no redundant chip) + Error
/// ("Couldn't send. Draft kept." + real Retry button, neutral). Row 3:
/// Approval (tool name + `Write risk` chip with amber semantic
/// dot + Approve/Deny, all neutral) + Paused (amber dot, "Needs approval"
/// under the Paused caption — the state word carries the meaning, M19 —
/// Resume button). The production approval card adds the plain-words
/// operation line and guardian verdict inline in the transcript (build);
/// this tile is the compact specimen. All six specimens visible in
/// one snap; production ships these as separate frames/inline cards.
fn vm_states_strip_a() -> El {
    let streaming = row()
        .key("vm-a-state-streaming-row")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            text("Drafting…".to_string())
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .shrink(),
        )
        .child(
            el().key("vm-a-state-streaming-caret")
                .size(2.0, 14.0)
                .radius(1.0)
                .fill(c(TEXT3))
                .shrink()
                .looping(LoopSpec::opacity(1.06, 0.0, 0.15, 1.0)),
        );
    let queued = row()
        .key("vm-a-state-queued-row")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            text("Staging numbers".to_string())
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .shrink(),
        )
        .child(vm_a_button("vm-a-state-queued-sendnow", "Send now", false))
        .child(vm_a_remove_button("vm-a-state-queued-remove"));
    let error = row()
        .key("vm-a-state-error-row")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            text("Couldn't send. Draft kept.".to_string())
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .shrink(),
        )
        .child(vm_a_button("vm-a-state-error-retry", "Retry", false));
    let approval = row()
        .key("vm-a-state-approval-row")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            text("bash".to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT))
                .shrink(),
        )
        .child(
            row()
                .key("vm-a-state-approval-risk")
                .h(26.0)
                .px(10.0)
                .gap(6.0)
                .center()
                .center_y()
                .radius(13.0)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .shrink()
                .child(
                    el().key("vm-a-state-approval-risk-dot")
                        .size(6.0, 6.0)
                        .radius(3.0)
                        .fill(c(AMBER))
                        .shrink(),
                )
                .child(
                    text("Write risk".to_string())
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2)),
                ),
        )
        .child(vm_a_button("vm-a-state-approval-approve", "Approve", true))
        .child(vm_a_button("vm-a-state-approval-deny", "Deny", false));
    let paused = row()
        .key("vm-a-state-paused-row")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            el().key("vm-a-state-paused-dot")
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(c(AMBER))
                .shrink(),
        )
        .child(
            text("Needs approval".to_string())
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .shrink(),
        )
        .child(vm_a_button("vm-a-state-paused-resume", "Resume", false));
    row().key("vm-a-specimens").w_full().center().child(
        col()
            .key("vm-a-specimens-inner")
            .w_full()
            .max_w(720.0)
            .gap(4.0)
            .child(
                row()
                    .key("vm-a-specimens-row1")
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        row()
                            .key("vm-a-slots")
                            .gap(12.0)
                            .center_y()
                            .shrink()
                            .child(vm_a_slot_specimen("vm-a-slot-mic", "mic", "Mic"))
                            .child(vm_a_slot_specimen("vm-a-slot-send", "send", "Send"))
                            .child(vm_a_slot_specimen("vm-a-slot-stop", "stop", "Stop")),
                    )
                    .child(vm_a_state_tile(
                        "vm-a-state-empty",
                        "Empty",
                        row()
                            .key("vm-a-state-empty-row")
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .flex_wrap()
                            .child(
                                text("Message shey".to_string())
                                    .font(body(13.0, 400.0))
                                    .color(c(TEXT2))
                                    .shrink(),
                            ),
                        0.0,
                    ))
                    .child(vm_a_state_tile(
                        "vm-a-state-streaming",
                        "Streaming",
                        streaming,
                        0.0,
                    )),
            )
            .child(
                row()
                    .key("vm-a-specimens-row2")
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(vm_a_state_tile("vm-a-state-queued", "Queued", queued, 0.0))
                    .child(vm_a_state_tile("vm-a-state-error", "Error", error, 0.0)),
            )
            .child(
                row()
                    .key("vm-a-specimens-row3")
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(vm_a_state_tile(
                        "vm-a-state-approval",
                        "Approval",
                        approval,
                        384.0,
                    ))
                    .child(vm_a_state_tile("vm-a-state-paused", "Paused", paused, 0.0)),
            ),
    )
}

/// A-only composer (baseline M4, round-4 M13/M14): ONE trailing 36px slot
/// button only, showing the Send state; no plus, no mic beside it. Send =
/// neutral raised inverse (`TEXT` fill, drawn `APP_BG` arrow) — never teal
/// in this branch, hover one step to `TEXT2`, press 0.97. Empty draft =
/// disabled slot (quiet `SURFACE2`/`BORDER2`, `TEXT3` arrow, no press
/// handler); the strip above specimens Mic/Send/Stop at the same 36px token
/// plus the enabled Send. The Mic→Send→Stop crossfade swap and a neutral
/// focus ring remain build items (no focus-ring helper exists in this
/// harness yet).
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
    let draft_empty = s.draft.text.is_empty();
    let mut slot = el()
        .key("vm-a-composer-slot")
        .role("button")
        .label("Send".to_string())
        .size(36.0, 36.0)
        .center()
        .radius(18.0)
        .shrink()
        .token_press_motion(motion::INSTANT, motion::SNAP);
    slot = if draft_empty {
        slot.fill(c(SURFACE2)).border(1.0, c(BORDER2))
    } else {
        slot.fill(c(TEXT))
            .hover_fill(c(TEXT2))
            .press_scale(0.97)
            .on_press(|st: &mut State, tx: &mut Tx| send_current(st, tx))
    };
    let slot = slot.child(vm_a_arrow_up(
        "vm-a-composer-slot-arrow",
        if draft_empty { c(TEXT3) } else { c(APP_BG) },
    ));
    col()
        .key("vm-a-composer-zone")
        .w_full()
        .px(24.0)
        .pb(4.0)
        .pt(4.0)
        .gap(4.0)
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
                        .pt(if which == 1 { 8.0 } else { 10.0 })
                        .pb(if which == 1 { 8.0 } else { 14.0 })
                        .gap(if which == 1 { 4.0 } else { 14.0 })
                        .child(
                            row()
                                .key(format!("vm-date-{suffix}"))
                                .w_full()
                                .center()
                                .child(
                                    text("Today".to_string())
                                        .font(body(if which == 1 { 13.0 } else { 12.0 }, 500.0))
                                        .color(c(if which == 1 { TEXT3 } else { MUTED })),
                                ),
                        )
                        .child(if which == 1 {
                            vm_user_a(
                                &format!("vm-user1-{suffix}"),
                                "Can you summarise what shipped this week, and what's blocking it?",
                            )
                        } else {
                            vm_user(
                                &format!("vm-user1-{suffix}"),
                                "Can you summarise what shipped this week, and what is still blocking the release?",
                            )
                        })
                        .child(wot_reply)
                        .child(relay)
                        .child(if which == 1 {
                            vm_user_a(
                                &format!("vm-user2-{suffix}"),
                                "Tell me which index is safe to drop before tonight's cut — check idx_orders_created_at_status against staging again, the nightly report was still reading it when I last looked.",
                            )
                        } else {
                            vm_user(
                                &format!("vm-user2-{suffix}"),
                                "Please check the long-running migration notes I pasted earlier today and tell me exactly which of the three database indexes can be dropped safely without slowing the nightly report, because the staging numbers looked contradictory and I do not want to guess before the release cut.",
                            )
                        })
                        .child(thinking),
                ),
        );

    col()
        .key(format!("variant-messages-{suffix}"))
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(if which == 1 {
            vm_header_a()
        } else {
            vm_header(suffix, label)
        })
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
