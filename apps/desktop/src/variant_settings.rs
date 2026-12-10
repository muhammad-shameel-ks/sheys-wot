//! Variant-settings designer file: scenes `variant-settings-a|b`
//! (`which` = 1|2). Owns the whole root element for those scenes.
//!
//! A: reference modal shell in one scroll — left rail, right pane, grouped
//! hairline cards. Round 3: global chrome is neutral (raised `SURFACE2` /
//! `BUBBLE_BOT` steps, `TEXT` Save and selected segment); no teal anywhere
//! in A. The default-wot pill's mini blob is the one per-wot colour in A
//! (that wot's own accent, identity §1.2). B is unchanged, keeps `MENTION`.
//! B: left sub-nav shell. Selected item is accent text only; the content
//! pane shows flat Basics rows, value big with its explanation under it.

use super::*;

/// Long summary sentence, shared by both variants on the Default model row.
/// Proves wrapping: two lines in A's wide label column, wrapped again in
/// B's narrower value column.
const LONG_SUMMARY: &str = "New turns use this model unless a job or delegated run picks \
its own for that run; the override ends when the run ends.";

fn default_wot(s: &State) -> String {
    s.bots
        .iter()
        .find(|b| b.is_default)
        .map(|b| b.id.clone())
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| "default".to_string())
}

/// Wrapping muted summary text (the word-span path wraps, plain text does not).
fn wrap(key: &str, s: &str) -> El {
    rich_text(s, c(TEXT3), body(12.5, 400.0)).key(key.to_string())
}

/// A-only summary at the 13px caption floor (S8); B keeps `wrap` above.
fn wrap_a(key: &str, s: &str) -> El {
    rich_text(s, c(TEXT3), body(13.0, 400.0)).key(key.to_string())
}

fn hairline(key: &str) -> El {
    el().key(key.to_string()).w_full().h(1.0).fill(c(BORDER))
}

/// Toggle a key in the scene's generic `expanded` set (the same store
/// `library.rs` uses) — wires A specimens without new State fields.
fn toggle_expanded(s: &mut State, key: &str) {
    if !s.expanded.remove(key) {
        s.expanded.insert(key.to_string());
    }
}

/// Currently selected value for a pill menu group (first stored, else first
/// option — the specimen default).
fn pill_selected(s: &State, group: &str, values: &[&str]) -> String {
    for v in values {
        if s.expanded.contains(&format!("{group}/{v}")) {
            return v.to_string();
        }
    }
    values.first().map(|v| v.to_string()).unwrap_or_default()
}

/// A-only drawn chevron (S17/S21): two 9×2 bars rotated ±45° meeting at a
/// point in a fixed 16×16 slot — pointing down closed, up open. No text
/// glyph. The arms are fixed; the slot wrapper carries the flip
/// (`rotate(π)` when open) on `.motion(SNAP)` so the rotation tweens
/// ~150ms instead of swapping instantly.
fn chevron_icon_a(key: &str, open: bool, colour: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .rotate(if open { std::f32::consts::PI } else { 0.0 })
        .motion(motion::SNAP)
        .child(
            el().key(format!("{key}/arm-l"))
                .absolute(0.0, 5.0)
                .size(9.0, 2.0)
                .radius(1.0)
                .fill(c(colour))
                .rotate(0.785),
        )
        .child(
            el().key(format!("{key}/arm-r"))
                .absolute(7.0, 5.0)
                .size(9.0, 2.0)
                .radius(1.0)
                .fill(c(colour))
                .rotate(-0.785),
        )
}

/// A-only drawn check (S17): short + long 2px bars rotated to a tick in a
/// 16×16 slot. No text glyph.
fn check_icon_a(key: &str, colour: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .transition(enter_snap())
        .child(
            el().key(format!("{key}/tick-a"))
                .absolute(1.0, 8.0)
                .size(6.0, 2.0)
                .radius(1.0)
                .fill(c(colour))
                .rotate(0.785),
        )
        .child(
            el().key(format!("{key}/tick-b"))
                .absolute(5.0, 4.5)
                .size(11.0, 2.0)
                .radius(1.0)
                .fill(c(colour))
                .rotate(-0.785),
        )
}

/// A-only dropdown pill (S12/S17, identity §3.3): outlined h36 pill, value
/// left at `px(12)` in `TEXT` (truncates before the chevron is squeezed),
/// drawn chevron pinned right in a 16px slot 8px from the value. `width`
/// `None` fills the field column. Press toggles `toggle_key` in `expanded`;
/// when `open`, `menu` renders as an absolutely-positioned popover 4px
/// under the pill inside the wrapper — out of flow, so opening never moves
/// the page (S12). `leading` carries the default wot's own mini blob.
#[allow(clippy::too_many_arguments)]
fn dropdown_pill_a(
    key: &str,
    field: &str,
    value: &str,
    width: Option<f32>,
    leading: Option<El>,
    toggle_key: &str,
    open: bool,
    menu: Option<El>,
) -> El {
    let toggle_key = toggle_key.to_string();
    let mut inner = row()
        .key(format!("{key}/inner"))
        .w_full()
        .center_y()
        .gap(8.0);
    if let Some(blob) = leading {
        inner = inner.child(blob);
    }
    inner = inner
        .child(
            text(value.to_string())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate()
                .font(body(13.5, 500.0))
                .color(c(TEXT)),
        )
        .child(chevron_icon_a(&format!("{key}/chev"), open, TEXT3));
    let pill = el()
        .key(key.to_string())
        .role("button")
        .label(format!("{field}, currently {value}"))
        .w_full()
        .h(36.0)
        .px(12.0)
        .center_y()
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| toggle_expanded(st, &toggle_key))
        .child(inner);
    let mut wrap = el().key(format!("{key}/wrap"));
    wrap = match width {
        Some(w) => wrap.w(w).min_w(w).shrink(),
        None => wrap.w_full(),
    };
    wrap = wrap.child(pill);
    if open {
        if let Some(menu) = menu {
            wrap = wrap.child(menu.absolute(0.0, 40.0));
        }
    }
    wrap
}

/// A-only segmented control (S14/S21, identity §3.2): one full-width track,
/// equal segments; selected = raised `BUBBLE_BOT` pill with `TEXT` label,
/// unselected muted. Neutral always — never a wot colour. Pressing a
/// segment stores the selection in `expanded` (`{key}/sel-{i}`, siblings
/// cleared); with nothing stored, `default_idx` is selected. Segments are
/// state, not buttons: no press scale. The selected pill is ONE matched
/// element (`{key}/selection`, SNAP) mounted in the selected segment, so
/// selection changes fly/slide it to the new segment (150–200ms) instead
/// of swapping fills instantly; every segment also carries `.motion(SNAP)`
/// so hover/label-colour changes tween.
fn segmented_a(key: &str, s: &State, options: &[&str], default_idx: usize) -> El {
    let mut sel_idx = default_idx;
    for i in 0..options.len() {
        if s.expanded.contains(&format!("{key}/sel-{i}")) {
            sel_idx = i;
            break;
        }
    }
    let mut track = row()
        .key(key.to_string())
        .w_full()
        .h(36.0)
        .px(3.0)
        .center_y()
        .gap(4.0)
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER));
    for (i, label) in options.iter().enumerate() {
        let selected = i == sel_idx;
        let group = key.to_string();
        let n = options.len();
        let mut seg = el()
            .key(format!("{key}/seg-{i}"))
            .role("button")
            .label(label.to_string())
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(30.0)
            .center()
            .radius(15.0)
            .hover_fill(c(if selected { BORDER3 } else { BUBBLE_BOT }))
            .motion(motion::SNAP)
            .on_press(move |st: &mut State| {
                for j in 0..n {
                    st.expanded.remove(&format!("{group}/sel-{j}"));
                }
                st.expanded.insert(format!("{group}/sel-{i}"));
            });
        if selected {
            seg = seg.child(
                el().key("sel-pill")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(15.0)
                    .fill(c(BUBBLE_BOT))
                    .matched(format!("{key}/selection"))
                    .matched_motion(motion::SNAP),
            );
        }
        track = track.child(
            seg.child(
                text(label.to_string())
                    .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                    .color(c(if selected { TEXT } else { TEXT3 }))
                    .motion(motion::SNAP),
            ),
        );
    }
    track
}

/// A-only drawn rail icon (S11, identity §3.1): built from `el()` shapes in
/// a fixed 16×16 slot (no icon assets exist in `main.rs`; text dingbats
/// proved mush). One `colour` for every part; `bg` paints the gear hub hole
/// and slider knobs so they read against the row fill behind them.
/// - gear: filled hub 10px + eight chunky 3.5×3 teeth centred on a 12px
///   circle (inner ends merged into the hub so the silhouette is a cog,
///   not spikes), each rotated to point outward, centre hole in `bg`.
/// - sliders: three 12×2 bars at y=3/7/11, ring knobs 5px centred on each
///   bar at x=5/11/8.
/// - book: outline rect 10×12 radius 2 (2px border) at (3,2), filled spine
///   2×12 at its left edge, two text-line bars inside.
/// - shield: rect 10×8 radius 2 at (3,1) over a 45°-rotated 7×7 square
///   centred (8,10) forming the point, small `bg` emblem dot.
/// - stack: three centred bars 12/9/6×2 at y=4/7.5/11, tapering, no knobs.
/// - dots: four 4px circles at the corners of a 9px square centred in slot.
fn rail_icon_a(key: &str, kind: &str, colour: &str, bg: &str) -> El {
    let mut slot = el().key(key.to_string()).size(16.0, 16.0).shrink();
    match kind {
        "gear" => {
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let cx = 8.0 + 6.0 * a.sin();
                let cy = 8.0 - 6.0 * a.cos();
                slot = slot.child(
                    el().key(format!("{key}/tooth-{i}"))
                        .absolute(cx - 1.75, cy - 1.5)
                        .size(3.5, 3.0)
                        .radius(0.75)
                        .fill(c(colour))
                        .rotate(a),
                );
            }
            slot = slot
                .child(
                    el().key(format!("{key}/hub"))
                        .absolute(3.0, 3.0)
                        .size(10.0, 10.0)
                        .radius(5.0)
                        .fill(c(colour)),
                )
                .child(
                    el().key(format!("{key}/hole"))
                        .absolute(6.5, 6.5)
                        .size(3.0, 3.0)
                        .radius(1.5)
                        .fill(c(bg)),
                );
        }
        "sliders" => {
            for (i, (y, cx)) in [(3.0, 5.0), (7.0, 11.0), (11.0, 8.0)].iter().enumerate() {
                slot = slot.child(
                    el().key(format!("{key}/bar-{i}"))
                        .absolute(2.0, *y)
                        .size(12.0, 2.0)
                        .radius(1.0)
                        .fill(c(colour)),
                );
                slot = slot.child(
                    el().key(format!("{key}/knob-{i}"))
                        .absolute(cx - 2.5, y - 1.5)
                        .size(5.0, 5.0)
                        .radius(2.5)
                        .fill(c(bg))
                        .border(1.5, c(colour)),
                );
            }
        }
        "book" => {
            slot = slot
                .child(
                    el().key(format!("{key}/cover"))
                        .absolute(3.0, 2.0)
                        .size(10.0, 12.0)
                        .radius(2.0)
                        .border(2.0, c(colour)),
                )
                .child(
                    el().key(format!("{key}/spine"))
                        .absolute(3.0, 2.0)
                        .size(2.0, 12.0)
                        .radius(1.0)
                        .fill(c(colour)),
                )
                .child(
                    el().key(format!("{key}/line-0"))
                        .absolute(6.0, 6.0)
                        .size(5.0, 2.0)
                        .radius(1.0)
                        .fill(c(colour)),
                )
                .child(
                    el().key(format!("{key}/line-1"))
                        .absolute(6.0, 9.5)
                        .size(3.5, 2.0)
                        .radius(1.0)
                        .fill(c(colour)),
                );
        }
        "shield" => {
            slot = slot
                .child(
                    el().key(format!("{key}/point"))
                        .absolute(4.5, 6.5)
                        .size(7.0, 7.0)
                        .radius(1.5)
                        .fill(c(colour))
                        .rotate(std::f32::consts::FRAC_PI_4),
                )
                .child(
                    el().key(format!("{key}/face"))
                        .absolute(3.0, 1.0)
                        .size(10.0, 8.0)
                        .radius(2.0)
                        .fill(c(colour)),
                )
                .child(
                    el().key(format!("{key}/mark"))
                        .absolute(6.5, 5.5)
                        .size(3.0, 3.0)
                        .radius(1.5)
                        .fill(c(bg)),
                );
        }
        "stack" => {
            for (i, (w, y)) in [(12.0, 4.0), (9.0, 7.5), (6.0, 11.0)].iter().enumerate() {
                slot = slot.child(
                    el().key(format!("{key}/bar-{i}"))
                        .absolute((16.0 - *w) / 2.0, *y)
                        .size(*w, 2.0)
                        .radius(1.0)
                        .fill(c(colour)),
                );
            }
        }
        _ => {
            for (i, (cx, cy)) in [(3.5, 3.5), (12.5, 3.5), (3.5, 12.5), (12.5, 12.5)]
                .iter()
                .enumerate()
            {
                slot = slot.child(
                    el().key(format!("{key}/dot-{i}"))
                        .absolute(cx - 2.0, cy - 2.0)
                        .size(4.0, 4.0)
                        .radius(2.0)
                        .fill(c(colour)),
                );
            }
        }
    }
    slot
}

/// Rail labels in order — the single-select group for `rail_item_a` presses.
const RAIL_LABELS: [&str; 6] = [
    "General",
    "Basics",
    "Learning",
    "Guard",
    "Compaction",
    "Embeddings",
];

/// A-only rail row (S11/S14, identity §3.1): drawn 16×16 icon slot + label
/// at an 8px gap; selected = raised `BUBBLE_BOT` pill filling the rail
/// width, icon+label in `TEXT`, others muted (`TEXT3` icon, `TEXT2` label).
/// Press stores the single `a-rail/sel/{label}` selection in `expanded`.
fn rail_item_a(key: &str, kind: &str, label: &str, selected: bool) -> El {
    let icon_colour = if selected { TEXT } else { TEXT3 };
    let icon_bg = if selected { BUBBLE_BOT } else { SIDEBAR_BG };
    let sel_key = format!("a-rail/sel/{label}");
    let mut item = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .radius(10.0)
        .hover_fill(c(if selected { BUBBLE_BOT } else { SURFACE2 }))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| {
            for l in RAIL_LABELS.iter() {
                st.expanded.remove(&format!("a-rail/sel/{l}"));
            }
            st.expanded.insert(sel_key.clone());
        });
    if selected {
        // One matched pill flies between rail rows (S21) instead of the
        // selected fill swapping discretely.
        item = item.child(
            el().key("sel-pill")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(10.0)
                .fill(c(BUBBLE_BOT))
                .matched("a-rail-selection")
                .matched_motion(motion::SNAP),
        );
    }
    item.child(
        row()
            .key(format!("{key}/inner"))
            .w_full()
            .center_y()
            .gap(8.0)
            .child(rail_icon_a(
                &format!("{key}/icon"),
                kind,
                icon_colour,
                icon_bg,
            ))
            .child(
                text(label.to_string())
                    .font(body(13.5, if selected { 600.0 } else { 500.0 }))
                    .color(c(if selected { TEXT } else { TEXT2 })),
            ),
    )
}

/// A-only ON-track steps (S26, identity §3.8 neutral range): one clear
/// lightness step above the old `BORDER3 #3d3d3d` ON fill (no `main.rs`
/// token sits between `BORDER3` and `TEXT2 #a3a3a3`, and `TEXT2` as a
/// track would drop thumb contrast below 5:1), still a dark neutral
/// track under the white thumb. Hover steps one notch lighter again.
const SWITCH_ON_TRACK_A: &str = "#5a5a5a";
const SWITCH_ON_TRACK_HOVER_A: &str = "#616161";

/// A-only switch (S13/S21/S24/S26, identity §3.8): thumb near-white (`TEXT` →
/// `TEXT2` gradient, identical in both states) with a 1px `BORDER2` rim;
/// state reads by thumb position + track step. ON track = `SWITCH_ON_TRACK_A`
/// (#5a5a5a, S26-strengthened from `BORDER3 #3d3d3d`) with a 1px lighter
/// top rim bar (`TEXT2` strip spanning the track inset, x=6 w=34 y=1 —
/// S24 full-width rim, geometry unchanged by S26), OFF track stays
/// `SURFACE2`/`BORDER2`. Measured thumb/track contrast (WCAG relative
/// luminance): TEXT #f7f7f7 vs ON #5a5a5a = 6.4:1, vs OFF SURFACE2
/// #1e1e1e = 15.6:1 — both ≥5:1. Hover steps the track one step.
/// Press toggles `{key}/toggled` in `expanded` (effective state =
/// `default_on` flipped when the key is stored). The thumb is ONE keyed
/// element whose absolute x changes (3px off / 23px on) on
/// `.motion(motion::MORPH)` (track too), so the slide tweens 150–200ms —
/// no `justify_end` layout flip. 46×26 track, 20px thumb inset 3px.
fn switch_a(key: &str, label: &str, default_on: bool, s: &State) -> El {
    let on = default_on ^ s.expanded.contains(&format!("{key}/toggled"));
    let toggle_key = format!("{key}/toggled");
    let mut track = el()
        .key(key.to_string())
        .role("button")
        .label(format!("{label}, {}", if on { "on" } else { "off" }))
        .w(46.0)
        .h(26.0)
        .radius(13.0)
        .fill(c(if on { SWITCH_ON_TRACK_A } else { SURFACE2 }))
        .border(1.0, c(if on { SWITCH_ON_TRACK_A } else { BORDER2 }))
        .hover_fill(c(if on {
            SWITCH_ON_TRACK_HOVER_A
        } else {
            BUBBLE_BOT
        }))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::MORPH)
        .on_press(move |st: &mut State| toggle_expanded(st, &toggle_key));
    if on {
        track = track.child(
            el().key(format!("{key}/rim"))
                .absolute(6.0, 1.0)
                .size(34.0, 1.0)
                .radius(0.5)
                .fill(c(TEXT2)),
        );
    }
    track.child(
        el().key(format!("{key}/thumb"))
            .absolute(if on { 23.0 } else { 3.0 }, 3.0)
            .size(20.0, 20.0)
            .radius(10.0)
            .gradient(c(TEXT), c(TEXT2))
            .border(1.0, c(BORDER2))
            .motion(motion::MORPH),
    )
}

/// The one filled accent element on the page.
fn save_button(key: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label("Save".to_string())
        .h(36.0)
        .px(20.0)
        .center()
        .radius(18.0)
        .fill(c(MENTION))
        .press_scale(0.96)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .child(
            text("Save".to_string())
                .font(body(13.5, 600.0))
                .color(c(APP_BG)),
        )
}

/// A-only Save (S7/S18/S21): neutral raised white pill at a fixed 104px
/// width across states — `TEXT` fill + `APP_BG` label while dirty,
/// `BUBBLE_BOT` "Saving…" while saving (label pulses on a paced
/// `LoopSpec::opacity(...).fps(30)` loop, caret pattern), disabled
/// `SURFACE2`/`TEXT3` once saved. Press cycles dirty → saving → saved in
/// `expanded` (Revert resets to dirty); the saved pill carries no press
/// scale; the saved check pops in via `check_icon_a`'s `enter_snap()`.
/// `save_button` above is B's.
fn save_button_a(key: &str, state: &str) -> El {
    let (fill, label_colour, label, border): (&str, &str, &str, Option<&str>) = match state {
        "saving" => (BUBBLE_BOT, TEXT, "Saving\u{2026}", Some(BORDER3)),
        "saved" => (SURFACE2, TEXT3, "Save", None),
        _ => (TEXT, APP_BG, "Save", None),
    };
    let mut btn = el()
        .key(key.to_string())
        .role("button")
        .label(match state {
            "saving" => "Saving".to_string(),
            "saved" => "Save, unavailable, saved".to_string(),
            _ => "Save".to_string(),
        })
        .w(104.0)
        .h(36.0)
        .center()
        .radius(18.0)
        .fill(c(fill))
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(|st: &mut State| {
            if st.expanded.contains("a-savebar/saving") {
                st.expanded.remove("a-savebar/saving");
                st.expanded.insert("a-savebar/saved".to_string());
            } else if !st.expanded.contains("a-savebar/saved") {
                st.expanded.insert("a-savebar/saving".to_string());
            }
        });
    if state != "saved" {
        btn = btn.press_scale(0.97);
    }
    if let Some(b) = border {
        btn = btn.border(1.0, c(b));
    }
    let mut label_el = text(label.to_string())
        .font(body(13.5, 600.0))
        .color(c(label_colour));
    if state == "saving" {
        label_el = label_el.looping(LoopSpec::opacity(1.2, 0.0, 0.35, 1.0).fps(30.0));
    }
    btn.child(label_el)
}

fn page_title(key: &str) -> El {
    text("Settings".to_string())
        .key(key.to_string())
        .font(body(24.0, 600.0))
        .color(c(TEXT))
}

// ---------------------------------------------------------------- variant A

fn row_a(key: &str, label: &str, summary: Option<&str>, control: El) -> El {
    let mut texts = col()
        .key(format!("{key}/texts"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(label.to_string())
                .font(body(13.5, 600.0))
                .color(c(TEXT)),
        );
    if let Some(sum) = summary {
        texts = texts.child(wrap_a(&format!("{key}/summary"), sum));
    }
    row()
        .key(key.to_string())
        .w_full()
        .center_y()
        .gap(16.0)
        .py(10.0)
        .child(texts)
        .child(control)
}

/// One option row inside an open pill menu (S12/S17): selected row raised
/// one step (`BUBBLE_BOT`) with `TEXT` label and a drawn trailing check;
/// unselected `TEXT2`. Accent-free — no teal text. Press stores this value
/// in the `{group}/{value}` slot (siblings cleared) and closes the menu
/// (`close_insert` inserts the close key, else removes the open key).
#[allow(clippy::too_many_arguments)]
fn menu_option_a(
    key: &str,
    label: &str,
    selected: bool,
    group: &str,
    value: &str,
    siblings: Vec<String>,
    close_key: &str,
    close_insert: bool,
) -> El {
    let group = group.to_string();
    let value = value.to_string();
    let close_key = close_key.to_string();
    let mut opt = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .w_full()
        .h(32.0)
        .px(10.0)
        .center_y()
        .radius(8.0)
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| {
            for sib in siblings.iter() {
                st.expanded.remove(&format!("{group}/{sib}"));
            }
            st.expanded.insert(format!("{group}/{value}"));
            if close_insert {
                st.expanded.insert(close_key.clone());
            } else {
                st.expanded.remove(&close_key);
            }
        });
    if selected {
        opt = opt.fill(c(BUBBLE_BOT));
    }
    let mut inner = row()
        .key(format!("{key}/inner"))
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(label.to_string())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate()
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(c(if selected { TEXT } else { TEXT2 })),
        );
    if selected {
        inner = inner.child(check_icon_a(&format!("{key}/check"), TEXT));
    }
    opt.child(inner)
}

/// A floating pill menu (S12): raised `SURFACE2` card, radius 12, hairline
/// border, rendered absolutely under its pill by `dropdown_pill_a` at the
/// pill's own width. `options` are (value, label) pairs; the stored
/// selection (or first option) carries the raised row + drawn check.
fn pill_menu_a(
    key: &str,
    options: &[(String, String)],
    group: &str,
    close_key: &str,
    close_insert: bool,
    s: &State,
) -> El {
    let values: Vec<String> = options.iter().map(|(v, _)| v.clone()).collect();
    let value_refs: Vec<&str> = values.iter().map(|v| v.as_str()).collect();
    let sel = pill_selected(s, group, &value_refs);
    let mut menu = col()
        .key(key.to_string())
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .transition(enter_snap());
    for (i, (value, label)) in options.iter().enumerate() {
        menu = menu.child(menu_option_a(
            &format!("{key}/opt-{i}"),
            label,
            value == &sel,
            group,
            value,
            values.clone(),
            close_key,
            close_insert,
        ));
    }
    menu
}

/// The two real model options shared by the Default-model and
/// Summary-model menus.
fn model_options() -> [(String, String); 2] {
    [
        (
            "deepseek-v4.1-flash".to_string(),
            "deepseek-v4.1-flash".to_string(),
        ),
        ("kimi-k3".to_string(), "kimi-k3".to_string()),
    ]
}

/// A-only one-shot invalid shake (S21): x ±4px over ~0.24s, released —
/// the `main.rs` SHAKE_BEATS pattern widened to the review's ±4px.
static TOKENS_SHAKE_A: [Beat; 4] = [
    Beat::new(0.0).translate(0.0, 0.0),
    Beat::new(0.07).translate(-4.0, 0.0),
    Beat::new(0.15).translate(4.0, 0.0),
    Beat::new(0.24).translate(0.0, 0.0),
];

/// Max run tokens row (S4/S19/S21): label + helper left ("Stop a run after
/// this many tokens"), outlined numeric field right — a REAL `text_input`
/// (value left, comma-grouped specimen `120,000`, NO chevron, value kept)
/// with the inline invalid error entering under it. Bound to the scene's
/// existing `search` TextEdit (this file adds no State fields; the field
/// is unused by this scene's view) with the specimen value as its
/// placeholder in `TEXT`. The field shakes once on mount via
/// `TOKENS_SHAKE_A`; the error text enters on `enter_snap()`.
/// S23 [build] honesty debt stays open on purpose: a dedicated numeric
/// field with a real value and invalid-submit-only shake is owed in
/// `main.rs` (OQ3) — not faked in this variant file.
fn tokens_row_a(s: &State) -> El {
    let field = text_input(&s.search, body(14.0, 400.0))
        .key("a-val-tokens")
        .label("Max run tokens, currently 120,000".to_string())
        .placeholder("120,000", c(TEXT))
        .color(c(TEXT))
        .align_y(Align::Center)
        .h(36.0)
        .w_full()
        .px(12.0)
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .sequence(Sequence::new(&TOKENS_SHAKE_A).release())
        .on_edit(|st: &mut State| &mut st.search);
    let field_col = col().key("a-tokens-fieldcol").w(180.0).child(field).child(
        rich_text("Tokens must be a whole number", c(RED), body(13.0, 400.0))
            .key("a-row-tokens-invalid")
            .w_full()
            .mt(4.0)
            .transition(enter_snap()),
    );
    row()
        .key("a-row-tokens")
        .w_full()
        .center_y()
        .gap(16.0)
        .py(10.0)
        .child(
            col()
                .key("a-row-tokens/texts")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Max run tokens".to_string())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT)),
                )
                .child(wrap_a(
                    "a-row-tokens/summary",
                    "Stop a run after this many tokens.",
                )),
        )
        .child(field_col)
}

/// One group = one rounded surface block; small plain bold label above it.
/// `idx` staggers the page enter (S21): each group mounts on
/// `enter_snap()` delayed by `idx * 0.03`.
fn group_a(prefix: &str, title: &str, idx: usize, rows: Vec<El>) -> El {
    let mut block = col()
        .key(format!("{prefix}-block"))
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER))
        .px(16.0)
        .py(2.0);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            block = block.child(hairline(&format!("{prefix}-rule-{i}")));
        }
        block = block.child(r);
    }
    col()
        .key(format!("{prefix}-group"))
        .w_full()
        .gap(6.0)
        .transition(enter_snap())
        .enter_delay(idx as f32 * 0.03)
        .child(
            text(title.to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(block)
}

/// A-only static Save pill for the footer-state specimen frames (S22):
/// same fixed 104px width and fills/labels as `save_button_a` per state,
/// but a plain frame (no press role) inside the labelled specimen box —
/// the live footer pill above stays the wired control. Saving pulses on
/// the same paced opacity loop as the production pill.
fn save_pill_frame_a(key: &str, state: &str) -> El {
    let (fill, label_colour, label, border): (&str, &str, &str, Option<&str>) = match state {
        "saving" => (BUBBLE_BOT, TEXT, "Saving\u{2026}", Some(BORDER3)),
        "saved" | "clean" => (SURFACE2, TEXT3, "Save", None),
        _ => (TEXT, APP_BG, "Save", None),
    };
    let mut pill = el()
        .key(key.to_string())
        .w(104.0)
        .h(36.0)
        .center()
        .radius(18.0)
        .fill(c(fill));
    if let Some(b) = border {
        pill = pill.border(1.0, c(b));
    }
    let mut label_el = text(label.to_string())
        .font(body(13.5, 600.0))
        .color(c(label_colour));
    if state == "saving" {
        label_el = label_el.looping(LoopSpec::opacity(1.2, 0.0, 0.35, 1.0).fps(30.0));
    }
    pill.child(label_el)
}

/// A-only labelled footer-state frame (S22): one mini bar at production
/// pill sizes — state name, status (drawn check on Saved), and the
/// fixed-104px Save frame for `state`. (Mini-bar: no Revert pill — the
/// pinned main footer above shows Revert; these frames prove the
/// status + Save states S22 names, and fit the specimen column.)
fn footer_frame_a(key: &str, name: &str, status: &str, state: &str) -> El {
    let mut status_row = row()
        .key(format!("{key}/status-row"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .gap(6.0);
    if state == "saved" {
        status_row = status_row.child(check_icon_a(&format!("{key}/status-check"), TEXT2));
    }
    status_row = status_row.child(
        text(status.to_string())
            .shrink()
            .min_w(0.0)
            .truncate()
            .font(body(13.0, 500.0))
            .color(c(if state == "clean" { TEXT3 } else { TEXT2 })),
    );
    row()
        .key(key.to_string())
        .w_full()
        .center_y()
        .gap(12.0)
        .child(
            text(name.to_string())
                .key(format!("{key}/name"))
                .w(56.0)
                .shrink()
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(status_row)
        .child(save_pill_frame_a(&format!("{key}/save"), state))
}

/// A-only state-frames specimen box (S22/S24), docked at the end of the
/// scroll column after Compaction: below the fold in the 800px main snap
/// (default scene shows the model popover CLOSED, summary readable, dirty
/// footer pinned), visible in the tall capture. Clearly labelled specimen,
/// not shipped UI. Contents, all at production sizes:
/// - model dropdown OPEN specimen — a wired replica pill (272px)
///   defaulting open via its own closed-key, menu in flow under it;
/// - ON + OFF switches at 100% (46×26, S24 full-width rim on ON, S26
///   strengthened ON track);
/// - four footer frames: Clean / Dirty / Saving / Saved (S22).
fn specimens_a(s: &State) -> El {
    let spec_val = pill_selected(s, "a-spec-model/sel", &["deepseek-v4.1-flash", "kimi-k3"]);
    let spec_open = !s.expanded.contains("a-spec-model/closed");
    let mut pop_col = col()
        .key("a-spec-popover")
        .w_full()
        .gap(4.0)
        .child(
            text("Model dropdown \u{2014} open specimen".to_string())
                .key("a-spec-popover-caption")
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(dropdown_pill_a(
            "a-spec-model",
            "Default model specimen",
            &spec_val,
            Some(272.0),
            None,
            "a-spec-model/closed",
            spec_open,
            None,
        ));
    if spec_open {
        // Menu in flow under the replica pill (the production pill floats
        // its menu; here the specimen sits in the specimen grid, so flow
        // keeps the following rows clear). Pressing the replica pill
        // toggles `a-spec-model/closed`, closing chevron + menu together.
        pop_col = pop_col.child(
            pill_menu_a(
                "a-spec-model-menu",
                &model_options(),
                "a-spec-model/sel",
                "a-spec-model/closed",
                true,
                s,
            )
            .mt(4.0),
        );
    }
    let switch_row = row()
        .key("a-spec-switches")
        .w_full()
        .center_y()
        .gap(24.0)
        .child(
            row()
                .key("a-spec-switch-on-row")
                .center_y()
                .gap(8.0)
                .child(switch_a("a-spec-switch-on", "Specimen switch on", true, s))
                .child(
                    text("On".to_string())
                        .key("a-spec-switch-on-word")
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2)),
                ),
        )
        .child(
            row()
                .key("a-spec-switch-off-row")
                .center_y()
                .gap(8.0)
                .child(switch_a(
                    "a-spec-switch-off",
                    "Specimen switch off",
                    false,
                    s,
                ))
                .child(
                    text("Off".to_string())
                        .key("a-spec-switch-off-word")
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2)),
                ),
        );
    let mut frames = col().key("a-spec-footers").w_full().gap(6.0);
    for (key, name, status, state) in [
        (
            "a-spec-footer-clean",
            "Clean",
            "No unsaved changes",
            "clean",
        ),
        ("a-spec-footer-dirty", "Dirty", "Unsaved changes", "dirty"),
        ("a-spec-footer-saving", "Saving", "Saving\u{2026}", "saving"),
        ("a-spec-footer-saved", "Saved", "Saved", "saved"),
    ] {
        frames = frames.child(footer_frame_a(key, name, status, state));
    }
    // Two-column specimen grid so every frame fits the 1280x1400 tall
    // capture below Compaction: open popover + switches left (272px,
    // the specimen pill width), footer-state frames right.
    let left = col()
        .key("a-spec-left")
        .w(272.0)
        .shrink()
        .gap(6.0)
        .child(pop_col)
        .child(
            col()
                .key("a-spec-switch-col")
                .w_full()
                .gap(4.0)
                .child(
                    text("Switch track \u{2014} ON / OFF at 100%".to_string())
                        .key("a-spec-switches-caption")
                        .font(body(13.0, 600.0))
                        .color(c(TEXT2)),
                )
                .child(switch_row),
        );
    let right = col()
        .key("a-spec-right")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .child(
            text("Footer states \u{2014} specimen only".to_string())
                .key("a-spec-footers-caption")
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(frames);
    col()
        .key("a-specimens")
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER))
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .child(
            text("State frames \u{2014} specimen only".to_string())
                .key("a-specimens-title")
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(
            row()
                .key("a-spec-grid")
                .w_full()
                .gap(16.0)
                .child(left)
                .child(right),
        )
}

fn variant_a(s: &State) -> El {
    let wot_id = default_wot(s);
    // The default wot's own mini blob beside its name in the pill (S3 owner
    // context, identity §1.2) — the only per-wot colour in global Settings.
    // Pill selections + open states live in `expanded` (S14): model menu
    // is CLOSED by default (S22 closed-popover main frame — the summary
    // under Default model stays fully readable) and opens on press; the
    // open popover is proven by the wired press and the specimen replica
    // at the end of the scroll column (`specimens_a`). The wot pill's
    // mini blob is shown only while the default wot itself is selected.
    let model_opts = model_options();
    let model_val = pill_selected(s, "a-val-model/sel", &["deepseek-v4.1-flash", "kimi-k3"]);
    let model_open = s.expanded.contains("a-val-model/open");
    let wot_val = pill_selected(s, "a-val-wot/sel", &[wot_id.as_str(), "data-bot"]);
    let wot_open = s.expanded.contains("a-val-wot/open");
    let wot_blob = if wot_val == wot_id {
        s.bots
            .iter()
            .find(|b| b.is_default)
            .map(|b| avatar(b, 18.0, 0, false))
    } else {
        None
    };
    let wot_opts: [(String, String); 2] = [
        (wot_id.clone(), wot_id.clone()),
        ("data-bot".to_string(), "data-bot".to_string()),
    ];

    // S3: Default model + Default wot side by side, small muted label ABOVE
    // each outlined pill (6px gap), consequence summaries below at 13px.
    // The model menu is a floating popover 4px under its pill at the pill's
    // width (S12) — flow never moves; the model consequence sentence sits
    // full-width under the fields block.
    let model_col = col()
        .key("a-field-model")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text("Default model".to_string())
                .key("a-field-model-label")
                .font(body(13.0, 500.0))
                .color(c(TEXT3)),
        )
        .child(
            dropdown_pill_a(
                "a-val-model",
                "Default model",
                &model_val,
                None,
                None,
                "a-val-model/open",
                model_open,
                // The open menu renders at fields-block level below (last
                // child, painted over the summary it floats above).
                None,
            )
            .mt(6.0),
        );
    let wot_col = col()
        .key("a-field-wot")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text("Default wot".to_string())
                .key("a-field-wot-label")
                .font(body(13.0, 500.0))
                .color(c(TEXT3)),
        )
        .child(
            dropdown_pill_a(
                "a-val-wot",
                "Default wot",
                &wot_val,
                None,
                wot_blob,
                "a-val-wot/open",
                wot_open,
                Some(pill_menu_a(
                    "a-wot-menu",
                    &wot_opts,
                    "a-val-wot/sel",
                    "a-val-wot/open",
                    false,
                    s,
                )),
            )
            .mt(6.0),
        )
        .child(wrap_a("a-row-wot-summary", "New chats open with this wot.").mt(6.0));
    let mut fields_block = col()
        .key("a-fields")
        .w_full()
        .py(10.0)
        .child(
            row()
                .key("a-fields-row")
                .w_full()
                .gap(16.0)
                .child(model_col)
                .child(wot_col),
        )
        .child(wrap_a("a-row-model-summary", LONG_SUMMARY).mt(8.0));
    if model_open {
        // S12/S20 popover: last child of the fields block so it paints
        // OVER the summary it floats above. Its width comes from layout,
        // not a constant: an absolutely-positioned row (pinned to the
        // block's top-left, out of flow) whose first cell is a grow-1
        // column exactly the model pill's column — the menu is that
        // cell's child, `w_full` at pill width, 4px under the pill
        // (block py10 + label + mt6 + pill 36 + gap 4 ≈ y72).
        fields_block = fields_block.child(
            row()
                .key("a-model-menu-row")
                .absolute(0.0, 0.0)
                .w_full()
                .gap(16.0)
                .child(
                    col()
                        .key("a-model-menu-cell")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(
                            pill_menu_a(
                                "a-model-menu",
                                &model_opts,
                                "a-val-model/sel",
                                "a-val-model/open",
                                false,
                                s,
                            )
                            .absolute(0.0, 72.0),
                        ),
                )
                .child(
                    col()
                        .key("a-model-menu-cell-2")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    // S2: Effort and Approval are full-width segmented tracks under
    // label + consequence summary — never dropdown menus.
    let effort_block = col()
        .key("a-row-effort")
        .w_full()
        .py(10.0)
        .child(
            text("Effort".to_string())
                .font(body(13.5, 600.0))
                .color(c(TEXT)),
        )
        .child(
            wrap_a(
                "a-row-effort-summary",
                "Higher effort spends more thinking before answering.",
            )
            .mt(2.0),
        )
        .child(segmented_a("a-seg-effort", s, &["Low", "Medium", "High"], 2).mt(8.0));
    let approval_block = col()
        .key("a-row-approval")
        .w_full()
        .py(10.0)
        .child(
            text("Approval mode".to_string())
                .font(body(13.5, 600.0))
                .color(c(TEXT)),
        )
        .child(
            wrap_a(
                "a-row-approval-summary",
                "Reads and workspace writes run freely. Riskier commands ask first.",
            )
            .mt(2.0),
        )
        .child(segmented_a("a-seg-approval", s, &["Ask", "Auto", "Yolo"], 1).mt(8.0));

    let basics = group_a(
        "a-basics",
        "Basics",
        0,
        vec![fields_block, effort_block, approval_block],
    );
    let learning = group_a(
        "a-learning",
        "Learning",
        1,
        vec![
            row_a(
                "a-row-passive",
                "Passive learning",
                Some("Skill reviews, dreaming and housekeeping run in the background."),
                switch_a("a-val-passive", "Passive learning", true, s),
            ),
            // Neutral off specimen, paired with the on switch directly above.
            row_a(
                "a-row-embeddings",
                "Embeddings",
                Some("Keyword recall only until an embeddings endpoint is set."),
                switch_a("a-val-embeddings", "Embeddings", false, s),
            ),
        ],
    );
    let guard = group_a(
        "a-guard",
        "Guard",
        2,
        vec![
            row_a(
                "a-row-stuck",
                "Stuck detection",
                Some("Pauses a run that loops or repeats the same error."),
                switch_a("a-val-stuck", "Stuck detection", true, s),
            ),
            tokens_row_a(s),
        ],
    );
    // S15 (OQ5): compaction tier is a segmented track like Effort/Approval
    // (Auto + the other tiers), full-width under label + consequence
    // summary. The Summary-model pill keeps a dropdown; its long default
    // value truncates inside the fixed 216px pill (S16 ugly-data specimen)
    // and its own floating menu opens on press (S14).
    let summary_val = pill_selected(
        s,
        "a-val-summary-model/sel",
        &["deepseek-v4.1-flash-long-context", "kimi-k3"],
    );
    let summary_open = s.expanded.contains("a-val-summary-model/open");
    let summary_opts: [(String, String); 2] = [
        (
            "deepseek-v4.1-flash-long-context".to_string(),
            "deepseek-v4.1-flash-long-context".to_string(),
        ),
        ("kimi-k3".to_string(), "kimi-k3".to_string()),
    ];
    let tier_block = col()
        .key("a-row-method")
        .w_full()
        .py(10.0)
        .child(
            text("Compaction tier".to_string())
                .font(body(13.5, 600.0))
                .color(c(TEXT)),
        )
        .child(
            wrap_a(
                "a-row-method-summary",
                "Auto picks the cheapest tier that fits the model in use.",
            )
            .mt(2.0),
        )
        .child(segmented_a("a-seg-tier", s, &["Auto", "Shake", "Snap", "Summary"], 0).mt(8.0));
    let compaction = group_a(
        "a-compaction",
        "Compaction",
        3,
        vec![
            tier_block,
            row_a(
                "a-row-summary-model",
                "Summary model",
                Some("Used to summarize older context when a session is compacted."),
                dropdown_pill_a(
                    "a-val-summary-model",
                    "Summary model",
                    &summary_val,
                    Some(216.0),
                    None,
                    "a-val-summary-model/open",
                    summary_open,
                    Some(pill_menu_a(
                        "a-summary-menu",
                        &summary_opts,
                        "a-val-summary-model/sel",
                        "a-val-summary-model/open",
                        false,
                        s,
                    )),
                ),
            ),
        ],
    );

    // S11/S14: left rail inside the page (~200px, hairline divider at its
    // right) with drawn-shape 16×16 icons (gear/sliders/book/shield/stack/
    // dots). General is selected by default; pressing a row stores the
    // single `a-rail/sel/{label}` selection. The pane below still scrolls
    // as one column of grouped cards (A's one-scroll rule).
    let rail_sel = RAIL_LABELS
        .iter()
        .find(|l| s.expanded.contains(&format!("a-rail/sel/{l}")))
        .copied()
        .unwrap_or("General");
    let rail_items: [(&str, &str, &str); 6] = [
        ("a-rail-general", "gear", "General"),
        ("a-rail-basics", "sliders", "Basics"),
        ("a-rail-learning", "book", "Learning"),
        ("a-rail-guard", "shield", "Guard"),
        ("a-rail-compaction", "stack", "Compaction"),
        ("a-rail-embeddings", "dots", "Embeddings"),
    ];
    let mut rail = col()
        .key("a-rail")
        .w(200.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .px(12.0)
        .pt(20.0)
        .gap(2.0);
    for (key, kind, label) in rail_items.iter() {
        rail = rail.child(rail_item_a(key, kind, label, *label == rail_sel));
    }

    // Right-pane header: title left, quiet drawn-X close circle top-right
    // (S17: two 12×2 bars rotated ±45°, never a glyph). No hairline under
    // the header — spacing alone separates it (§3.1).
    let header = row()
        .key("a-header")
        .w_full()
        .center_y()
        .child(page_title("a-title"))
        .child(el().key("a-header-spacer").grow(1.0).shrink().min_w(0.0))
        .child(
            el().key("a-close")
                .role("button")
                .label("Close settings".to_string())
                .size(32.0, 32.0)
                .center()
                .radius(16.0)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|st: &mut State| toggle_expanded(st, "a-close/closed"))
                .child(
                    el().key("a-close-bar-a")
                        .absolute(10.0, 15.0)
                        .size(12.0, 2.0)
                        .radius(1.0)
                        .fill(c(TEXT2))
                        .rotate(0.785),
                )
                .child(
                    el().key("a-close-bar-b")
                        .absolute(10.0, 15.0)
                        .size(12.0, 2.0)
                        .radius(1.0)
                        .fill(c(TEXT2))
                        .rotate(-0.785),
                ),
        );

    let settings_closed = s.expanded.contains("a-close/closed");
    let mut inner = col()
        .key("a-inner")
        .w_full()
        .max_w(720.0)
        .px(24.0)
        .pt(16.0)
        .pb(16.0)
        .child(header);
    if settings_closed {
        // S19: Close × toggles this closed specimen in `expanded` —
        // quiet words + a wired Reopen pill (same toggle key).
        inner = inner.child(
            col()
                .key("a-closed")
                .w_full()
                .mt(48.0)
                .gap(12.0)
                .child(
                    text("Settings closed".to_string())
                        .key("a-closed-title")
                        .font(body(16.0, 600.0))
                        .color(c(TEXT)),
                )
                .child(
                    text("Reopen to change defaults \u{2014} nothing was saved.".to_string())
                        .key("a-closed-summary")
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3)),
                )
                .child(
                    row().key("a-reopen-row").mt(4.0).child(
                        el().key("a-reopen")
                            .role("button")
                            .label("Reopen settings".to_string())
                            .h(36.0)
                            .px(16.0)
                            .center()
                            .radius(18.0)
                            .fill(c(SURFACE2))
                            .border(1.0, c(BORDER2))
                            .hover_fill(c(BUBBLE_BOT))
                            .press_scale(0.97)
                            .token_press_motion(motion::INSTANT, motion::SNAP)
                            .motion(motion::SNAP)
                            .on_press(|st: &mut State| toggle_expanded(st, "a-close/closed"))
                            .child(
                                text("Reopen settings".to_string())
                                    .font(body(13.5, 500.0))
                                    .color(c(TEXT2)),
                            ),
                    ),
                ),
        );
    } else {
        inner = inner
            .child(basics.mt(16.0))
            .child(learning.mt(20.0))
            .child(guard.mt(20.0))
            .child(compaction.mt(20.0))
            // S22/S24 evidence frames: below the fold at 800px, in the
            // tall capture — open popover, ON/OFF switches, footer states.
            .child(specimens_a(s).mt(16.0));
    }

    // S7/S18: pinned footer bar for the right pane (outside the scroll,
    // hairline on top, same 720/24 measure as the scroll content). Left:
    // the quiet status paired with the fixed-width neutral Save. The three
    // states cycle on press in `expanded`: dirty ("Unsaved changes", Save
    // enabled) → saving ("Saving…" status + button) → saved (drawn check +
    // "Saved", Save disabled `SURFACE2`/`TEXT3`); Revert resets to dirty.
    let save_state = if s.expanded.contains("a-savebar/saved") {
        "saved"
    } else if s.expanded.contains("a-savebar/saving") {
        "saving"
    } else {
        "dirty"
    };
    let status_text = match save_state {
        "saving" => "Saving\u{2026}",
        "saved" => "Saved",
        _ => "Unsaved changes",
    };
    let mut status_row = row()
        .key("a-savebar-status-row")
        .w_full()
        .center_y()
        .gap(6.0);
    if save_state == "saved" {
        status_row = status_row.child(check_icon_a("a-savebar-status-check", TEXT2));
    }
    status_row = status_row.child(
        text(status_text.to_string())
            .key("a-savebar-status")
            .font(body(13.0, 500.0))
            .color(c(TEXT2)),
    );
    let footer = col()
        .key("a-savebar")
        .w_full()
        .shrink()
        .child(hairline("a-savebar-rule"))
        .child(
            row()
                .key("a-savebar-row")
                .w_full()
                .max_w(720.0)
                .px(24.0)
                .py(10.0)
                .center_y()
                .gap(12.0)
                .child(
                    col()
                        .key("a-savebar-status-wrap")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(status_row),
                )
                .child(
                    el().key("a-revert")
                        .role("button")
                        .label("Revert".to_string())
                        .h(36.0)
                        .px(16.0)
                        .center()
                        .radius(18.0)
                        .border(1.0, c(BORDER2))
                        .hover_fill(c(SURFACE2))
                        .press_scale(0.97)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|st: &mut State| {
                            st.expanded.remove("a-savebar/saving");
                            st.expanded.remove("a-savebar/saved");
                        })
                        .child(
                            text("Revert".to_string())
                                .font(body(13.5, 500.0))
                                .color(c(TEXT2)),
                        ),
                )
                .child(save_button_a("a-save", save_state)),
        );

    // Modal shell: rail | hairline | right pane (scroll + pinned save bar;
    // the save bar is part of the closed specimen's absence when closed).
    let mut pane = col().key("a-pane").grow(1.0).shrink().min_w(0.0).child(
        col()
            .key("a-scroll")
            .w_full()
            .grow(1.0)
            .shrink()
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .scroll_edge_fade(16.0)
            .child(inner),
    );
    if !settings_closed {
        pane = pane.child(footer);
    }
    row()
        .key("variant-settings-a")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(rail)
        .child(el().key("a-rail-divider").w(1.0).h_full().fill(c(BORDER)))
        .child(pane)
}

// ---------------------------------------------------------------- variant B

fn nav_item(key: &str, label: &str, selected: bool) -> El {
    el().key(key.to_string())
        .label(label.to_string())
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .radius(10.0)
        .child(
            text(label.to_string())
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(c(if selected { MENTION } else { TEXT2 })),
        )
}

/// Flat row, no surface block: label left, value big right with the
/// explanation small underneath it.
fn row_b(key: &str, label: &str, value: &str, explanation: &str) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .gap(24.0)
        .py(14.0)
        .child(
            col()
                .key(format!("{key}/label"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(label.to_string())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT)),
                ),
        )
        .child(
            col()
                .key(format!("{key}/value"))
                .w(320.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .key(format!("{key}/value-row"))
                        .w_full()
                        .justify_end()
                        .child(
                            text(value.to_string())
                                .font(body(17.0, 600.0))
                                .color(c(TEXT)),
                        ),
                )
                .child(wrap(&format!("{key}/explanation"), explanation)),
        )
}

fn variant_b(s: &State) -> El {
    let wot = default_wot(s);
    let mut basics = col().key("b-basics").w_full();
    let rows: [(&str, &str, &str, &str); 4] = [
        (
            "b-row-model",
            "Default model",
            "deepseek-v4.1-flash",
            LONG_SUMMARY,
        ),
        (
            "b-row-effort",
            "Effort",
            "High",
            "How much thinking to spend before answering.",
        ),
        (
            "b-row-approval",
            "Approval mode",
            "Auto",
            "Reads and workspace writes run freely. Riskier commands ask first.",
        ),
        (
            "b-row-wot",
            "Default wot",
            "",
            "New chats start with this wot.",
        ),
    ];
    for (i, (key, label, value, expl)) in rows.iter().enumerate() {
        if i > 0 {
            basics = basics.child(hairline(&format!("b-rule-{i}")));
        }
        let v = if key.ends_with("wot") {
            wot.as_str()
        } else {
            value
        };
        basics = basics.child(row_b(key, label, v, expl));
    }

    let nav = col()
        .key("b-nav")
        .w(224.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .px(12.0)
        .pt(24.0)
        .gap(2.0)
        .child(nav_item("b-nav-general", "General", false))
        .child(nav_item("b-nav-basics", "Basics", true))
        .child(nav_item("b-nav-learning", "Learning", false))
        .child(nav_item("b-nav-guard", "Guard", false))
        .child(nav_item("b-nav-compaction", "Compaction", false))
        .child(nav_item("b-nav-embeddings", "Embeddings", false));

    let inner = col()
        .key("b-inner")
        .w_full()
        .max_w(760.0)
        .px(36.0)
        .pt(28.0)
        .pb(28.0)
        .child(page_title("b-title"))
        .child(
            text("Basics".to_string())
                .key("b-section")
                .mt(26.0)
                .mb(6.0)
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(basics)
        .child(
            row()
                .key("b-save-row")
                .w_full()
                .mt(24.0)
                .justify_end()
                .child(save_button("b-save")),
        );

    row()
        .key("variant-settings-b")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(nav)
        .child(el().key("b-divider").w(1.0).h_full().fill(c(BORDER)))
        .child(
            col()
                .key("b-scroll")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_edge_fade(16.0)
                .child(inner),
        )
}

// ---------------------------------------------------------------- entry

pub fn variant_settings(s: &State, which: u8) -> El {
    match which {
        1 => variant_a(s),
        _ => variant_b(s),
    }
}
