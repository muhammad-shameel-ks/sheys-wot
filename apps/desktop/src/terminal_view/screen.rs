//! A terminal's screen as the daemon last described it. Lines are shared and keep the row they
//! were drawn as, so a frame costs only the lines that are new.

use super::paint::{Look, build_row};
use rune::GridRow;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Ink {
    #[default]
    Default,
    Index(u8),
    Rgb(u32),
}

impl Ink {
    fn parse(v: Option<&Value>) -> Ink {
        let Some(s) = v.and_then(Value::as_str) else {
            return Ink::Default;
        };
        match s.strip_prefix('#') {
            Some(hex) => u32::from_str_radix(hex, 16).map_or(Ink::Default, Ink::Rgb),
            None => s.parse().map_or(Ink::Default, Ink::Index),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Run {
    pub text: String,
    pub cols: u16,
    pub fg: Ink,
    pub bg: Ink,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

/// What a drawn row depends on besides its text: the look's revision and the selected columns.
type DrawnAs = (u64, Option<(u16, u16)>);

#[derive(Default)]
pub(super) struct Line {
    pub runs: Vec<Run>,
    drawn: RefCell<Option<(DrawnAs, Rc<GridRow>)>>,
}

impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.runs == other.runs
    }
}

/// One character with the marks that combine onto it, in its column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Glyph<'a> {
    pub text: &'a str,
    pub col: u16,
    pub width: u16,
}

impl Run {
    /// The run's characters from column `at`, never past the columns the daemon gave it.
    pub fn glyphs(&self, at: u16) -> impl Iterator<Item = Glyph<'_>> {
        let end = at.saturating_add(self.cols);
        let (mut rest, mut col) = (self.text.as_str(), at);
        std::iter::from_fn(move || {
            let first = rest.chars().next().filter(|_| col < end)?;
            let len = rest
                .char_indices()
                .skip(1)
                .find(|(_, c)| char_width(*c) > 0)
                .map_or(rest.len(), |(i, _)| i);
            let (text, tail) = rest.split_at(len);
            // The last character takes what is left, so both sides agree on the next run's start.
            let width = if tail.is_empty() {
                end - col
            } else {
                char_width(first).max(1).min(end - col)
            };
            let glyph = Glyph { text, col, width };
            rest = tail;
            col += width;
            Some(glyph)
        })
    }
}

impl Line {
    #[cfg(test)]
    pub fn from_runs(runs: Vec<Run>) -> Line {
        Line {
            runs,
            ..Line::default()
        }
    }

    #[cfg(test)]
    pub fn plain(text: &str) -> Line {
        Line {
            runs: vec![Run {
                cols: text.chars().map(char_width).sum(),
                text: text.into(),
                ..Run::default()
            }],
            ..Line::default()
        }
    }

    fn parse(v: &Value) -> Line {
        let runs = v["runs"].as_array().map_or(&[][..], Vec::as_slice);
        Line {
            runs: runs
                .iter()
                .map(|r| {
                    let on = |key: &str| r[key].as_bool().unwrap_or(false);
                    Run {
                        text: r["text"].as_str().unwrap_or_default().into(),
                        cols: small(&r["cols"]),
                        fg: Ink::parse(r.get("fg")),
                        bg: Ink::parse(r.get("bg")),
                        bold: on("bold"),
                        italic: on("italic"),
                        underline: on("underline"),
                        inverse: on("inverse"),
                    }
                })
                .collect(),
            ..Line::default()
        }
    }

    pub fn glyphs(&self) -> impl Iterator<Item = Glyph<'_>> {
        self.runs
            .iter()
            .scan(0u16, |at, run| {
                let start = *at;
                *at = at.saturating_add(run.cols);
                Some((run, start))
            })
            .flat_map(|(run, start)| run.glyphs(start))
    }

    pub fn glyph_at(&self, col: u16) -> Option<Glyph<'_>> {
        self.glyphs()
            .find(|g| col >= g.col && col < g.col + g.width)
    }

    pub fn run_at(&self, col: u16) -> Option<&Run> {
        let mut end = 0u16;
        self.runs.iter().find(|r| {
            end = end.saturating_add(r.cols);
            col < end
        })
    }

    pub fn is_blank(&self) -> bool {
        self.runs.iter().all(|r| r.text.trim().is_empty())
    }

    /// Text in columns `from..to`, a space for each empty one before the last character.
    pub fn text(&self, from: u16, to: u16) -> String {
        let mut out = String::new();
        let mut at = from;
        for g in self.glyphs().filter(|g| g.col >= from && g.col < to) {
            out.extend(std::iter::repeat_n(
                ' ',
                usize::from(g.col.saturating_sub(at)),
            ));
            out.push_str(g.text);
            at = g.col + g.width;
        }
        out.truncate(out.trim_end().len());
        out
    }

    /// The row to draw, built again only when its look or selected columns changed.
    pub fn row(&self, look: &Look, selected: Option<(u16, u16)>) -> Rc<GridRow> {
        let key = (look.rev, selected);
        let mut drawn = self.drawn.borrow_mut();
        match &*drawn {
            Some((as_, row)) if *as_ == key => row.clone(),
            _ => {
                let row = Rc::new(build_row(self, look, selected));
                *drawn = Some((key, row.clone()));
                row
            }
        }
    }

    /// Let go of the drawn row (nothing shows it).
    pub fn forget(&self) {
        *self.drawn.borrow_mut() = None;
    }
}

fn small(v: &Value) -> u16 {
    v.as_u64().and_then(|n| n.try_into().ok()).unwrap_or(0)
}

/// Columns a character takes in a terminal.
pub(super) fn char_width(c: char) -> u16 {
    match c as u32 {
        0..=0x2ff => 1,
        0x300..=0x36f
        | 0x483..=0x489
        | 0x591..=0x5bd
        | 0x610..=0x61a
        | 0x64b..=0x65f
        | 0xe31
        | 0xe34..=0xe3a
        | 0xe47..=0xe4e
        | 0x1ab0..=0x1aff
        | 0x1dc0..=0x1dff
        | 0x200b..=0x200f
        | 0x2060..=0x2064
        | 0x20d0..=0x20ff
        | 0xfe00..=0xfe0f
        | 0xfe20..=0xfe2f
        | 0x1f3fb..=0x1f3ff
        | 0xe0100..=0xe01ef => 0,
        0x1100..=0x115f
        | 0x231a..=0x231b
        | 0x2329..=0x232a
        | 0x23e9..=0x23ec
        | 0x23f0
        | 0x23f3
        | 0x25fd..=0x25fe
        | 0x2614..=0x2615
        | 0x2648..=0x2653
        | 0x267f
        | 0x2693
        | 0x26a1
        | 0x26aa..=0x26ab
        | 0x26bd..=0x26be
        | 0x26c4..=0x26c5
        | 0x26ce
        | 0x26d4
        | 0x26ea
        | 0x26f2..=0x26f3
        | 0x26f5
        | 0x26fa
        | 0x26fd
        | 0x2705
        | 0x270a..=0x270b
        | 0x2728
        | 0x274c
        | 0x274e
        | 0x2753..=0x2755
        | 0x2757
        | 0x2795..=0x2797
        | 0x27b0
        | 0x27bf
        | 0x2b1b..=0x2b1c
        | 0x2b50
        | 0x2b55
        | 0x2e80..=0x303e
        | 0x3041..=0x33ff
        | 0x3400..=0x4dbf
        | 0x4e00..=0xa4cf
        | 0xa960..=0xa97f
        | 0xac00..=0xd7a3
        | 0xf900..=0xfaff
        | 0xfe30..=0xfe6f
        | 0xff00..=0xff60
        | 0xffe0..=0xffe6
        | 0x1f004
        | 0x1f0cf
        | 0x1f18e
        | 0x1f191..=0x1f19a
        | 0x1f200..=0x1f265
        | 0x1f300..=0x1f320
        | 0x1f32d..=0x1f335
        | 0x1f337..=0x1f37c
        | 0x1f37e..=0x1f393
        | 0x1f3a0..=0x1f3ca
        | 0x1f3cf..=0x1f3d3
        | 0x1f3e0..=0x1f3f0
        | 0x1f3f4
        | 0x1f3f8..=0x1f43e
        | 0x1f440
        | 0x1f442..=0x1f4fc
        | 0x1f4ff..=0x1f53d
        | 0x1f54b..=0x1f567
        | 0x1f57a
        | 0x1f595..=0x1f596
        | 0x1f5a4
        | 0x1f5fb..=0x1f64f
        | 0x1f680..=0x1f6c5
        | 0x1f6cc
        | 0x1f6d0..=0x1f6df
        | 0x1f6eb..=0x1f6ec
        | 0x1f6f4..=0x1f6fc
        | 0x1f7e0..=0x1f7f0
        | 0x1f90c..=0x1f9ff
        | 0x1fa70..=0x1faff
        | 0x20000..=0x3fffd => 2,
        _ => 1,
    }
}

/// Row, from and to columns that a link covers.
pub(super) type LinkCells = Vec<(usize, u16, u16)>;

#[derive(Default)]
pub(super) struct Screen {
    pub cols: u16,
    pub rows: u16,
    pub cursor: Option<(u16, u16)>,
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub scroll: u32,
    pub scrollback: u32,
    /// One per row, top to bottom.
    pub lines: Vec<Rc<Line>>,
}

impl Screen {
    /// Take a `TerminalFrame`. Lines equal to one already on screen keep it, also when the
    /// content scrolled past.
    pub fn apply(&mut self, frame: &Value) {
        let old = self.lines.clone();
        let full = frame["full"].as_bool().unwrap_or(false);
        self.cols = small(&frame["cols"]);
        self.rows = small(&frame["rows"]);
        self.cursor = frame["cursor"]
            .as_array()
            .filter(|at| at.len() == 2)
            .map(|at| (small(&at[0]), small(&at[1])));
        self.app_cursor = frame["app_cursor"].as_bool().unwrap_or(false);
        self.bracketed_paste = frame["bracketed_paste"].as_bool().unwrap_or(false);
        let count = |key: &str| frame[key].as_u64().unwrap_or(0) as u32;
        self.scroll = count("scroll");
        self.scrollback = count("scrollback");
        if full {
            self.lines.clear();
        }
        self.lines.resize_with(self.rows.into(), Rc::default);
        // How far up the content moved, once a line shows it.
        let mut shift = 0;
        for line in frame["lines"].as_array().into_iter().flatten() {
            let row = usize::from(small(&line["row"]));
            let Some(slot) = self.lines.get_mut(row) else {
                continue;
            };
            let new = Line::parse(line);
            let same = |at: usize| old.get(at).filter(|l| ***l == new);
            *slot = if let Some(kept) = same(row).or_else(|| same(row + shift)) {
                kept.clone()
            } else if new.is_blank() {
                Rc::new(new)
            } else if let Some(at) = old.iter().position(|l| **l == new) {
                shift = at.saturating_sub(row);
                old[at].clone()
            } else {
                Rc::new(new)
            };
        }
    }

    /// The line number, counted from the oldest scrollback line, of the top row.
    pub fn top(&self) -> i64 {
        i64::from(self.scrollback) - i64::from(self.scroll)
    }

    pub fn line(&self, number: i64) -> Option<&Rc<Line>> {
        usize::try_from(number - self.top())
            .ok()
            .and_then(|row| self.lines.get(row))
    }

    /// A row continues on the next when its text runs up to the edge.
    fn runs_on(&self, row: usize) -> bool {
        self.lines
            .get(row)
            .and_then(|l| l.glyph_at(self.cols.saturating_sub(1)))
            .is_some_and(|g| !breaks_link(g.text))
    }

    /// The web address at a cell, with the cells it covers as (row, from, to).
    pub fn link_at(&self, row: usize, col: u16) -> Option<(String, LinkCells)> {
        self.lines.get(row)?.glyph_at(col)?;
        let mut first = row;
        while first > 0 && self.runs_on(first - 1) {
            first -= 1;
        }
        let mut last = row;
        while self.runs_on(last) && last + 1 < self.lines.len() {
            last += 1;
        }
        // The unbroken text around the cell, each character with where it is.
        let (mut word, mut at, mut hit) = (String::new(), Vec::new(), None);
        'text: for (r, line) in self.lines.iter().enumerate().take(last + 1).skip(first) {
            let mut next = 0;
            for g in line.glyphs() {
                if breaks_link(g.text) || g.col != next {
                    if hit.is_some() {
                        break 'text;
                    }
                    word.clear();
                    at.clear();
                }
                next = g.col + g.width;
                if breaks_link(g.text) {
                    continue;
                }
                if r == row && col >= g.col && col < next {
                    hit = Some(word.len());
                }
                at.extend(std::iter::repeat_n((r, g.col, next), g.text.len()));
                word.push_str(g.text);
            }
        }
        let hit = hit?;
        let start = ["https://", "http://"]
            .iter()
            .filter_map(|scheme| {
                word.get(..)?
                    .rmatch_indices(scheme)
                    .find(|(i, _)| *i <= hit)
            })
            .map(|(i, _)| i)
            .max()?;
        let mut url = &word[start..];
        // Punctuation after an address, and a bracket it did not open, belong to the sentence.
        while let Some(c) = url.chars().last() {
            let unopened = |open: char| url.matches(open).count() < url.matches(c).count();
            let drop = match c {
                '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' => true,
                ')' => unopened('('),
                ']' => unopened('['),
                '}' => unopened('{'),
                _ => false,
            };
            if !drop {
                break;
            }
            url = &url[..url.len() - c.len_utf8()];
        }
        if hit >= start + url.len() || url.ends_with("://") {
            return None;
        }
        let mut cells: Vec<(usize, u16, u16)> = Vec::new();
        for &(r, from, to) in &at[start..start + url.len()] {
            match cells.last_mut() {
                Some(c) if c.0 == r => c.2 = to,
                _ => cells.push((r, from, to)),
            }
        }
        Some((url.to_string(), cells))
    }
}

fn breaks_link(s: &str) -> bool {
    s.chars().next().is_none_or(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '"' | '<' | '>' | '`' | '|' | '\u{2500}'..='\u{259f}')
    })
}

/// A cell boundary: line number and column.
pub(super) type Spot = (i64, u16);

/// Selected text. Lines are numbered from the oldest scrollback line, so it stays on its text
/// while the view scrolls or output moves it up.
#[derive(Default)]
pub(super) struct Selection {
    /// Where the press was, as the range it selected by itself (a word, a line, or nothing).
    anchor: (Spot, Spot),
    from: Spot,
    to: Spot,
    /// Clicks of the press: 1 selects by cell, 2 by word, 3 by line.
    unit: u32,
    /// The selected lines seen so far; some may have scrolled out of view.
    lines: BTreeMap<i64, Rc<Line>>,
}

impl Selection {
    /// Start at a point: `col` is fractional, in cells.
    pub fn start(screen: &Screen, line: i64, col: f32, clicks: u32) -> Selection {
        let mut sel = Selection {
            unit: (clicks.max(1) - 1) % 3 + 1,
            ..Selection::default()
        };
        sel.anchor = sel.range_at(screen, line, col);
        (sel.from, sel.to) = sel.anchor;
        sel.keep(screen);
        sel
    }

    /// The range one click of this unit selects.
    fn range_at(&self, screen: &Screen, line: i64, col: f32) -> (Spot, Spot) {
        match self.unit {
            1 => {
                let at = (line, (col.round().max(0.0) as u16).min(screen.cols));
                (at, at)
            }
            2 => {
                let col = (col.max(0.0) as u16).min(screen.cols.saturating_sub(1));
                let (from, to) = screen.line(line).map_or((col, col), |l| word_at(l, col));
                ((line, from), (line, to))
            }
            _ => ((line, 0), (line, screen.cols)),
        }
    }

    pub fn extend(&mut self, screen: &Screen, line: i64, col: f32) {
        let (from, to) = self.range_at(screen, line, col);
        self.from = self.anchor.0.min(from);
        self.to = self.anchor.1.max(to);
        self.keep(screen);
    }

    pub fn is_empty(&self) -> bool {
        self.from == self.to
    }

    /// Selected columns of a line.
    pub fn cols(&self, line: i64, cols: u16) -> Option<(u16, u16)> {
        if line < self.from.0 || line > self.to.0 {
            return None;
        }
        let from = if line == self.from.0 { self.from.1 } else { 0 };
        let to = if line == self.to.0 { self.to.1 } else { cols };
        (from < to).then_some((from, to))
    }

    /// Remember the selected lines on screen. False when one of them changed: the selection no
    /// longer covers what the user picked.
    pub fn keep(&mut self, screen: &Screen) -> bool {
        let shown = screen.top()..screen.top() + screen.lines.len() as i64;
        for number in shown.start.max(self.from.0)..shown.end.min(self.to.0 + 1) {
            let Some(line) = screen.line(number) else {
                continue;
            };
            match self.lines.get(&number) {
                Some(seen) if seen != line => return false,
                Some(_) => {}
                None => {
                    self.lines.insert(number, line.clone());
                }
            }
        }
        true
    }

    pub fn text(&self, cols: u16) -> String {
        (self.from.0..=self.to.0)
            .map(|n| match (self.lines.get(&n), self.cols(n, cols)) {
                (Some(line), Some((from, to))) => line.text(from, to),
                _ => String::new(),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The columns of the word (or the gap, or the single symbol) at a column.
fn word_at(line: &Line, col: u16) -> (u16, u16) {
    let kind = |s: &str| match s.chars().next() {
        Some(c) if c.is_alphanumeric() || "_-./~:@%+=?&#$".contains(c) => 0,
        Some(c) if c.is_whitespace() => 1,
        _ => 2,
    };
    let Some(hit) = line.glyph_at(col) else {
        return (col, col);
    };
    let mut range = (hit.col, hit.col + hit.width);
    if kind(hit.text) == 2 {
        return range;
    }
    let mut start = None;
    for g in line.glyphs() {
        if kind(g.text) != kind(hit.text) {
            if g.col > col {
                break;
            }
            start = None;
            continue;
        }
        start.get_or_insert(g.col);
        range = (start.unwrap_or(g.col), g.col + g.width);
    }
    range
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(row: u16, text: &str) -> Value {
        json!({"row": row, "runs": [{"text": text, "cols": text.chars().map(char_width).sum::<u16>()}]})
    }

    fn frame(full: bool, lines: Vec<Value>) -> Value {
        json!({"full": full, "cols": 20, "rows": 4, "cursor": [3, 1], "lines": lines})
    }

    fn screen(rows: &[&str]) -> Screen {
        let lines = (0..).zip(rows).map(|(i, t)| line(i, t)).collect();
        let mut s = Screen::default();
        s.apply(&frame(true, lines));
        s
    }

    fn texts(s: &Screen) -> Vec<String> {
        s.lines.iter().map(|l| l.text(0, s.cols)).collect()
    }

    #[test]
    fn a_full_frame_replaces_everything() {
        let mut s = screen(&["one", "two", "three", "four"]);
        assert_eq!(texts(&s), ["one", "two", "three", "four"]);
        assert_eq!((s.cols, s.rows, s.cursor), (20, 4, Some((3, 1))));
        s.apply(
            &json!({"full": true, "cols": 10, "rows": 2, "lines": [line(1, "x")],
            "app_cursor": true, "bracketed_paste": true, "scroll": 3, "scrollback": 9}),
        );
        assert_eq!(texts(&s), ["", "x"]);
        assert_eq!((s.cols, s.rows, s.cursor), (10, 2, None));
        assert!(s.app_cursor && s.bracketed_paste);
        assert_eq!((s.scroll, s.scrollback, s.top()), (3, 9, 6));
    }

    #[test]
    fn a_partial_frame_touches_only_its_rows() {
        let mut s = screen(&["one", "two", "three", "four"]);
        let before = s.lines.clone();
        s.apply(&frame(
            false,
            vec![line(1, "TWO"), line(2, "three"), line(9, "off")],
        ));
        assert_eq!(texts(&s), ["one", "TWO", "three", "four"]);
        assert!(Rc::ptr_eq(&s.lines[0], &before[0]));
        assert!(!Rc::ptr_eq(&s.lines[1], &before[1]));
        // Sent again but unchanged: still the same line, with the row it drew.
        assert!(Rc::ptr_eq(&s.lines[2], &before[2]));
    }

    #[test]
    fn scrolled_lines_are_reused() {
        let mut s = screen(&["one", "two", "three", "four"]);
        let before = s.lines.clone();
        let moved = ["two", "three", "four", "five"];
        let lines = (0..).zip(moved).map(|(i, t)| line(i, t)).collect();
        s.apply(&frame(true, lines));
        assert_eq!(texts(&s), moved);
        for i in 0..3 {
            assert!(Rc::ptr_eq(&s.lines[i], &before[i + 1]), "row {i}");
        }
    }

    #[test]
    fn a_resize_keeps_what_is_there() {
        let mut s = screen(&["one", "two", "three", "four"]);
        s.apply(&json!({"full": false, "cols": 20, "rows": 6, "lines": [line(5, "six")]}));
        assert_eq!(texts(&s), ["one", "two", "three", "four", "", "six"]);
        s.apply(&json!({"full": false, "cols": 20, "rows": 2, "lines": []}));
        assert_eq!(texts(&s), ["one", "two"]);
    }

    #[test]
    fn runs_carry_their_attributes() {
        let l = Line::parse(&json!({"row": 0, "runs": [
            {"text": "a", "cols": 1, "fg": "1", "bg": "#102030", "bold": true, "inverse": true},
            {"text": "b", "cols": 1, "fg": "300", "bg": "#zz", "italic": true, "underline": true},
        ]}));
        let [a, b] = &l.runs[..] else { panic!() };
        assert_eq!((a.fg, a.bg), (Ink::Index(1), Ink::Rgb(0x102030)));
        assert!(a.bold && a.inverse && !a.italic && !a.underline);
        // Nonsense colours fall back to the default.
        assert_eq!((b.fg, b.bg), (Ink::Default, Ink::Default));
        assert!(b.italic && b.underline && !b.bold);
    }

    #[test]
    fn malformed_frames_do_not_panic() {
        let mut s = screen(&["one"]);
        for bad in [
            json!(null),
            json!({"full": true, "cols": -1, "rows": "x", "lines": 3}),
            json!({"rows": 2, "cols": 5, "cursor": [1], "lines": [{}, {"row": 1, "runs": [7]}]}),
        ] {
            s.apply(&bad);
        }
        assert_eq!(s.lines.len(), 2);
    }

    #[test]
    fn glyphs_know_their_columns() {
        let l = Line::plain("a日e\u{301}🚀z");
        let got: Vec<_> = l.glyphs().map(|g| (g.text, g.col, g.width)).collect();
        assert_eq!(
            got,
            [
                ("a", 0, 1),
                ("日", 1, 2),
                ("e\u{301}", 3, 1),
                ("🚀", 4, 2),
                ("z", 6, 1)
            ]
        );
        assert_eq!(l.glyph_at(2).map(|g| g.text), Some("日"));
        assert_eq!(l.glyph_at(7), None);
        // The daemon's width wins over ours.
        let odd = Run {
            text: "⏺".into(),
            cols: 2,
            ..Run::default()
        };
        assert_eq!(odd.glyphs(5).next().map(|g| (g.col, g.width)), Some((5, 2)));
    }

    #[test]
    fn links_are_found_whole() {
        let mut s = screen(&["see https://a.io/b_(c).", "(http://x.dev)", "no link", ""]);
        s.cols = 40;
        let (url, cells) = s.link_at(0, 10).unwrap();
        assert_eq!(url, "https://a.io/b_(c)");
        assert_eq!(cells, [(0, 4, 22)]);
        assert_eq!(s.link_at(1, 3).unwrap().0, "http://x.dev");
        for (row, col) in [(0, 1), (0, 22), (1, 13), (2, 1), (3, 0), (9, 0)] {
            assert_eq!(s.link_at(row, col), None, "{row},{col}");
        }
    }

    #[test]
    fn a_wrapped_link_is_one_link() {
        // 20 columns: the address fills the first row and goes on.
        let s = screen(&["go https://wot.dev/ab", "cd/ef next", "", ""]);
        let mut s = s;
        s.cols = 21;
        for (row, col) in [(0, 5), (1, 2)] {
            let (url, cells) = s.link_at(row, col).unwrap();
            assert_eq!(url, "https://wot.dev/abcd/ef");
            assert_eq!(cells, [(0, 3, 21), (1, 0, 5)]);
        }
        assert_eq!(s.link_at(1, 7), None);
    }

    fn picked(s: &Screen, sel: &Selection) -> String {
        sel.text(s.cols)
    }

    #[test]
    fn selecting_by_cell_word_and_line() {
        let s = screen(&["cargo test --lib", "ok (12 passed)", "", "done"]);
        let mut sel = Selection::start(&s, 0, 6.2, 1);
        assert!(sel.is_empty());
        sel.extend(&s, 1, 2.1);
        assert_eq!(picked(&s, &sel), "test --lib\nok");
        assert_eq!(
            (sel.cols(0, 20), sel.cols(1, 20)),
            (Some((6, 20)), Some((0, 2)))
        );
        // Backwards past the anchor.
        sel.extend(&s, 0, 0.0);
        assert_eq!(picked(&s, &sel), "cargo");

        let mut word = Selection::start(&s, 0, 7.9, 2);
        assert_eq!(picked(&s, &word), "test");
        word.extend(&s, 0, 12.0);
        assert_eq!(picked(&s, &word), "test --lib");
        word.extend(&s, 0, 1.0);
        assert_eq!(picked(&s, &word), "cargo test");
        assert_eq!(picked(&s, &Selection::start(&s, 1, 3.0, 2)), "(");

        let mut line = Selection::start(&s, 1, 3.0, 3);
        assert_eq!(picked(&s, &line), "ok (12 passed)");
        line.extend(&s, 3, 0.0);
        assert_eq!(picked(&s, &line), "ok (12 passed)\n\ndone");
    }

    #[test]
    fn a_selection_follows_its_text_and_goes_when_it_changes() {
        let mut s = screen(&["one", "two", "three", "four"]);
        let mut sel = Selection::start(&s, 1, 0.0, 3);
        assert_eq!(sel.cols(1, 20), Some((0, 20)));
        // One more line of output: "two" moved up a row and is still selected.
        let up = (0..).zip(["two", "three", "four", "five"]);
        let mut f = frame(true, up.map(|(i, t)| line(i, t)).collect());
        f["scrollback"] = json!(1);
        s.apply(&f);
        assert!(sel.keep(&s));
        assert_eq!(picked(&s, &sel), "two");
        // Scrolled out of view, the text is still there to copy.
        f["scrollback"] = json!(50);
        s.apply(&f);
        assert!(sel.keep(&s));
        assert_eq!(picked(&s, &sel), "two");
        // Overwritten: gone.
        f["scrollback"] = json!(1);
        f["lines"][0] = line(0, "TWO");
        s.apply(&f);
        assert!(!sel.keep(&s));
    }
}
