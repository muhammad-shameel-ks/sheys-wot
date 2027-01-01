//! The parsed terminal screen behind a shell: vt100 state, query replies and frame rows.

use std::io::Write as _;
use std::num::NonZeroU16;

use vt100::{Callbacks, Color, Parser, Screen};
use wot_protocol::{TerminalFrame, TerminalLine, TerminalRun};

use super::SCROLLBACK_LINES;

/// Everything one frame needs, including the rows to compare against the last frame.
pub(super) struct Snapshot {
    pub cols: u16,
    pub rows: u16,
    pub cursor: Option<(u16, u16)>,
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub scroll: u32,
    pub scrollback: u32,
    pub lines: Vec<Vec<TerminalRun>>,
}

impl Snapshot {
    pub fn full_frame(&self) -> TerminalFrame {
        TerminalFrame {
            full: true,
            cols: self.cols,
            rows: self.rows,
            cursor: self.cursor,
            app_cursor: self.app_cursor,
            bracketed_paste: self.bracketed_paste,
            scroll: self.scroll,
            scrollback: self.scrollback,
            lines: all_lines(&self.lines),
        }
    }

    /// The next frame for a watcher that last received `last`, or `None` when nothing visible
    /// changed. A resize, a scroll or `force_full` sends every row.
    pub fn frame_since(&self, last: &Snapshot, force_full: bool) -> Option<TerminalFrame> {
        if force_full
            || self.cols != last.cols
            || self.rows != last.rows
            || self.lines.len() != last.lines.len()
        {
            return Some(self.full_frame());
        }
        let mut lines = Vec::new();
        for (row, line) in self.lines.iter().enumerate() {
            if last.lines.get(row) != Some(line) {
                lines.push(TerminalLine {
                    row: u16::try_from(row).unwrap_or(u16::MAX),
                    runs: line.clone(),
                });
            }
        }
        let meta_changed = self.cursor != last.cursor
            || self.app_cursor != last.app_cursor
            || self.bracketed_paste != last.bracketed_paste
            || self.scroll != last.scroll
            || self.scrollback != last.scrollback;
        if lines.is_empty() && !meta_changed {
            return None;
        }
        Some(TerminalFrame {
            full: false,
            cols: self.cols,
            rows: self.rows,
            cursor: self.cursor,
            app_cursor: self.app_cursor,
            bracketed_paste: self.bracketed_paste,
            scroll: self.scroll,
            scrollback: self.scrollback,
            lines,
        })
    }
}

fn all_lines(lines: &[Vec<TerminalRun>]) -> Vec<TerminalLine> {
    lines
        .iter()
        .enumerate()
        .map(|(row, runs)| TerminalLine {
            row: u16::try_from(row).unwrap_or(u16::MAX),
            runs: runs.clone(),
        })
        .collect()
}

/// VT100 parser plus replies to queries programs wait for (device attributes, cursor position).
pub(super) struct ScreenState {
    parser: Parser<Queries>,
    cols: u16,
    rows: u16,
}

impl ScreenState {
    pub fn new(cols: u16, rows: u16) -> Self {
        let parser =
            Parser::new_with_callbacks(nz(rows), nz(cols), SCROLLBACK_LINES, Queries::default());
        Self { parser, cols, rows }
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    /// Feeds PTY output to the screen and returns any bytes the terminal must answer with.
    pub fn process(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.parser.process(bytes);
        std::mem::take(&mut self.parser.callbacks_mut().pending)
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.cols = cols;
        self.rows = rows;
        self.parser.set_size(nz(rows), nz(cols));
    }

    /// Renders the visible screen at `scroll` lines above the live screen.
    pub fn snapshot(&mut self, scroll: u32) -> Snapshot {
        let scrollback = self.parser.screen().scrollback_len();
        let scroll = (scroll as usize).min(scrollback);
        self.parser.screen_mut().set_scrollback(scroll);
        let screen = self.parser.screen();
        let lines = (0..self.rows)
            .map(|row| render_row(screen, row, self.cols))
            .collect();
        let cursor = if screen.hide_cursor() {
            None
        } else {
            // The wire type is (column, row).
            let (row, col) = screen.cursor_position();
            Some((col, row))
        };
        let app_cursor = screen.application_cursor();
        let bracketed_paste = screen.bracketed_paste();
        self.parser.screen_mut().set_scrollback(0);
        Snapshot {
            cols: self.cols,
            rows: self.rows,
            cursor,
            app_cursor,
            bracketed_paste,
            scroll: u32::try_from(scroll).unwrap_or(u32::MAX),
            scrollback: u32::try_from(scrollback).unwrap_or(u32::MAX),
            lines,
        }
    }
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).unwrap_or(NonZeroU16::MIN)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Style {
    fg: Color,
    bg: Color,
    bold: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl Style {
    fn of(cell: &vt100::Cell) -> Self {
        Self {
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        }
    }
}

fn color(value: Color) -> Option<String> {
    match value {
        Color::Default => None,
        Color::Idx(i) => Some(i.to_string()),
        Color::Rgb(r, g, b) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
    }
}

fn render_row(screen: &Screen, row: u16, cols: u16) -> Vec<TerminalRun> {
    let mut runs: Vec<TerminalRun> = Vec::new();
    let mut current: Option<Style> = None;
    for col in 0..cols {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        // The leading cell of a wide character already covered the continuation column.
        if cell.is_wide_continuation() {
            continue;
        }
        let style = Style::of(cell);
        if current != Some(style) {
            runs.push(TerminalRun {
                text: String::new(),
                cols: 0,
                fg: color(style.fg),
                bg: color(style.bg),
                bold: style.bold,
                italic: style.italic,
                underline: style.underline,
                inverse: style.inverse,
            });
            current = Some(style);
        }
        let width = if cell.is_wide() { 2 } else { 1 };
        let run = runs.last_mut().expect("a run was just pushed");
        if cell.contents().is_empty() {
            run.text.push(' ');
        } else {
            run.text.push_str(cell.contents());
        }
        run.cols = run.cols.saturating_add(width);
    }
    trim_plain_spaces(&mut runs);
    runs
}

/// Drops blank cells with default attributes at the right edge; they add nothing to render.
fn trim_plain_spaces(runs: &mut Vec<TerminalRun>) {
    while let Some(last) = runs.last_mut() {
        if last.fg.is_some()
            || last.bg.is_some()
            || last.bold
            || last.italic
            || last.underline
            || last.inverse
        {
            break;
        }
        let trimmed = last.text.trim_end_matches(' ');
        let removed = last.text.len() - trimmed.len();
        if removed == 0 {
            break;
        }
        last.text.truncate(trimmed.len());
        last.cols = last
            .cols
            .saturating_sub(u16::try_from(removed).unwrap_or(u16::MAX));
        if last.text.is_empty() {
            runs.pop();
        } else {
            break;
        }
    }
}

/// Collects terminal replies while vt100 parses.
#[derive(Default)]
struct Queries {
    pending: Vec<u8>,
}

impl Callbacks for Queries {
    fn unhandled_csi(
        &mut self,
        screen: &mut Screen,
        i1: Option<u8>,
        _i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first().copied()).unwrap_or(0);
        match (i1, c) {
            // Primary device attributes: a VT220 with colour.
            (None, 'c') if first == 0 => {
                self.pending.extend_from_slice(b"\x1b[?62;22c");
            }
            // Secondary device attributes: xterm-like id, patch level and ROM version.
            (Some(b'>'), 'c') if first == 0 => {
                self.pending.extend_from_slice(b"\x1b[>0;10;1c");
            }
            // Device status report.
            (None, 'n') if first == 5 => {
                self.pending.extend_from_slice(b"\x1b[0n");
            }
            // Cursor position report (1-based, row then column).
            (None, 'n') if first == 6 => {
                self.cursor(screen, false);
            }
            (Some(b'?'), 'n') if first == 6 => {
                self.cursor(screen, true);
            }
            _ => {}
        }
    }
}

impl Queries {
    fn cursor(&mut self, screen: &Screen, private: bool) {
        let (row, col) = screen.cursor_position();
        let mark = if private { "?" } else { "" };
        let _ = write!(
            self.pending,
            "\x1b[{mark}{};{}R",
            u32::from(row) + 1,
            u32::from(col) + 1
        );
    }
}
