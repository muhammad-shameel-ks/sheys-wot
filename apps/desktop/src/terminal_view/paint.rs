//! Terminal colours and rows: a theme's 16 ANSI colours, and a line as a [`GridRow`].

use super::screen::{Ink, Line, Run};
use crate::theme::{Role, color_for};
use rune::{Color, GridRow, LineCap, Shape, Span, TextStyle};

/// What rows are drawn with. `rev` is new for every change.
#[derive(Clone, Debug)]
pub(super) struct Look {
    pub rev: u64,
    pub style: TextStyle,
    /// One cell, in points.
    pub cell: [f32; 2],
    pub ink: Inks,
    /// Theme and appearance revision this was made for.
    pub made_for: (usize, u64),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Inks {
    pub text: Color,
    pub back: Color,
    pub selection: Color,
    /// The 16 ANSI colours as the theme has them, for backgrounds.
    raw: [Color; 16],
    /// The same, readable as text on `back`.
    fg: [Color; 16],
}

pub(super) fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.luminance() + 0.05, b.luminance() + 0.05);
    (a / b).max(b / a)
}

/// `fg` moved just far enough away from `bg` to read on it.
fn legible(fg: Color, bg: Color, min: f32) -> Color {
    if contrast(fg, bg) >= min {
        return fg;
    }
    let (white, black) = (Color::srgb(0xffffff), Color::srgb(0));
    let away = if contrast(white, bg) > contrast(black, bg) {
        white
    } else {
        black
    };
    (1..=16)
        .map(|i| fg.mix(away, i as f32 / 16.0))
        .find(|c| contrast(*c, bg) >= min)
        .unwrap_or(away)
}

impl Inks {
    pub fn new(theme: usize) -> Inks {
        let role = |r| color_for(theme, r);
        let (text, back, bright) = (
            role(Role::Text),
            role(Role::ShellBg),
            role(Role::TextBright),
        );
        let dark = back.luminance() < text.luminance();
        let (red, green) = (role(Role::Red), role(Role::Green));
        let (yellow, blue) = (role(Role::Amber), role(Role::Info));
        // Themes have no purple of their own, and some use their one blue for cyan too.
        let cyan = match role(Role::CodeFg) {
            c if c != blue && c != green && c != yellow => c,
            _ => green.mix(blue, 0.5),
        };
        let magenta = red.mix(blue, 0.5);
        // Black is the dark end and white the light end in every theme.
        let [black, grey, white, snow] = if dark {
            [
                role(Role::Surface2),
                role(Role::Muted),
                role(Role::Text2),
                bright,
            ]
        } else {
            [text, role(Role::Muted), role(Role::Selected), back]
        };
        let lift = |c: Color| c.mix(bright, 0.25);
        let raw = [
            black,
            red,
            green,
            yellow,
            blue,
            magenta,
            cyan,
            white,
            grey,
            lift(red),
            lift(green),
            lift(yellow),
            lift(blue),
            lift(magenta),
            lift(cyan),
            snow,
        ];
        let fg = std::array::from_fn(|i| {
            // Both blacks mean "dim"; the rest is text to read.
            let min = if i == 0 || i == 8 { 3.0 } else { 4.5 };
            legible(raw[i], back, min)
        });
        // The selected-row fill, or as much of it as keeps the text readable.
        let tint = role(Role::Selected);
        let selection = (0..=8)
            .rev()
            .map(|i| back.mix(tint, i as f32 / 8.0))
            .find(|c| contrast(text, *c) >= 4.5)
            .unwrap_or(back);
        Inks {
            text,
            back,
            selection,
            raw,
            fg,
        }
    }

    fn color(&self, ink: Ink, default: Color) -> Color {
        match ink {
            Ink::Default => default,
            Ink::Index(i @ 0..=15) => self.raw[usize::from(i)],
            Ink::Index(i @ 16..=231) => {
                let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
                let i = i - 16;
                Color::srgb_u8(level(i / 36), level(i / 6 % 6), level(i % 6))
            }
            Ink::Index(i) => {
                let v = 8 + 10 * (i - 232);
                Color::srgb_u8(v, v, v)
            }
            Ink::Rgb(rgb) => Color::srgb(rgb),
        }
    }

    /// Text colour and, when it is not the terminal's own, the background.
    pub fn of(&self, run: &Run) -> (Color, Option<Color>) {
        let (fg, bg, own_fg, own_bg) = if run.inverse {
            (run.bg, run.fg, self.back, self.text)
        } else {
            (run.fg, run.bg, self.text, self.back)
        };
        let back = (run.inverse || bg != Ink::Default).then(|| self.color(bg, own_bg));
        // Exact colours are the program's choice; the theme's own are kept readable.
        let text = match (fg, back) {
            (Ink::Index(i @ 0..=15), None) => self.fg[usize::from(i)],
            (Ink::Default | Ink::Index(0..=15), Some(back)) => {
                legible(self.color(fg, own_fg), back, 3.0)
            }
            _ => self.color(fg, own_fg),
        };
        (text, back)
    }
}

pub(super) fn run_style(run: &Run, style: TextStyle) -> TextStyle {
    TextStyle {
        weight: if run.bold { 700.0 } else { style.weight },
        italic: run.italic,
        ..style
    }
}

/// One line as a grid row. Lines and blocks are drawn as shapes, so they meet across rows at any
/// line height; wide characters and ones the font may not have are pinned to their column.
pub(super) fn build_row(line: &Line, look: &Look, selected: Option<(u16, u16)>) -> GridRow {
    let mut text = String::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut fills: Vec<(u16, u16, Color)> = Vec::new();
    let mut pinned = Vec::new();
    let mut art = Art::new(look.cell);
    let mut reading: Option<String> = None;
    let mut at = 0u16;
    for run in &line.runs {
        let (fg, bg) = look.ink.of(run);
        let end = at.saturating_add(run.cols);
        if let Some(bg) = bg {
            match fills.last_mut() {
                Some(f) if f.1 == at && f.2 == bg => f.1 = end,
                _ => fills.push((at, end, bg)),
            }
        }
        let start = text.len();
        for g in run.glyphs(at) {
            let c = g.text.chars().next().unwrap_or(' ');
            let drawn = g.width == 1 && art.draw(c, g.col, fg);
            if drawn || reading.is_some() {
                let reading = reading.get_or_insert_with(|| text.clone());
                reading.push(c);
                reading.extend((1..g.width).map(|_| ' '));
            }
            if drawn {
                text.push(' ');
            } else if g.width == 1 && in_line(g.text) {
                text.push(c);
            } else {
                text.extend((0..g.width).map(|_| ' '));
                pinned.push((g.col, g.width, g.text, run_style(run, look.style), fg));
            }
        }
        if text.len() > start {
            let mut span = Span::new(start, text.len()).color(fg);
            if run.bold {
                span = span.weight(700.0);
            }
            if run.italic {
                span = span.italic();
            }
            if run.underline {
                span = span.underline(fg);
            }
            spans.push(span);
        }
        at = end;
    }
    let mut row = GridRow::new(text, spans, look.style).byte_order(true);
    for (from, to, color) in fills {
        row = row.fill(from, to, color);
    }
    if let Some((from, to)) = selected {
        row = row.fill(from, to, look.ink.selection);
    }
    for (col, width, text, style, color) in pinned {
        row = row.cell(col, width, text, style, color);
    }
    if let Some(reading) = reading {
        row = row.reading_line(reading).shape(art.finish());
    }
    row
}

/// Whether a one-column character keeps its column inside the shaped line.
fn in_line(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(
        chars.next(),
        Some(' '..='\u{2ff}' | '\u{370}'..='\u{52f}' | '\u{2010}'..='\u{2bff}')
    ) && chars.next().is_none()
}

/// Box drawing and block characters of one row.
struct Art {
    cell: [f32; 2],
    /// Line thickness.
    thin: f32,
    rects: Vec<([f32; 4], Color)>,
    arcs: Vec<(Vec<[f32; 2]>, Color)>,
}

const UP: u8 = 1;
const RIGHT: u8 = 2;
const DOWN: u8 = 4;
const LEFT: u8 = 8;

/// Which ways a line character goes, and the offsets and thickness of its strokes.
fn lines(c: char) -> Option<(u8, &'static [f32], f32)> {
    const ARMS: [u8; 15] = [10, 5, 6, 12, 3, 9, 7, 13, 14, 11, 15, 8, 1, 2, 4];
    let find = |set: &str| set.chars().position(|x| x == c).map(|i| ARMS[i]);
    if let Some(arms) = find("─│┌┐└┘├┤┬┴┼╴╵╶╷") {
        Some((arms, &[0.0], 1.0))
    } else if let Some(arms) = find("━┃┏┓┗┛┣┫┳┻╋╸╹╺╻") {
        Some((arms, &[0.0], 2.0))
    } else {
        find("═║╔╗╚╝╠╣╦╩╬").map(|arms| (arms, &[-1.5, 1.5][..], 1.0))
    }
}

impl Art {
    fn new(cell: [f32; 2]) -> Art {
        Art {
            cell,
            thin: (cell[1] / 16.0).round().max(1.0),
            rects: Vec::new(),
            arcs: Vec::new(),
        }
    }

    fn rect(&mut self, [x, y, w, h]: [f32; 4], color: Color) {
        // A rule across many cells is one rectangle.
        if let Some((last, c)) = self.rects.last_mut()
            && *c == color
            && last[1] == y
            && last[3] == h
            && (last[0] + last[2] - x).abs() < 0.01
        {
            last[2] += w;
        } else {
            self.rects.push(([x, y, w, h], color));
        }
    }

    /// Draw `c` if it is a line or block character this knows; the font draws the others.
    fn draw(&mut self, c: char, col: u16, color: Color) -> bool {
        if !('\u{2500}'..='\u{259f}').contains(&c) {
            return false;
        }
        let [w, h] = self.cell;
        let x = f32::from(col) * w;
        if let Some((arms, rails, weight)) = lines(c) {
            self.draw_lines(x, arms, rails, weight * self.thin, color);
            return true;
        }
        let eighth = |n: u32| n as f32 / 8.0;
        let code = c as u32;
        let part = match code {
            0x256d..=0x2570 => {
                self.draw_arc(x, code - 0x256d, color);
                return true;
            }
            0x2580 => [0.0, 0.0, 1.0, 0.5],
            0x2581..=0x2588 => {
                let part = eighth(code - 0x2580);
                [0.0, 1.0 - part, 1.0, part]
            }
            0x2589..=0x258f => [0.0, 0.0, eighth(0x2590 - code), 1.0],
            0x2590 => [0.5, 0.0, 0.5, 1.0],
            0x2591..=0x2593 => {
                let shade = color.alpha(color.a * 0.25 * (code - 0x2590) as f32);
                self.rect([x, 0.0, w, h], shade);
                return true;
            }
            0x2594 => [0.0, 0.0, 1.0, 0.125],
            0x2595 => [0.875, 0.0, 0.125, 1.0],
            0x2596..=0x259f => {
                // Upper left, upper right, lower left, lower right.
                const QUADRANTS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
                let set = QUADRANTS[(code - 0x2596) as usize];
                for i in (0..4).filter(|i| set & (1 << i) != 0) {
                    let (qx, qy) = ((i % 2) as f32 * 0.5, (i / 2) as f32 * 0.5);
                    self.rect([x + qx * w, qy * h, w / 2.0, h / 2.0], color);
                }
                return true;
            }
            _ => return false,
        };
        let [px, py, pw, ph] = part;
        self.rect([x + px * w, py * h, pw * w, ph * h], color);
        true
    }

    fn centre(&self, x: f32) -> [f32; 2] {
        // On whole points, so a thin line is as crisp in every column and row.
        [
            (x + self.cell[0] / 2.0).round(),
            (self.cell[1] / 2.0).round(),
        ]
    }

    /// Each rail of an arm starts where the crossing line's rail on its side is, or reaches
    /// across to the far one when nothing leaves on that side.
    fn draw_lines(&mut self, x: f32, arms: u8, rails: &[f32], thick: f32, color: Color) {
        let [w, h] = self.cell;
        let [cx, cy] = self.centre(x);
        let gap = rails[rails.len() - 1] * self.thin;
        let half = thick / 2.0;
        let on = |arm: u8| arms & arm != 0;
        // How far past the centre a rail on side `same` starts; `other` is the opposite side.
        let inner = |same: bool, other: bool| match (same, other) {
            (true, _) => gap - half,
            (false, true) => -gap - half,
            (false, false) => 0.0,
        };
        for rail in rails {
            let offset = rail * self.thin;
            let (before, after) = if offset > 0.0 { (DOWN, UP) } else { (UP, DOWN) };
            let start = inner(on(before), on(after));
            let y = cy + offset - half;
            if on(LEFT) {
                self.rect([x, y, cx - start - x, thick], color);
            }
            if on(RIGHT) {
                self.rect([cx + start, y, x + w - cx - start, thick], color);
            }
            let (before, after) = if offset > 0.0 {
                (RIGHT, LEFT)
            } else {
                (LEFT, RIGHT)
            };
            let start = inner(on(before), on(after));
            let rx = cx + offset - half;
            if on(UP) {
                self.rect([rx, 0.0, thick, cy - start], color);
            }
            if on(DOWN) {
                self.rect([rx, cy + start, thick, h - cy - start], color);
            }
        }
    }

    /// Rounded corners: ╭ ╮ ╯ ╰.
    fn draw_arc(&mut self, x: f32, which: u32, color: Color) {
        let [w, h] = self.cell;
        let [cx, cy] = self.centre(x);
        let side = if matches!(which, 0 | 3) { 1.0 } else { -1.0 };
        let down = if which < 2 { 1.0 } else { -1.0 };
        let r = w / 2.0;
        let mut points = vec![[cx, if down > 0.0 { h } else { 0.0 }]];
        for i in 0..=6 {
            let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_2 / 6.0).sin_cos();
            points.push([cx + side * r * (1.0 - cos), cy + down * r * (1.0 - sin)]);
        }
        points.push([if side > 0.0 { x + w } else { x }, cy]);
        self.arcs.push((points, color));
    }

    fn finish(self) -> Shape {
        let shape = self
            .rects
            .into_iter()
            .fold(Shape::new(), |s, (rect, color)| s.rect(rect, color));
        self.arcs.into_iter().fold(shape, |s, (points, color)| {
            s.stroke_with(points, false, self.thin, LineCap::Butt, color)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::THEMES;

    fn run(fg: Ink, bg: Ink, inverse: bool) -> Run {
        Run {
            text: "x".into(),
            cols: 1,
            fg,
            bg,
            inverse,
            ..Run::default()
        }
    }

    fn look() -> Look {
        Look {
            rev: 1,
            style: TextStyle::new(13.0, 400.0).mono(),
            cell: [8.0, 17.0],
            ink: Inks::new(0),
            made_for: (0, 0),
        }
    }

    #[test]
    fn ansi_colours_read_on_every_theme() {
        for (i, theme) in THEMES.iter().enumerate() {
            let ink = Inks::new(i);
            for n in 0..16u8 {
                let min = if n == 0 || n == 8 { 3.0 } else { 4.5 };
                let (fg, bg) = ink.of(&run(Ink::Index(n), Ink::Default, false));
                assert_eq!(bg, None);
                let got = contrast(fg, ink.back);
                assert!(got >= min, "{} colour {n}: {got}", theme.id);
                // Any pair of the 16, and default text on any of them.
                for b in 0..16u8 {
                    for fg in [Ink::Index(n), Ink::Default] {
                        for inverse in [false, true] {
                            let (fg, bg) = ink.of(&run(fg, Ink::Index(b), inverse));
                            let got = contrast(fg, bg.unwrap());
                            assert!(got >= 2.99, "{} {n} on {b}: {got}", theme.id);
                        }
                    }
                }
            }
            assert!(contrast(ink.text, ink.selection) >= 4.5, "{}", theme.id);
            // The hues stay apart.
            for a in 1..7 {
                for b in a + 1..7 {
                    assert_ne!(ink.fg[a], ink.fg[b], "{} {a} {b}", theme.id);
                }
            }
        }
    }

    #[test]
    fn extended_and_exact_colours() {
        let ink = Inks::new(0);
        let fg = |i| ink.of(&run(i, Ink::Default, false)).0;
        assert_eq!(fg(Ink::Index(16)), Color::srgb(0x000000));
        assert_eq!(fg(Ink::Index(196)), Color::srgb(0xff0000));
        assert_eq!(fg(Ink::Index(67)), Color::srgb(0x5f87af));
        assert_eq!(fg(Ink::Index(231)), Color::srgb(0xffffff));
        assert_eq!(fg(Ink::Index(232)), Color::srgb(0x080808));
        assert_eq!(fg(Ink::Index(255)), Color::srgb(0xeeeeee));
        assert_eq!(fg(Ink::Rgb(0x123456)), Color::srgb(0x123456));
    }

    #[test]
    fn inverse_swaps_also_the_defaults() {
        let ink = Inks::new(0);
        let plain = ink.of(&run(Ink::Default, Ink::Default, true));
        assert_eq!(plain, (ink.back, Some(ink.text)));
        let exact = ink.of(&run(Ink::Rgb(0xff0000), Ink::Rgb(0x0000ff), true));
        assert_eq!(exact, (Color::srgb(0x0000ff), Some(Color::srgb(0xff0000))));
    }

    #[test]
    fn run_attributes_reach_spans() {
        let line = Line::from_runs(vec![
            Run {
                text: "b".into(),
                cols: 1,
                bold: true,
                ..Run::default()
            },
            Run {
                text: "i".into(),
                cols: 1,
                italic: true,
                ..Run::default()
            },
            Run {
                text: "u".into(),
                cols: 1,
                underline: true,
                ..Run::default()
            },
        ]);
        let row = build_row(&line, &look(), None);
        assert_eq!(&*row.line.content, "biu");
        assert_eq!(row.line.spans.len(), 3);
        assert_eq!(row.line.spans[0].weight, Some(700.0));
        assert!(row.line.spans[1].italic);
        assert!(row.line.spans[2].underline.is_some());
        assert!(row.line.spans.iter().all(|s| s.color.is_some()));
    }

    #[test]
    fn rows_keep_every_column() {
        let l = Line::plain("a日─b█é");
        let row = build_row(&l, &look(), Some((1, 3)));
        // One character per column in the drawn line; the wide and drawn ones leave spaces.
        assert_eq!(&*row.line.content, "a   b é");
        assert_eq!(row.cells.len(), 1);
        assert_eq!(row.cells[0].width, 2);
        assert_eq!(row.fills.len(), 1);
        let (reading, _) = row.reading();
        assert_eq!(reading, "a日─b█é");
        assert!(row.over.is_some());
        assert!(
            build_row(&Line::plain("plain"), &look(), None)
                .over
                .is_none()
        );
    }

    #[test]
    fn every_line_character_reaches_the_cell_edges_it_should() {
        for c in "─│┌┐└┘├┤┬┴┼━┃┏┓┗┛┣┫┳┻╋═║╔╗╚╝╠╣╦╩╬".chars()
        {
            let (arms, ..) = lines(c).unwrap();
            let mut art = Art::new([8.0, 17.0]);
            assert!(art.draw(c, 0, Color::WHITE));
            let touches = |edge: u8| {
                art.rects.iter().any(|([x, y, w, h], _)| match edge {
                    UP => *y <= 0.0,
                    DOWN => y + h >= 17.0,
                    LEFT => *x <= 0.0,
                    _ => x + w >= 8.0,
                })
            };
            for edge in [UP, RIGHT, DOWN, LEFT] {
                assert_eq!(touches(edge), arms & edge != 0, "{c} {edge}");
            }
            assert!(
                art.rects.iter().all(|(r, _)| r[2] > 0.0 && r[3] > 0.0),
                "{c}"
            );
        }
    }

    #[test]
    fn a_long_rule_is_one_rectangle() {
        let mut art = Art::new([7.8, 17.0]);
        for col in 0..120 {
            art.draw('─', col, Color::WHITE);
        }
        assert_eq!(art.rects.len(), 1);
    }
}
