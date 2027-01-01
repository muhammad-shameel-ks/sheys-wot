//! Face editor: draw a wot's avatar blob — shape, colours, body, corners,
//! eyes, resting mood and accessory — with a live, animatable preview.
//!
//! Saves the whole look with `set_bot_appearance` (a look equal to the
//! wot's derived default is sent as `null`, i.e. "no custom face"). Wots
//! can change faces too (`wots` tool `face` action); the 3 s roster
//! re-list brings those in.
use crate::*;
use rune::{Drag, Phase};

/// Slider track width (fixed: a percentage width can't be read back for
/// the drag mapping).
const TRACK_W: f32 = 210.0;
const KNOB: f32 = 16.0;

/// Expressions the preview can act out (label, expression).
const PREVIEW_EXPRS: [(&str, Expr); 10] = [
    ("Resting", Expr::Idle),
    ("Thinking", Expr::Thinking),
    ("Replying", Expr::Replying),
    ("Reading", Expr::Reading),
    ("Editing", Expr::Editing),
    ("Command", Expr::Command),
    ("Web", Expr::Web),
    ("Skill", Expr::Skill),
    ("Approval", Expr::NeedsApproval),
    ("Error", Expr::Error),
];

const SHAPE_NAMES: [&str; SHAPE_COUNT] = [
    "Circle", "Squircle", "Blob", "Sparkle", "Capsule", "Diamond", "Egg", "Pebble", "Heart",
    "Ghost", "Cloud", "Hexagon", "Clover", "Burst",
];

/// Swatches: (light, base). The first six are the built-in accents.
const PALETTE: [(&str, &str); 14] = [
    ("#3ee6d2", "#14b8a6"),
    ("#b79cff", "#8b5cf6"),
    ("#ff9ed2", "#ec4899"),
    ("#8fc2ff", "#3b82f6"),
    ("#86efac", "#22c55e"),
    ("#ffb067", "#f97316"),
    ("#ff8a8a", "#ef4444"),
    ("#ffe07a", "#eab308"),
    ("#a5b4fc", "#6366f1"),
    ("#d9f99d", "#84cc16"),
    ("#fda4af", "#e11d48"),
    ("#67e8f9", "#0891b2"),
    ("#e5e7eb", "#9ca3af"),
    ("#fcd34d", "#b45309"),
];

pub struct FaceEditorState {
    pub open: bool,
    pub bot: String,
    pub draft: Look,
    /// The look loaded when the editor opened; the draft is dirty when it
    /// differs (blocks Escape/backdrop/X discard).
    pub original: Look,
    /// Colour sliders (drive `draft.light`/`base`): hue 0–360, saturation
    /// and lightness 0–1, gradient spread (lightness gap) and hue shift of
    /// the light stop.
    pub hue: f32,
    pub sat: f32,
    pub lum: f32,
    pub spread: f32,
    pub shift: f32,
    pub light_hex: TextEdit,
    pub base_hex: TextEdit,
    /// Index into `PREVIEW_EXPRS`.
    pub preview: usize,
    /// Preview as if running (breathing, blinking, widened eyes).
    pub animate: bool,
    /// Seed for Randomize (advanced on every press).
    seed: u64,
}

impl Default for FaceEditorState {
    fn default() -> Self {
        Self {
            open: false,
            bot: String::new(),
            draft: Look::derived("default"),
            original: Look::derived("default"),
            hue: 0.0,
            sat: 0.0,
            lum: 0.0,
            spread: 0.0,
            shift: 0.0,
            light_hex: TextEdit::new(""),
            base_hex: TextEdit::new(""),
            preview: 0,
            animate: false,
            seed: 0x9e37_79b9_7f4a_7c15,
        }
    }
}

// ------------------------------------------------------------ colour math

fn hex_rgb(hex: &str) -> (f32, f32, f32) {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    (
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
        (v & 0xff) as f32 / 255.0,
    )
}

fn rgb_hex((r, g, b): (f32, f32, f32)) -> String {
    let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", q(r), q(g), q(b))
}

fn hsl_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    (r + m, g + m, b + m)
}

fn rgb_hsl((r, g, b): (f32, f32, f32)) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, s.min(1.0), l)
}

/// Point the colour sliders at the draft's current stops.
fn sliders_from_colors(f: &mut FaceEditorState) {
    let (h, s, l) = rgb_hsl(hex_rgb(&f.draft.base));
    let (lh, _, ll) = rgb_hsl(hex_rgb(&f.draft.light));
    f.hue = h;
    f.sat = s;
    f.lum = l;
    f.spread = (ll - l).clamp(0.0, 0.45);
    f.shift = ((lh - h + 540.0).rem_euclid(360.0) - 180.0).clamp(-60.0, 60.0);
}

fn sync_hex_fields(f: &mut FaceEditorState) {
    f.light_hex = TextEdit::new(f.draft.light.clone());
    f.base_hex = TextEdit::new(f.draft.base.clone());
}

/// Rebuild both stops from the colour sliders.
fn recolor(f: &mut FaceEditorState) {
    f.draft.base = rgb_hex(hsl_rgb(f.hue, f.sat, f.lum));
    f.draft.light = rgb_hex(hsl_rgb(
        f.hue + f.shift,
        f.sat,
        (f.lum + f.spread).min(0.95),
    ));
    sync_hex_fields(f);
}

/// Poll hook: a valid hex typed into either field takes effect at once.
pub fn sync_hex(s: &mut State) {
    let f = &mut s.face_editor;
    if !f.open {
        return;
    }
    let mut changed = false;
    if let Some(h) = norm_hex(&f.light_hex.text)
        && h != f.draft.light
    {
        f.draft.light = h;
        changed = true;
    }
    if let Some(h) = norm_hex(&f.base_hex.text)
        && h != f.draft.base
    {
        f.draft.base = h;
        changed = true;
    }
    if changed {
        sliders_from_colors(f);
    }
}

// ------------------------------------------------------------- actions

pub fn open(s: &mut State, bot: &str) {
    let draft = s
        .bots
        .iter()
        .find(|b| b.id == bot)
        .map_or_else(|| Look::derived(bot), |b| b.look.clone());
    let seed = s.face_editor.seed;
    s.face_editor = FaceEditorState {
        open: true,
        bot: bot.to_string(),
        original: draft.clone(),
        draft,
        seed,
        ..FaceEditorState::default()
    };
    sliders_from_colors(&mut s.face_editor);
    sync_hex_fields(&mut s.face_editor);
}

fn set_look(f: &mut FaceEditorState, look: Look) {
    f.draft = look;
    sliders_from_colors(f);
    sync_hex_fields(f);
}

fn next_rand(seed: &mut u64) -> f32 {
    // xorshift64*: plenty for picking a silly face.
    *seed ^= *seed >> 12;
    *seed ^= *seed << 25;
    *seed ^= *seed >> 27;
    (seed.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32 / (1u64 << 24) as f32
}

fn randomize(f: &mut FaceEditorState) {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as u64);
    f.seed ^= t | 1;
    let mut r = |lo: f32, hi: f32| lo + next_rand(&mut f.seed) * (hi - lo);
    let mut look = f.draft.clone();
    look.shape = (r(0.0, SHAPE_COUNT as f32) as u8).min(SHAPE_COUNT as u8 - 1);
    look.corners = [r(0.3, 0.62), r(0.3, 0.62), r(0.3, 0.62), r(0.3, 0.62)];
    look.rotation = r(-15.0, 15.0);
    look.scale = r(0.85, 1.0);
    look.eye_width = r(0.8, 1.35);
    look.eye_height = r(0.75, 1.3);
    look.eye_spacing = r(0.8, 1.4);
    look.eye_y = r(-0.06, 0.06);
    look.eye_round = r(0.5, 1.0);
    look.mood = (r(0.0, MOODS.len() as f32) as u8).min(MOODS.len() as u8 - 1);
    look.accessory = if r(0.0, 1.0) < 0.5 {
        0
    } else {
        (r(1.0, ACCESSORIES.len() as f32) as u8).min(ACCESSORIES.len() as u8 - 1)
    };
    let (hue, sat, lum, spread, shift) = (
        r(0.0, 360.0),
        r(0.55, 0.95),
        r(0.45, 0.6),
        r(0.1, 0.28),
        r(-30.0, 30.0),
    );
    f.draft = look.clamped();
    f.hue = hue;
    f.sat = sat;
    f.lum = lum;
    f.spread = spread;
    f.shift = shift;
    recolor(f);
}

/// Whether the face editor holds unsaved look edits.
fn is_dirty(s: &State) -> bool {
    s.face_editor.open && s.face_editor.draft != s.face_editor.original
}

/// Modal dismissal (Escape / backdrop / top-right X): keep an edited look
/// open so an accidental outside press cannot discard it; Cancel still
/// closes explicitly.
fn dismiss_if_clean(s: &mut State) {
    if !is_dirty(s) {
        s.face_editor.open = false;
    }
}

fn save(s: &mut State) {
    sync_hex(s);
    let bot = s.face_editor.bot.clone();
    let look = s.face_editor.draft.clone().clamped();
    let appearance = if look == Look::derived(&bot) {
        serde_json::Value::Null
    } else {
        look.to_wire()
    };
    if s.demo {
        if let Some(b) = s.bots.iter_mut().find(|b| b.id == bot) {
            b.look = look;
            s.roster_gen = s.roster_gen.wrapping_add(1);
        }
    }
    let _ = send_op(
        s,
        serde_json::json!({ "type": "set_bot_appearance", "bot": bot, "appearance": appearance }),
    );
    s.face_editor.open = false;
    let _ = send_op(s, serde_json::json!({ "type": "list_bots" }));
}

// ---------------------------------------------------------------- view

type Setter = fn(&mut FaceEditorState, f32);

/// A labelled drag slider: press or drag anywhere on the track.
fn slider(
    key: &str,
    label: &str,
    value: f32,
    (lo, hi): (f32, f32),
    shown: String,
    set: Setter,
) -> El {
    let frac = ((value - lo) / (hi - lo)).clamp(0.0, 1.0);
    let travel = TRACK_W - KNOB;
    let knob_x = travel * frac;
    row()
        .key(key.to_string())
        .w_full()
        .h(28.0)
        .center_y()
        .gap(10.0)
        .child(
            text(label.to_string())
                .font(body(12.5, 500.0))
                .color(c(TEXT2))
                .w(104.0)
                .shrink(),
        )
        .child(
            el().key(format!("{key}-track"))
                .role("slider")
                .label(label.to_string())
                .w(TRACK_W)
                .h(24.0)
                .shrink()
                .on_drag(move |st: &mut State, d: &mut Drag, _tx: &mut Tx| {
                    if matches!(d.phase, Phase::Down | Phase::Move) {
                        let f = ((d.x - KNOB / 2.0) / travel).clamp(0.0, 1.0);
                        set(&mut st.face_editor, lo + f * (hi - lo));
                    }
                })
                .child(
                    el().key("rail")
                        .absolute(KNOB / 2.0, 10.0)
                        .size(travel, 4.0)
                        .radius(2.0)
                        .fill(c(BORDER2)),
                )
                .child(
                    el().key("fill")
                        .absolute(KNOB / 2.0, 10.0)
                        .size(knob_x.max(0.0), 4.0)
                        .radius(2.0)
                        .fill(c(TEXT2)),
                )
                .child(
                    el().key("knob")
                        .absolute(knob_x, 4.0)
                        .size(KNOB, KNOB)
                        .radius(KNOB / 2.0)
                        .fill(c("#f5f5f5"))
                        .border(1.0, c(BORDER3)),
                ),
        )
        .child(
            text(shown)
                .font(body(12.0, 500.0))
                .color(c(MUTED))
                .w(56.0)
                .shrink(),
        )
}

fn chip(key: String, label: &str, selected: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let (fill, fg, border) = if selected {
        (c("#f5f5f5"), c("#111111"), c("#f5f5f5"))
    } else {
        (c("#1a1a1a"), c(TEXT2), c(BORDER3))
    };
    el().key(key)
        .role("button")
        .label(label.to_string())
        .h(28.0)
        .px(11.0)
        .center()
        .radius(14.0)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(if selected { fill } else { c("#2a2a2a") })
        .press_scale(0.96)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(on_press)
        .child(text(label.to_string()).font(body(12.0, 600.0)).color(fg))
}

fn section(key: &str, title: &str) -> El {
    col().key(key.to_string()).w_full().gap(6.0).mt(14.0).child(
        text(title.to_string())
            .font(body(12.0, 700.0))
            .color(c(TEXT)),
    )
}

fn wrap_row(key: &str) -> El {
    row().key(key.to_string()).w_full().flex_wrap().gap(6.0)
}

fn pct(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

fn times(v: f32) -> String {
    format!("{v:.2}×")
}

/// A stand-in bot carrying the draft look (keyed apart from the real one).
fn preview_bot(s: &State) -> Bot {
    let f = &s.face_editor;
    Bot {
        id: format!("face-preview-{}", f.bot),
        display_name: String::new(),
        preview: String::new(),
        status: "idle".into(),
        is_default: s.bots.iter().any(|b| b.id == f.bot && b.is_default),
        look: f.draft.clone(),
        agents_md: String::new(),
        model_role_default: String::new(),
    }
}

fn preview_panel(s: &State) -> El {
    let f = &s.face_editor;
    let bot = preview_bot(s);
    let expr = PREVIEW_EXPRS[f.preview % PREVIEW_EXPRS.len()].1;
    let running = f.animate;
    let mut sizes = row().key("face-sizes").gap(14.0).center_y().mt(18.0);
    for (i, size) in [56.0f32, 28.0, 20.0, 16.0].into_iter().enumerate() {
        sizes = sizes.child(
            el().key(format!("face-size-{i}"))
                .size(size, size)
                .shrink()
                .child(avatar_with(&bot, size, i + 1, running, expr, 0)),
        );
    }
    let mut exprs = wrap_row("face-exprs").mt(16.0);
    for (i, (label, _)) in PREVIEW_EXPRS.iter().enumerate() {
        exprs = exprs.child(chip(
            format!("face-expr-{i}"),
            label,
            f.preview == i,
            move |st: &mut State| st.face_editor.preview = i,
        ));
    }
    let is_default = bot.is_default;
    let mut panel = col()
        .key("face-preview")
        .w(272.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .radius(14.0)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .px(16.0)
        .py(18.0)
        .items_center()
        .child(
            el().key("face-hero")
                .size(132.0, 150.0)
                .mt(14.0)
                .center()
                .child(
                    el().key("face-hero-box")
                        .size(112.0, 112.0)
                        .child(avatar_with(&bot, 112.0, 0, running, expr, 0)),
                ),
        )
        .child(
            text(s.bot_tag(&f.bot))
                .key("face-name")
                .font(body(14.0, 600.0))
                .color(c(TEXT)),
        )
        .child(sizes)
        .child(exprs)
        .child(row().key("face-animate-row").mt(10.0).child(chip(
            "face-animate".into(),
            if running { "Animating" } else { "Animate" },
            running,
            |st: &mut State| st.face_editor.animate = !st.face_editor.animate,
        )));
    if is_default {
        panel = panel.child(
            text("Default wot: always wears the crown.".to_string())
                .key("face-crown-note")
                .mt(12.0)
                .font(body(11.5, 400.0))
                .color(c(MUTED)),
        );
    }
    panel
}

fn hex_field(
    key: &str,
    label: &str,
    edit: &TextEdit,
    hex: &str,
    pick: fn(&mut State) -> &mut TextEdit,
) -> El {
    row()
        .key(key.to_string())
        .gap(8.0)
        .center_y()
        .child(
            el().key(format!("{key}-swatch"))
                .size(22.0, 22.0)
                .radius(11.0)
                .fill(fixed(hex))
                .border(1.0, c(BORDER3))
                .shrink(),
        )
        .child(
            text_input(edit, body(12.5, 500.0))
                .key(format!("{key}-input"))
                .label(label.to_string())
                .placeholder("#rrggbb", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .on_edit(pick)
                .w(96.0)
                .h(30.0)
                .px(10.0)
                .radius(8.0)
                .fill(c("#101010"))
                .border(1.0, c(BORDER2))
                .motion(motion::SNAP),
        )
}

#[allow(clippy::too_many_lines)]
fn controls(s: &State) -> El {
    let f = &s.face_editor;
    let d = &f.draft;
    let mut out = col().key("face-controls-inner").w_full().pr(10.0).pb(8.0);

    // Shape
    let mut shapes = wrap_row("face-shapes");
    for (i, name) in SHAPE_NAMES.iter().enumerate() {
        shapes = shapes.child(chip(
            format!("face-shape-{i}"),
            name,
            d.shape as usize == i,
            move |st: &mut State| st.face_editor.draft.shape = i as u8,
        ));
    }
    out = out.child(section("face-sec-shape", "Shape").mt(0.0).child(shapes));

    // Mood
    let mut moods = wrap_row("face-moods");
    for (i, name) in MOODS.iter().enumerate() {
        moods = moods.child(chip(
            format!("face-mood-{i}"),
            &capitalize(name),
            d.mood as usize == i,
            move |st: &mut State| st.face_editor.draft.mood = i as u8,
        ));
    }
    out = out.child(section("face-sec-mood", "Mood (resting expression)").child(moods));

    // Accessory
    let mut accs = wrap_row("face-accs");
    for (i, name) in ACCESSORIES.iter().enumerate() {
        accs = accs.child(chip(
            format!("face-acc-{i}"),
            &capitalize(&name.replace('_', " ")),
            d.accessory as usize == i,
            move |st: &mut State| st.face_editor.draft.accessory = i as u8,
        ));
    }
    out = out.child(section("face-sec-acc", "Accessory").child(accs));

    // Colour
    let mut swatches = wrap_row("face-swatches");
    for (i, (light, base)) in PALETTE.iter().enumerate() {
        let selected = d.light == *light && d.base == *base;
        swatches = swatches.child(
            el().key(format!("face-swatch-{i}"))
                .role("button")
                .label(format!("Colour {}", i + 1))
                .size(24.0, 24.0)
                .radius(12.0)
                .gradient(fixed(light), fixed(base))
                .border(
                    if selected { 2.0 } else { 1.0 },
                    c(if selected { "#f5f5f5" } else { BORDER3 }),
                )
                .press_scale(0.92)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    let fe = &mut st.face_editor;
                    fe.draft.light = (*light).to_string();
                    fe.draft.base = (*base).to_string();
                    sliders_from_colors(fe);
                    sync_hex_fields(fe);
                }),
        );
    }
    let colour = section("face-sec-colour", "Colour")
        .child(swatches)
        .child(slider(
            "face-hue",
            "Hue",
            f.hue,
            (0.0, 360.0),
            format!("{:.0}°", f.hue),
            |f, v| {
                f.hue = v;
                recolor(f);
            },
        ))
        .child(slider(
            "face-sat",
            "Saturation",
            f.sat,
            (0.0, 1.0),
            pct(f.sat),
            |f, v| {
                f.sat = v;
                recolor(f);
            },
        ))
        .child(slider(
            "face-lum",
            "Brightness",
            f.lum,
            (0.15, 0.8),
            pct(f.lum),
            |f, v| {
                f.lum = v;
                recolor(f);
            },
        ))
        .child(slider(
            "face-spread",
            "Gradient",
            f.spread,
            (0.0, 0.45),
            pct(f.spread),
            |f, v| {
                f.spread = v;
                recolor(f);
            },
        ))
        .child(slider(
            "face-shift",
            "Hue shift",
            f.shift,
            (-60.0, 60.0),
            format!("{:+.0}°", f.shift),
            |f, v| {
                f.shift = v;
                recolor(f);
            },
        ))
        .child(
            row()
                .key("face-hex-row")
                .w_full()
                .gap(14.0)
                .center_y()
                .mt(4.0)
                .child(hex_field(
                    "face-light",
                    "Top colour",
                    &f.light_hex,
                    &d.light,
                    |st| &mut st.face_editor.light_hex,
                ))
                .child(hex_field(
                    "face-base",
                    "Bottom colour",
                    &f.base_hex,
                    &d.base,
                    |st| &mut st.face_editor.base_hex,
                ))
                .child(chip("face-swap".into(), "Swap", false, |st: &mut State| {
                    let fe = &mut st.face_editor;
                    std::mem::swap(&mut fe.draft.light, &mut fe.draft.base);
                    sliders_from_colors(fe);
                    sync_hex_fields(fe);
                })),
        );
    out = out.child(colour);

    // Body
    out = out.child(
        section("face-sec-body", "Body")
            .child(slider(
                "face-scale",
                "Size",
                d.scale,
                LOOK_SCALE,
                pct(d.scale),
                |f, v| {
                    f.draft.scale = v;
                },
            ))
            .child(slider(
                "face-rot",
                "Tilt",
                d.rotation,
                LOOK_ROTATION,
                format!("{:+.0}°", d.rotation),
                |f, v| {
                    f.draft.rotation = v;
                },
            )),
    );

    // Corners (blob shape)
    let mut corners = section("face-sec-corners", "Blob corners");
    if d.shape == 2 {
        let names = ["Top left", "Top right", "Bottom right", "Bottom left"];
        let setters: [Setter; 4] = [
            |f, v| f.draft.corners[0] = v,
            |f, v| f.draft.corners[1] = v,
            |f, v| f.draft.corners[2] = v,
            |f, v| f.draft.corners[3] = v,
        ];
        for (i, (name, set)) in names.iter().zip(setters).enumerate() {
            corners = corners.child(slider(
                &format!("face-corner-{i}"),
                name,
                d.corners[i],
                LOOK_CORNER,
                pct(d.corners[i]),
                set,
            ));
        }
        corners = corners.child(
            row()
                .key("face-corner-actions")
                .gap(6.0)
                .child(chip(
                    "face-corners-even".into(),
                    "Even",
                    false,
                    |st: &mut State| {
                        let avg = st.face_editor.draft.corners.iter().sum::<f32>() / 4.0;
                        st.face_editor.draft.corners = [avg; 4];
                    },
                ))
                .child(chip(
                    "face-corners-shuffle".into(),
                    "Shuffle",
                    false,
                    |st: &mut State| {
                        let fe = &mut st.face_editor;
                        for i in 0..4 {
                            fe.draft.corners[i] = 0.3 + next_rand(&mut fe.seed) * 0.32;
                        }
                    },
                )),
        );
    } else {
        corners = corners.child(
            text("Pick the Blob shape to sculpt its corners.".to_string())
                .key("face-corners-note")
                .font(body(12.0, 400.0))
                .color(c(MUTED)),
        );
    }
    out = out.child(corners);

    // Eyes
    out = out.child(
        section("face-sec-eyes", "Eyes")
            .child(slider(
                "face-eye-w",
                "Width",
                d.eye_width,
                LOOK_EYE,
                times(d.eye_width),
                |f, v| {
                    f.draft.eye_width = v;
                },
            ))
            .child(slider(
                "face-eye-h",
                "Height",
                d.eye_height,
                LOOK_EYE,
                times(d.eye_height),
                |f, v| {
                    f.draft.eye_height = v;
                },
            ))
            .child(slider(
                "face-eye-sp",
                "Spacing",
                d.eye_spacing,
                LOOK_EYE,
                times(d.eye_spacing),
                |f, v| {
                    f.draft.eye_spacing = v;
                },
            ))
            .child(slider(
                "face-eye-y",
                "Position",
                d.eye_y,
                LOOK_EYE_Y,
                format!("{:+.0}%", d.eye_y * 100.0),
                |f, v| {
                    f.draft.eye_y = v;
                },
            ))
            .child(slider(
                "face-eye-round",
                "Roundness",
                d.eye_round,
                (0.0, 1.0),
                pct(d.eye_round),
                |f, v| {
                    f.draft.eye_round = v;
                },
            )),
    );

    // Copy from another wot
    let others: Vec<&Bot> = s.bots.iter().filter(|b| b.id != f.bot).collect();
    if !others.is_empty() {
        let mut row_el = wrap_row("face-copy");
        for b in others {
            let look = b.look.clone();
            row_el = row_el.child(
                el().key(format!("face-copy-{}", b.id))
                    .role("button")
                    .label(format!("Copy {}'s face", s.bot_tag(&b.id)))
                    .h(30.0)
                    .px(8.0)
                    .gap(6.0)
                    .center_y()
                    .radius(15.0)
                    .fill(c("#1a1a1a"))
                    .border(1.0, c(BORDER3))
                    .hover_fill(c("#2a2a2a"))
                    .press_scale(0.96)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(move |st: &mut State| set_look(&mut st.face_editor, look.clone()))
                    .child(
                        el().key("face")
                            .size(18.0, 18.0)
                            .shrink()
                            .child(avatar(b, 18.0, 0, false)),
                    )
                    .child(
                        text(s.bot_tag(&b.id))
                            .font(body(12.0, 500.0))
                            .color(c(TEXT2)),
                    ),
            );
        }
        out = out.child(section("face-sec-copy", "Copy from").child(row_el));
    }
    out
}

fn capitalize(s: &str) -> String {
    let mut ch = s.chars();
    ch.next()
        .map(|f| f.to_uppercase().chain(ch).collect())
        .unwrap_or_default()
}

pub fn modal_view(s: &State) -> El {
    let f = &s.face_editor;
    col()
        .key("face-editor-card")
        .w(840.0)
        .max_w(840.0)
        .h_frac(0.90)
        .max_h(690.0)
        .radius(20.0)
        .fill(c("#171717"))
        .border(1.0, c(BORDER2))
        .px(22.0)
        .py(20.0)
        .shadow(12.0, 40.0, c("#00000088"))
        .motion(motion::MORPH)
        .transition(enter_card())
        .enter_in_instant()
        .modal(true, dismiss_if_clean)
        .child(
            row()
                .key("face-head")
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(format!("Face · {}", s.bot_tag(&f.bot)))
                        .key("face-title")
                        .font(body(16.5, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    el().key("face-close")
                        .role("button")
                        .label("Close face editor".to_string())
                        .help("Close face editor")
                        .size(30.0, 30.0)
                        .center()
                        .radius(15.0)
                        .fill(c("#1a1a1a"))
                        .border(1.0, c(BORDER3))
                        .hover_fill(c("#2a2a2a"))
                        .press_scale(0.96)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|st: &mut State| st.face_editor.open = false)
                        .shrink()
                        .child(icons::icon("face-close-icon", icons::Icon::X, 14.0, c(TEXT2))),
                ),
        )
        .child(
            text("Draw this wot's face. Wots can change their own face too when you ask them; the default wot can change anyone's.".to_string())
                .key("face-explainer")
                .mt(6.0)
                .font(body(12.0, 400.0))
                .color(c(MUTED))
                .w_full()
                .wrap(),
        )
        .child(
            row()
                .key("face-body")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .mt(14.0)
                .gap(20.0)
                .child(preview_panel(s))
                .child(
                    col()
                        .key("face-controls")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(controls(s)),
                ),
        )
        .child(
            row()
                .key("face-actions")
                .w_full()
                .mt(16.0)
                .gap(8.0)
                .center_y()
                .child(pill_button(
                    "face-random".into(),
                    "Randomize".into(),
                    false,
                    |st: &mut State| randomize(&mut st.face_editor),
                ))
                .child(pill_button(
                    "face-reset".into(),
                    "Reset to default".into(),
                    false,
                    |st: &mut State| {
                        let bot = st.face_editor.bot.clone();
                        set_look(&mut st.face_editor, Look::derived(&bot));
                    },
                ))
                .child(el().key("face-actions-gap").grow(1.0))
                .child(pill_button(
                    "face-cancel".into(),
                    "Cancel".into(),
                    false,
                    |st: &mut State| st.face_editor.open = false,
                ))
                .child(pill_button(
                    "face-save".into(),
                    "Save face".into(),
                    true,
                    |st: &mut State| save(st),
                )),
        )
}

/// Snap scene: the editor open on the demo's default wot, mid-edit.
pub fn snap_scene(s: &mut State) {
    open(s, "launch-bot");
    let f = &mut s.face_editor;
    f.draft.mood = 1;
    f.draft.accessory = 3;
    f.draft.shape = 8;
}

/// Snap scene: the demo roster wearing the part-built shapes, moods and
/// accessories (sidebar faces at 28 px), with the editor open on one.
pub fn gallery_scene(s: &mut State) {
    for (i, b) in s.bots.iter_mut().enumerate() {
        b.look.shape = 6 + (i as u8 % 8);
        b.look.mood = 1 + (i as u8 % (MOODS.len() as u8 - 1));
        b.look.accessory = (i as u8 + 2) % ACCESSORIES.len() as u8;
    }
    s.roster_gen = s.roster_gen.wrapping_add(1);
    let id = s.bots.get(1).map(|b| b.id.clone()).unwrap_or_default();
    open(s, &id);
    s.face_editor.draft.shape = 13;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_round_trip_is_close() {
        for hex in ["#14b8a6", "#ec4899", "#f97316", "#3b82f6"] {
            let (h, s, l) = rgb_hsl(hex_rgb(hex));
            let back = hex_rgb(&rgb_hex(hsl_rgb(h, s, l)));
            let orig = hex_rgb(hex);
            assert!(
                (back.0 - orig.0).abs() < 0.01
                    && (back.1 - orig.1).abs() < 0.01
                    && (back.2 - orig.2).abs() < 0.01,
                "{hex}"
            );
        }
    }

    #[test]
    fn open_loads_look_and_save_resets_when_unchanged() {
        let mut s = crate::demo_state();
        let id = s.bots[1].id.clone();
        open(&mut s, &id);
        assert!(s.face_editor.open);
        assert_eq!(s.face_editor.draft, s.bots[1].look);
        assert_eq!(s.face_editor.light_hex.text, s.bots[1].look.light);
        // Unchanged: the wire would get `null`; demo keeps the derived look.
        save(&mut s);
        assert!(!s.face_editor.open);
        assert_eq!(s.bots[1].look, Look::derived(&id));
    }

    #[test]
    fn edits_apply_in_demo_and_round_trip_through_the_wire() {
        let mut s = crate::demo_state();
        let id = s.bots[0].id.clone();
        open(&mut s, &id);
        s.face_editor.draft.mood = 3;
        s.face_editor.draft.accessory = 5;
        s.face_editor.hue = 200.0;
        recolor(&mut s.face_editor);
        let gen0 = s.roster_gen;
        save(&mut s);
        let look = s.bots[0].look.clone();
        assert_eq!((look.mood, look.accessory), (3, 5));
        assert_ne!(s.roster_gen, gen0, "memos see the new face");
        let back = Look::from_wire(&id, &look.to_wire());
        assert_eq!(back, look);
    }

    #[test]
    fn typed_hex_takes_effect_and_bad_hex_is_ignored() {
        let mut s = crate::demo_state();
        let id = s.bots[0].id.clone();
        open(&mut s, &id);
        s.face_editor.base_hex = TextEdit::new("#FF0000");
        s.face_editor.light_hex = TextEdit::new("nope");
        let light = s.face_editor.draft.light.clone();
        sync_hex(&mut s);
        assert_eq!(s.face_editor.draft.base, "#ff0000");
        assert_eq!(s.face_editor.draft.light, light);
        assert!(s.face_editor.hue.abs() < 1.0, "sliders follow");
    }

    #[test]
    fn randomize_stays_in_range() {
        let mut f = FaceEditorState::default();
        for _ in 0..50 {
            randomize(&mut f);
            assert_eq!(f.draft.clone().clamped(), f.draft);
            assert!(norm_hex(&f.draft.light).is_some() && norm_hex(&f.draft.base).is_some());
        }
    }

    fn rect_of(r: &rune::Runtime<State>, key: &str) -> [f32; 4] {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .map(|e| e.rect)
            .unwrap_or_else(|| panic!("element {key} present"))
    }

    fn inside(rect: [f32; 4], w: f32, h: f32, what: &str) {
        assert!(
            rect[0] >= -0.5
                && rect[1] >= -0.5
                && rect[0] + rect[2] <= w + 0.5
                && rect[1] + rect[3] <= h + 0.5,
            "{what} inside {w}x{h}: {rect:?}"
        );
    }

    #[test]
    fn modal_fits_minimum_900x600_window() {
        let mut s = crate::demo_state();
        open(&mut s, "launch-bot");
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (900.0, 600.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        let card = rect_of(&r, "face-editor-card");
        inside(card, 900.0, 600.0, "face card");
        assert!(
            card[0] + card[2] <= 900.0 + 0.5 && card[1] + card[3] <= 600.0 + 0.5,
            "card fits window: {card:?}"
        );
        for key in ["face-close", "face-cancel", "face-save", "face-actions"] {
            let rect = rect_of(&r, key);
            inside(rect, 900.0, 600.0, key);
        }
        let controls = rect_of(&r, "face-controls");
        assert!(
            controls[3] > 40.0,
            "controls panel has a positive visible height: {controls:?}"
        );
        inside(controls, 900.0, 600.0, "face controls");
        assert!(
            controls[0] >= card[0] - 0.5 && controls[0] + controls[2] <= card[0] + card[2] + 0.5,
            "controls stay inside the card horizontally: {controls:?} card {card:?}"
        );
        let body = rect_of(&r, "face-body");
        let actions = rect_of(&r, "face-actions");
        assert!(
            body[1] + body[3] <= actions[1] + 0.5,
            "action row sits below the bounded body: body {body:?} actions {actions:?}"
        );
        let inner = rect_of(&r, "face-controls-inner");
        assert!(
            inner[3] > controls[3],
            "controls content is taller than its viewport and scrolls: inner {inner:?} viewport {controls:?}"
        );
    }

    #[test]
    fn dirty_face_blocks_implicit_dismiss_but_cancel_closes() {
        let mut s = crate::demo_state();
        open(&mut s, "launch-bot");
        assert!(!is_dirty(&s));
        dismiss_if_clean(&mut s);
        assert!(!s.face_editor.open, "clean face closes on dismiss");

        open(&mut s, "launch-bot");
        s.face_editor.draft.mood = 2;
        assert!(is_dirty(&s));
        dismiss_if_clean(&mut s);
        assert!(s.face_editor.open, "dirty face survives dismiss");

        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        r.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert!(r.state.face_editor.open, "Escape keeps dirty face open");
        // Backdrop click outside the card keeps dirty face open too.
        r.pointer_down(4.0, 4.0);
        r.pointer_up(4.0, 4.0);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.state.face_editor.open, "backdrop keeps dirty face open");
        // X explicitly closes and discards, like Cancel.
        let (cx, cy) = r.find("face-close").expect("close button");
        r.pointer_down(cx, cy);
        r.pointer_up(cx, cy);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(!r.state.face_editor.open, "X closes the dirty face editor");
        r.update(|s, _| open(s, "launch-bot"));
        assert_eq!(
            r.state.face_editor.draft, r.state.face_editor.original,
            "X discards the unsaved edit"
        );
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        // Cancel also explicitly discards.
        r.update(|s, _| s.face_editor.draft.mood = 3);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        let (x, y) = r.find("face-cancel").expect("cancel button");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(!r.state.face_editor.open, "Cancel discards and closes");
    }

    #[test]
    fn wire_tolerates_partial_and_garbage_faces() {
        let d = Look::derived("zed");
        assert_eq!(Look::from_wire("zed", &serde_json::Value::Null), d);
        let only_mood = Look::from_wire("zed", &serde_json::json!({ "mood": "sad" }));
        assert_eq!(only_mood.mood, 2);
        assert_eq!(
            only_mood.shape, d.shape,
            "unset fields keep the derived face"
        );
        let junk = Look::from_wire(
            "zed",
            &serde_json::json!({ "shape": 99, "scale": 9, "light": "red", "accessory": "jetpack" }),
        );
        assert_eq!(junk.shape, SHAPE_COUNT as u8 - 1);
        assert!((junk.scale - LOOK_SCALE.1).abs() < f32::EPSILON);
        assert_eq!(junk.light, d.light);
        assert_eq!(junk.accessory, 0);
    }
}
