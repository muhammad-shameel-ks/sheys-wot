//! How hard the model thinks: one thick slider, in the model picker and in Settings. It fills in
//! the chat wot's colour, stronger the further it goes, with particles drifting through it that rush at the very top.
use crate::settings_page::EffortOption;
use crate::*;
use rune::{Drag, Phase};

const TRACK_H: f32 = 32.0;
const KNOB: f32 = 28.0;
/// Gap between the knob and the track's edge.
const INSET: f32 = (TRACK_H - KNOB) / 2.0;
const DOT: f32 = 4.0;

/// What setting a level does (the composer's chat, or the Settings form).
pub(crate) type SetEffort = fn(&mut State, &str, &mut Tx);

/// How far a particle flies, and its way there: in and out of sight, at an even pace. The fill
/// clips them, so they stream through it whatever its width.
const FLIGHT: f32 = 120.0;
const fn flight(secs: f64) -> [Beat; 4] {
    const fn at(t: f64, x: f32, opacity: f32) -> Beat {
        Beat::new(t)
            .translate(x, 0.0)
            .opacity(opacity)
            .easing(Easing::LINEAR)
    }
    [
        at(0.0, 0.0, 0.0),
        at(secs * 0.25, FLIGHT * 0.25, 1.0),
        at(secs * 0.7, FLIGHT * 0.7, 1.0),
        at(secs, FLIGHT, 0.0),
    ]
}
/// Calm, steady, quick, and the rush of the top level.
static FLIGHTS: [[Beat; 4]; 4] = [flight(4.0), flight(2.6), flight(1.6), flight(0.55)];

/// Particles streaming through a fill `w` wide. `strength` (0–1) makes them more and faster.
fn particles(prefix: &str, w: f32, strength: f32, top: bool) -> Vec<El> {
    let pace = if top {
        3
    } else {
        ((strength * 3.0) as usize).min(2)
    };
    let beats = &FLIGHTS[pace];
    let secs = beats[3].at;
    let count = [5, 7, 9, 18][pace];
    (0..count)
        .map(|i| {
            // Scattered, but the same every time.
            let scatter = |k: f32| (i as f32 * k + 0.37).fract();
            let size = 1.5 + scatter(0.3247);
            // At full speed they stretch into streaks.
            let len = if top { size * 4.0 } else { size };
            let (from, to) = (-FLIGHT * 0.5, w - FLIGHT * 0.5);
            el().key(format!("{prefix}-particle-{pace}-{i}"))
                .absolute(
                    from + (to - from) * scatter(0.6180),
                    5.0 + (TRACK_H - 12.0) * scatter(0.7549),
                )
                .size(len, size)
                .radius(size / 2.0)
                .fill(Color::WHITE.alpha(0.55 + 0.4 * scatter(0.4142)))
                .sequence(
                    Sequence::new(beats)
                        .delay(secs * f64::from(scatter(0.5698)))
                        .fps(60.0)
                        .repeating(),
                )
        })
        .collect()
}

/// The stop under `x` on a track `w` wide with `n` stops.
fn stop_at(x: f32, w: f32, n: usize) -> usize {
    let step = (w - TRACK_H) / n.saturating_sub(1).max(1) as f32;
    (((x - TRACK_H / 2.0) / step).round().max(0.0) as usize).min(n.saturating_sub(1))
}

/// The slider for one model's levels. The first option is Auto: the far left, nothing filled.
/// Stops are keyed `{prefix}/{value}`. A model with no levels to choose says so instead.
pub(crate) fn slider(
    prefix: &str,
    w: f32,
    options: &[EffortOption],
    default_wire: &str,
    accent: Color,
    focused: bool,
    set: SetEffort,
) -> El {
    let n = options.len();
    let sel = options.iter().position(|o| o.active).unwrap_or(0);
    let value = options.get(sel).map_or("auto", |o| o.value.as_str());
    let name = reasoning_wire_label(value);
    let top = n > 2 && sel == n - 1;
    let small = |key: String, t: &str, col: Color| {
        text(t.to_string())
            .key(key)
            .font(body(12.0, 400.0))
            .color(col)
            .shrink()
    };
    // Under the track, always one line high so nothing jumps.
    let mut note = row()
        .key(format!("{prefix}-caption"))
        .w_full()
        .h(18.0)
        .mt(8.0)
        .gap(8.0)
        .center();
    if top {
        note = note.child(small(
            format!("{prefix}-note"),
            "Uses your limits faster",
            accent,
        ));
    } else if sel == 0 {
        note = note.child(small(
            format!("{prefix}-note"),
            "The model decides",
            c(TEXT3),
        ));
    }
    if value == default_wire {
        note = note.child(small(
            format!("{prefix}-default/{value}"),
            "Default",
            c(MUTED),
        ));
    }
    let block = col().key(format!("{prefix}-slider")).w(w).center().child(
        text(name.clone())
            .key(format!("{prefix}-name"))
            .font(body(17.0, 600.0))
            .color(if sel == 0 { c(TEXT) } else { accent })
            .motion(motion::SNAP),
    );
    if n < 2 {
        return block.child(note);
    }

    let step = (w - TRACK_H) / (n - 1) as f32;
    let centre = |i: usize| TRACK_H / 2.0 + step * i as f32;
    let strength = sel as f32 / (n - 1) as f32;
    let mut fill = el()
        .key(format!("{prefix}-fill"))
        .absolute(0.0, 0.0)
        .size(centre(sel) + TRACK_H / 2.0, TRACK_H)
        .radius(TRACK_H / 2.0)
        .fill(accent.alpha(if sel == 0 {
            0.0
        } else {
            0.55 + 0.45 * strength
        }))
        .motion(motion::MORPH);
    if top {
        // The wot's colour, from deep to a shade of violet.
        fill = fill.linear_gradient(
            std::f32::consts::FRAC_PI_2,
            [
                (0.0, accent.mix(fixed("#1d2bd8"), 0.45)),
                (0.55, accent),
                (1.0, accent.mix(fixed("#a855f7"), 0.6)),
            ],
        );
    }
    if sel > 0 && crate::ambient_animations() {
        fill = fill.clip_rounded(TRACK_H / 2.0).children(particles(
            prefix,
            centre(sel),
            strength,
            top,
        ));
    }
    let values: Vec<String> = options.iter().map(|o| o.value.clone()).collect();
    let set = pane::told(move |st: &mut State, wire: String, tx: &mut Tx| set(st, &wire, tx));
    let mut track = el()
        .key(format!("{prefix}-track"))
        .role("slider")
        .label(format!("Thinking: {name}"))
        .size(w, TRACK_H)
        .shrink_by(0.0)
        .mt(12.0)
        .radius(TRACK_H / 2.0)
        .fill(c(BORDER2))
        .on_drag(move |st: &mut State, d: &mut Drag, tx: &mut Tx| {
            if matches!(d.phase, Phase::Down | Phase::Move) {
                set(st, values[stop_at(d.x, w, n)].clone(), tx);
                // A drag lands its changes at once by default; here the glide is the point.
                tx.animated();
            }
        })
        .child(fill);
    for (i, o) in options.iter().enumerate() {
        // A stop is as wide as its share of the track, so it can be found and pressed by name.
        let share = step.min(KNOB);
        track = track.child(
            el().key(format!("{prefix}/{}", o.value))
                .absolute(centre(i) - share / 2.0, INSET)
                .size(share, KNOB)
                .center()
                .child(el().size(DOT, DOT).radius(DOT / 2.0).fill(if i <= sel {
                    Color::WHITE.alpha(if top { 0.0 } else { 0.45 })
                } else {
                    c(MUTED)
                })),
        );
    }
    let knob = el()
        .key(format!("{prefix}-knob"))
        .absolute(centre(sel) - KNOB / 2.0, INSET)
        .size(KNOB, KNOB)
        .radius(KNOB / 2.0)
        .fill(Color::WHITE)
        .shadow(1.0, 6.0, Color::BLACK.alpha(0.35))
        .border(
            2.0,
            if focused {
                c(TEXT3)
            } else {
                Color::TRANSPARENT
            },
        )
        .motion(motion::MORPH);
    block.child(track.child(knob)).child(note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_lands_on_the_nearest_stop() {
        let (w, n) = (168.0, 7);
        assert_eq!(stop_at(-20.0, w, n), 0);
        assert_eq!(stop_at(TRACK_H / 2.0, w, n), 0);
        assert_eq!(stop_at(w / 2.0, w, n), 3);
        assert_eq!(stop_at(w - TRACK_H / 2.0, w, n), 6);
        assert_eq!(stop_at(w + 50.0, w, n), 6);
        assert_eq!(stop_at(40.0, w, 1), 0);
    }
}
