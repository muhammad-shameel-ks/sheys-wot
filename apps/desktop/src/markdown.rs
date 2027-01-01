//! Markdown-lite for assistant bubbles and skill/memory body text.
//!
//! A small, hand-rolled dialect (no external parser):
//!
//! - Blocks: ATX headings, fenced code, `-`/`*`/`1.` lists, `>` quotes,
//!   `---`/`***` rules and blank-line separated paragraphs.
//! - Inline: `**bold**`, `*italic*`, `` `code` `` and `[label](url)`
//!   (the label renders as a mention-coloured link span that opens the URL),
//!   and bare `https://` addresses.
//!   Markers toggle state, so unclosed markers simply run to the end of the
//!   text. `**` is always consumed as bold before a single `*` is considered
//!   for italic, and nothing inside a code span is a marker.
//!
//! [`parse_spans`] emits word tokens: a trailing space stays attached to the
//! word it follows (unless a marker boundary intervenes, in which case the
//! space leads the next token), so joining spans with the markers removed
//! reconstructs the source minus link destinations. That mirrors the old
//! `rich_text` split, which is what makes the flex-wrap row wrap at word
//! boundaries. `@mentions` are recognised at render time, like `rich_text`.

use crate::live_md::LiveReply;
use crate::{
    BORDER, BORDER2, Bot, MENTION, State, TEXT, TEXT2, TEXT3, body, c, icons, links, motion, pane,
    qr,
};
use crate::{R_CARD, R_INNER};
use rune::{Color, Curve, Easing, El, TextStyle, Transition, Tx, col, el, memo, row, text};
use std::collections::HashMap;
use std::sync::Arc;

/// Colour for inline code spans where no wot sets the accent.
const CODE_COLOR: &str = "#7ee0c3";

/// How long a code block's button says "Copied".
pub(crate) const COPIED_FOR: f64 = 1.6;

/// What a surface adds to the plain text it draws.
#[derive(Clone, Copy)]
pub(crate) struct MdCtx<'a> {
    /// Roster for @mention chips; `None` keeps mentions as text.
    pub(crate) bots: Option<&'a [Bot]>,
    /// Namespaces chip, link and copy-button keys per message.
    pub(crate) key_prefix: &'a str,
    /// The colour of the wot this chat is with, readable on the chat's background.
    pub(crate) accent: Option<Color>,
    /// The code block that was copied just now (`State::code_copied`).
    pub(crate) copied: Option<&'a str>,
}

impl<'a> MdCtx<'a> {
    /// No roster and no accent: text that is not part of a chat.
    pub(crate) fn plain(key_prefix: &'a str) -> Self {
        Self {
            bots: None,
            key_prefix,
            accent: None,
            copied: None,
        }
    }

    fn accent_or(&self, hex: &str) -> Color {
        self.accent.unwrap_or_else(|| c(hex))
    }

    /// Text the reader can select and copy, highlighted in the wot's colour.
    fn select(&self, el: El) -> El {
        let el = el.selectable(true);
        match self.accent {
            Some(accent) => el.selection_color(accent.alpha(0.32)),
            None => el,
        }
    }
}

const HEADING_SIZES: [f32; 6] = [20.0, 17.0, 15.0, 14.0, 13.0, 13.0];

/// One list item: its text plus the marker/indent the source line carried,
/// so nested items indent and ordered items keep their `1.`/`2.` marker
/// instead of flattening into bullets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    /// Nesting level from the leading indent (2 columns per level, capped).
    pub indent: u8,
    /// Ordered marker as written (`"1."`, `"12."`); `None` is a bullet.
    pub marker: Option<String>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableData {
    pub headers: Vec<String>,
    pub alignments: Vec<TableAlign>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading(u8, String),
    Para(String),
    /// Language as written after the fence (empty when none), and the code.
    Code(String, String),
    /// A ```` ```qr ```` fence: its text, drawn as a QR code.
    Qr(String),
    List(Vec<ListItem>),
    Quote(String),
    Rule,
    Table(TableData),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) text: String,
    pub(crate) bold: bool,
    pub(crate) code: bool,
    pub(crate) italic: bool,
    /// Where a link goes. Empty when it is not a web address, so it only looks like one.
    pub(crate) link: Option<Arc<str>>,
}

/// ```` ``` ```` opens or closes a fence, unless the line closes it again itself
/// (```` ```npm i``` ````): that is a code span.
pub(crate) fn is_fence(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("```")
        .is_some_and(|rest| !rest.trim_start_matches('`').contains('`'))
}

/// The code of a line that is nothing but one code span: a command on a line of its own.
fn only_code(line: &str) -> Option<&str> {
    let t = line.trim();
    let inner = t.trim_start_matches('`');
    let ticks = t.len() - inner.len();
    let inner = inner.strip_suffix(&t[..ticks])?.trim();
    (ticks > 0 && !inner.is_empty() && !inner.contains('`')).then_some(inner)
}

/// `# Title` … `###### Title`; the space after the hashes is required.
fn heading(line: &str) -> Option<(u8, String)> {
    let t = line.trim_start();
    let level = t.bytes().take_while(|b| *b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &t[level..];
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    Some((level as u8, rest.trim().to_string()))
}

/// A line of 3+ identical `-`, `*` or `_` characters (spaces allowed between).
fn is_rule(line: &str) -> bool {
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for ch in line.trim().chars() {
        if ch.is_whitespace() {
            continue;
        }
        if !matches!(ch, '-' | '*' | '_') {
            return false;
        }
        match marker {
            None => marker = Some(ch),
            Some(m) if m == ch => {}
            Some(_) => return false,
        }
        count += 1;
    }
    count >= 3
}

/// Nesting level of a list line: 2 indent columns per level (a tab counts
/// as 2), capped so a pathological indent cannot push the item off-screen.
fn list_indent(line: &str) -> u8 {
    let mut cols = 0u32;
    for ch in line.chars() {
        match ch {
            ' ' => cols += 1,
            '\t' => cols += 2,
            _ => break,
        }
    }
    ((cols / 2).min(8)) as u8
}

/// A `- `, `* ` or `1. ` list line as a [`ListItem`] (marker/indent kept,
/// item text trimmed).
fn list_item(line: &str) -> Option<ListItem> {
    let indent = list_indent(line);
    let t = line.trim_start();
    if let Some(rest) = t
        .strip_prefix("- ")
        .or_else(|| t.strip_prefix("* "))
        .or_else(|| t.strip_prefix("-\t"))
        .or_else(|| t.strip_prefix("*\t"))
    {
        return Some(ListItem {
            indent,
            marker: None,
            text: rest.trim().to_string(),
        });
    }
    let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 {
        let after = &t[digits..];
        if let Some(rest) = after
            .strip_prefix(". ")
            .or_else(|| after.strip_prefix(".\t"))
        {
            return Some(ListItem {
                indent,
                marker: Some(format!("{}.", &t[..digits])),
                text: rest.trim().to_string(),
            });
        }
    }
    None
}

/// The text of a `> ` quote line (the `>` and one following space stripped).
fn quote_text(line: &str) -> Option<String> {
    let t = line.trim_start();
    let rest = t.strip_prefix('>')?;
    Some(rest.trim().to_string())
}

/// Split a markdown table row into trimmed cell strings, respecting `\|`
/// escapes and inline code backticks. Returns `None` if the line has no `|`.
fn split_table_row(line: &str) -> Option<Vec<String>> {
    let t = line.trim();
    if !t.contains('|') {
        return None;
    }
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = if t.ends_with('|') && !t.ends_with("\\|") {
        &t[..t.len() - 1]
    } else {
        t
    };

    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut in_code = false;
    let chars: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' && i + 1 < chars.len() && chars[i + 1] == '|' && !in_code {
            cur.push('|');
            i += 2;
            continue;
        }
        if ch == '`' {
            in_code = !in_code;
            cur.push(ch);
            i += 1;
            continue;
        }
        if ch == '|' && !in_code {
            cells.push(cur.trim().to_string());
            cur.clear();
            i += 1;
            continue;
        }
        cur.push(ch);
        i += 1;
    }
    cells.push(cur.trim().to_string());
    Some(cells)
}

/// Parse a GFM table separator row (e.g. `| :--- | :---: | ---: |`).
fn parse_table_separator(line: &str, expected_cols: usize) -> Option<Vec<TableAlign>> {
    if expected_cols == 0 {
        return None;
    }
    let cells = split_table_row(line)?;
    if cells.len() != expected_cols {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in &cells {
        let c = cell.trim();
        if c.is_empty() {
            return None;
        }
        let left_colon = c.starts_with(':');
        let right_colon = c.ends_with(':');
        let dashes = c.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || !dashes.chars().all(|ch| ch == '-') {
            return None;
        }
        let align = match (left_colon, right_colon) {
            (true, true) => TableAlign::Center,
            (false, true) => TableAlign::Right,
            _ => TableAlign::Left,
        };
        aligns.push(align);
    }
    Some(aligns)
}

fn try_parse_table_start(
    header_line: &str,
    sep_line: &str,
) -> Option<(Vec<String>, Vec<TableAlign>)> {
    let headers = split_table_row(header_line)?;
    let alignments = parse_table_separator(sep_line, headers.len())?;
    Some((headers, alignments))
}

/// Does this line start a non-paragraph block? (Paragraphs stop before it.)
fn starts_block(line: &str) -> bool {
    is_fence(line)
        || heading(line).is_some()
        || is_rule(line)
        || list_item(line).is_some()
        || quote_text(line).is_some()
}

pub fn parse_blocks(source: &str) -> Vec<Block> {
    let lines: Vec<&str> = source.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if is_fence(line) {
            let lang = line.trim().trim_start_matches('`').trim();
            i += 1;
            let mut body: Vec<&str> = Vec::new();
            while i < lines.len() && !is_fence(lines[i]) {
                body.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1; // closing fence
            }
            let mut code = body.join("\n");
            while code.ends_with('\n') {
                code.truncate(code.len() - 1);
            }
            blocks.push(if lang == "qr" && !code.trim().is_empty() {
                Block::Qr(code.trim().to_string())
            } else {
                let lang = lang.split_whitespace().next().unwrap_or_default();
                Block::Code(lang.to_string(), code)
            });
            continue;
        }
        if let Some((level, text)) = heading(line) {
            blocks.push(Block::Heading(level, text));
            i += 1;
            continue;
        }
        if is_rule(line) {
            blocks.push(Block::Rule);
            i += 1;
            continue;
        }
        if list_item(line).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                match list_item(lines[i]) {
                    Some(item) => {
                        items.push(item);
                        i += 1;
                    }
                    None => break,
                }
            }
            blocks.push(Block::List(items));
            continue;
        }
        if quote_text(line).is_some() {
            let mut parts: Vec<String> = Vec::new();
            while i < lines.len() {
                match quote_text(lines[i]) {
                    Some(text) => {
                        if !text.is_empty() {
                            parts.push(text);
                        }
                        i += 1;
                    }
                    None => break,
                }
            }
            blocks.push(Block::Quote(parts.join(" ")));
            continue;
        }
        if i + 1 < lines.len()
            && let Some((headers, alignments)) = try_parse_table_start(line, lines[i + 1])
        {
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() && !lines[i].trim().is_empty() && !starts_block(lines[i]) {
                let Some(mut row_cells) = split_table_row(lines[i]) else {
                    break;
                };
                row_cells.resize(headers.len(), String::new());
                rows.push(row_cells);
                i += 1;
            }
            blocks.push(Block::Table(TableData {
                headers,
                alignments,
                rows,
            }));
            continue;
        }
        // Paragraph: consecutive plain lines, joined with a space.
        let mut parts = vec![line.trim().to_string()];
        i += 1;
        while i < lines.len() && !lines[i].trim().is_empty() && !starts_block(lines[i]) {
            if i + 1 < lines.len() && try_parse_table_start(lines[i], lines[i + 1]).is_some() {
                break;
            }
            parts.push(lines[i].trim().to_string());
            i += 1;
        }
        let commands: Option<Vec<&str>> = parts.iter().map(|p| only_code(p)).collect();
        blocks.push(match commands {
            Some(lines) => Block::Code(String::new(), lines.join("\n")),
            None => Block::Para(parts.join(" ")),
        });
    }
    if blocks.is_empty() {
        vec![Block::Para(String::new())]
    } else {
        blocks
    }
}

fn flush_span(spans: &mut Vec<Span>, buf: &mut String, bold: bool, code: bool, italic: bool) {
    if buf.is_empty() {
        return;
    }
    let text = std::mem::take(buf);
    let mut push = |text: &str, link: Option<Arc<str>>| {
        if !text.is_empty() {
            spans.push(Span {
                text: text.to_string(),
                bold,
                code,
                italic,
                link,
            });
        }
    };
    match split_url(&text) {
        Some((before, url, after)) => {
            push(before, None);
            push(url, Some(url.into()));
            push(after, None);
        }
        None => push(&text, None),
    }
}

/// Split a word around the bare web address in it, leaving the punctuation of the sentence out.
pub(crate) fn split_url(word: &str) -> Option<(&str, &str, &str)> {
    let start = word.find("https://").or_else(|| word.find("http://"))?;
    let (before, rest) = word.split_at(start);
    if before.chars().any(char::is_alphanumeric) {
        return None;
    }
    let mut url = rest
        .split(|c: char| c.is_whitespace() || "<>\"`".contains(c))
        .next()?;
    while let Some(last) = url.chars().last() {
        let closes =
            |open, close| last == close && url.matches(close).count() > url.matches(open).count();
        if !(".,;:!?'*".contains(last) || closes('(', ')') || closes('[', ']')) {
            break;
        }
        url = &url[..url.len() - last.len_utf8()];
    }
    let host = url.split_once("://")?.1;
    host.starts_with(char::is_alphanumeric)
        .then(|| (before, url, &rest[url.len()..]))
}

/// One piece of link text: a press opens the address in the browser, resting on it shows the
/// address and a QR code button (`links::tip_view`).
pub(crate) fn link_piece(
    key: String,
    url: &Arc<str>,
    piece: String,
    style: TextStyle,
    color: Color,
) -> El {
    let (open, tip, at) = (url.clone(), url.clone(), key.clone());
    // The space that ends a word is not part of the link's line.
    let line = rune::TextDecoration::underline(0..piece.trim_end().len());
    text(piece)
        .font(style)
        .color(color)
        .shrink()
        .text_decoration(line)
        .key(key)
        .role("link")
        .cursor(rune::Cursor::Pointer)
        .on_press(pane::press_tx(move |st: &mut State, tx: &mut Tx| {
            links::open(st, tx, &open)
        }))
        .hover_delays(links::TIP_AFTER, links::TIP_LINGER)
        .on_hover_change(pane::told(move |st: &mut State, inside, _tx: &mut Tx| {
            links::hover(st, &tip, &at, inside);
        }))
}

/// If `chars[start..]` is `[label](url)`, return the label, the URL and the index just
/// past the closing `)`.
fn parse_link(chars: &[char], start: usize) -> Option<(String, String, usize)> {
    let mut j = start + 1;
    while j < chars.len() && chars[j] != ']' {
        j += 1;
    }
    if j >= chars.len() || j + 1 >= chars.len() || chars[j + 1] != '(' {
        return None;
    }
    let mut k = j + 2;
    let mut depth = 0;
    while k < chars.len() && (chars[k] != ')' || depth > 0) {
        depth += i32::from(chars[k] == '(') - i32::from(chars[k] == ')');
        k += 1;
    }
    if k >= chars.len() {
        return None;
    }
    // `[label](url "title")`: only the address matters.
    let inside: String = chars[j + 2..k].iter().collect();
    let url = inside.split_whitespace().next().unwrap_or_default();
    let label = chars[start + 1..j].iter().collect();
    Some((label, url.to_string(), k + 1))
}

pub(crate) fn parse_spans(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans: Vec<Span> = Vec::new();
    let mut buf = String::new();
    let mut bold = false;
    let mut code = false;
    let mut italic = false;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if !code {
            if ch == '[' {
                if let Some((label, url, end)) = parse_link(&chars, i) {
                    flush_span(&mut spans, &mut buf, bold, code, italic);
                    let web = ["https://", "http://", "mailto:"]
                        .iter()
                        .any(|scheme| url.starts_with(scheme));
                    let link: Arc<str> = if web { url.into() } else { "".into() };
                    for mut span in parse_spans(&label) {
                        span.link = Some(link.clone());
                        spans.push(span);
                    }
                    i = end;
                    continue;
                }
                // Not a link: `[` is literal text.
            } else if ch == '`' {
                flush_span(&mut spans, &mut buf, bold, code, italic);
                code = !code;
                i += 1;
                continue;
            } else if ch == '*' {
                flush_span(&mut spans, &mut buf, bold, code, italic);
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    bold = !bold;
                    i += 2;
                } else {
                    italic = !italic;
                    i += 1;
                }
                continue;
            }
        } else if ch == '`' {
            flush_span(&mut spans, &mut buf, bold, code, italic);
            code = false;
            i += 1;
            continue;
        }
        if ch == '\r' {
            i += 1;
            continue;
        }
        if ch.is_whitespace() {
            // Word boundary: the space stays with the word it follows, unless
            // it only leads the buffer (start of text, or just after a marker
            // flush) — then it carries over to the next word.
            let had_word = buf.chars().any(|c| !c.is_whitespace());
            buf.push(' ');
            if had_word {
                flush_span(&mut spans, &mut buf, bold, code, italic);
            }
            i += 1;
            continue;
        }
        buf.push(ch);
        i += 1;
    }
    flush_span(&mut spans, &mut buf, bold, code, italic);
    spans
}

/// Style + colour for one span, derived from the caller's base style/colour.
fn span_style(span: &Span, base_color: Color, style: TextStyle, ctx: &MdCtx) -> (TextStyle, Color) {
    let mut st = style;
    if span.bold {
        // `weight` is a plain pub field (tok.rs), so cloning the base style
        // and bumping the weight keeps size, line-height, family, etc.
        st.weight = 700.0;
    }
    if span.italic {
        // `TextStyle::italic()` (tok.rs) selects the family's italic face.
        st = st.italic();
    }
    if span.code {
        st = st.mono();
    }
    let mut colr = base_color;
    if span.code {
        colr = ctx.accent_or(CODE_COLOR);
    }
    if span.link.is_some() {
        colr = ctx.accent_or(MENTION);
    }
    // @mentions: plain word spans only (the pre-existing rich_text rule).
    let trimmed = span.text.trim();
    let is_mention = !span.bold
        && !span.code
        && !span.italic
        && span.link.is_none()
        && trimmed.starts_with('@')
        && trimmed.len() > 1;
    if is_mention {
        colr = c(MENTION);
    }
    (st, colr)
}

/// Split one span's text into ≤28-char pieces (char-boundary safe,
/// concatenation preserved exactly), so a long unbroken token in the
/// flex-wrap row wraps mid-token instead of overflowing its box —
/// the chunking half of the old `wrap_text` fallback, now inside the
/// markdown renderer so long URLs/tokens no longer force the whole
/// message onto the plain path.
pub(crate) fn chunk_span_text(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 28 {
        return vec![text.to_string()];
    }
    chars.chunks(28).map(|c| c.iter().collect()).collect()
}

/// Visual rows per fenced-code line: lines longer than
/// [`CODE_CHUNK_CHARS`] chars wrap mid-line into stacked chunks (exact
/// concatenation per line, leading spaces kept in the first chunk), so a
/// long line paints inside the code box instead of past the window edge.
pub(crate) fn code_line_chunks(code: &str) -> Vec<Vec<String>> {
    if code.is_empty() {
        return vec![vec![" ".to_string()]];
    }
    code.split('\n')
        .map(|line| {
            if line.is_empty() {
                // Blank line keeps its height, as the old single-text
                // code path's `" "` placeholder did for empty code.
                return vec![" ".to_string()];
            }
            let chars: Vec<char> = line.chars().collect();
            if chars.len() <= CODE_CHUNK_CHARS {
                vec![line.to_string()]
            } else {
                chars
                    .chunks(CODE_CHUNK_CHARS)
                    .map(|c| c.iter().collect())
                    .collect()
            }
        })
        .collect()
}

/// Chars per visual code row. At the 12.5pt mono size a char advances
/// ~7.7pt (probe: a 315-char line shaped to 2434pt), so 64 chars ≈ 495pt
/// — inside the 503pt inner width of the narrowest code box (900px
/// window with the section panel open).
pub(crate) const CODE_CHUNK_CHARS: usize = 64;

#[allow(dead_code)] // kept for non-chat surfaces; chat uses the cached path
pub fn render_inline(source: &str, base_color: Color, style: TextStyle) -> El {
    render_inline_spans(
        &parse_spans(source),
        base_color,
        style,
        &MdCtx::plain("md"),
        "md-mention-0",
        false,
    )
}

/// A word of a reply that is still arriving fades in; one that is re-parsed away just goes.
fn fade_in(word: El) -> El {
    word.transition(Transition::asymmetric(
        Transition::opacity(),
        Transition::none(),
    ))
    .transition_motion(Curve::tween(0.18, Easing::EASE_OUT), rune::Anim::INSTANT)
    .enter_in_instant()
}

fn render_inline_spans(
    spans: &[Span],
    base_color: Color,
    style: TextStyle,
    ctx: &MdCtx,
    chip_prefix: &str,
    fade: bool,
) -> El {
    // `w_full` + `shrink`: inside a list/quote row this row is a flex
    // child next to the dot/bar, and a plain 100% width (no shrink)
    // pushed its right edge past the item by dot+gap (~13pt, probe
    // rects) because the row parent could not reclaim the overflow.
    // `shrink()` (flex-shrink 1, min-width 0) lets that parent shrink
    // the row to the width it allots after dot+gap. Dropping `w_full`
    // instead was measured worse: as an auto-width row child it took
    // its 648pt max-content width unwrapped (rect test in main.rs).
    // In a paragraph's column, `shrink` acts on the column's main
    // (vertical) axis only and the row still stretches full width.
    let mut out = row()
        .key("md-inline")
        .w_full()
        .flex_wrap()
        .gap(0.0)
        .shrink();
    if spans.is_empty() {
        // Keep an empty paragraph's line height, as rich_text's " " did.
        return out.child(text(" ".to_string()).font(style).color(base_color).shrink());
    }
    for (si, span) in spans.iter().enumerate() {
        let (st, colr) = span_style(span, base_color, style, ctx);
        let plain = |t: String| ctx.select(text(t).font(st).color(base_color).shrink());
        // Mention chips (chat bodies only, when a roster is supplied):
        // a plain (unbolded, non-code/italic/link) @word span becomes
        // the same avatar chip wrap_text used to require its own path
        // for — leading/trailing spaces and trailing punctuation stay
        // as plain text elements around the chip.
        if let Some(bots) = ctx.bots
            && !span.bold
            && !span.code
            && !span.italic
            && span.link.is_none()
        {
            let trimmed = span.text.trim();
            if trimmed.len() > 1 {
                if let Some((mention, suffix)) = crate::split_mention_word(trimmed) {
                    if span.text.starts_with(' ') {
                        out = out.child(plain(" ".to_string()));
                    }
                    out = out.child(crate::mention_chip(
                        format!("{chip_prefix}-{si}"),
                        bots,
                        &mention,
                    ));
                    if !suffix.is_empty() {
                        out = out.child(plain(suffix));
                    }
                    if span.text.ends_with(' ') {
                        out = out.child(plain(" ".to_string()));
                    }
                    continue;
                }
            }
        }
        for (pi, piece) in chunk_span_text(&span.text).into_iter().enumerate() {
            let link = span.link.as_ref().filter(|u| !u.is_empty());
            let word = match link {
                Some(url) => {
                    let key = format!("{chip_prefix}-link-{si}-{pi}");
                    link_piece(key, url, piece, st, colr)
                }
                None => text(piece).font(st).color(colr).shrink(),
            };
            let word = ctx.select(word);
            out = out.child(if fade { fade_in(word) } else { word });
        }
    }
    out
}

/// Cache key for a parsed assistant message: item key + text length +
/// FNV-1a hash of the bytes. Same key+len+hash reuses the parse;
/// mutated text (edit/rewrite) misses and reparses once.
pub(crate) type MdKey = (String, usize, u64);

pub(crate) fn md_key(item_key: &str, source: &str) -> MdKey {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in source.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (item_key.to_string(), source.len(), h)
}

/// A parsed message: blocks plus, per inline text, its word spans.
/// Building `El`s from this still clones span strings (elements own
/// their text), but skips `parse_blocks` + the `Vec<char>` span parse
/// on every rebuild. Shared via `Arc` from the `State` cache.
#[derive(Clone, Debug, Default)]
pub(crate) struct ParsedMd {
    pub(crate) blocks: Vec<Block>,
    pub(crate) spans: HashMap<String, Vec<Span>>,
}

impl ParsedMd {
    pub(crate) fn parse(source: &str) -> Self {
        let blocks = parse_blocks(source);
        let mut spans: HashMap<String, Vec<Span>> = HashMap::new();
        for block in &blocks {
            match block {
                Block::Heading(_, t) | Block::Para(t) | Block::Quote(t) => {
                    spans.entry(t.clone()).or_insert_with(|| parse_spans(t));
                }
                Block::List(items) => {
                    for item in items {
                        spans
                            .entry(item.text.clone())
                            .or_insert_with(|| parse_spans(&item.text));
                    }
                }
                Block::Table(table) => {
                    for cell in &table.headers {
                        spans
                            .entry(cell.clone())
                            .or_insert_with(|| parse_spans(cell));
                    }
                    for row_cells in &table.rows {
                        for cell in row_cells {
                            spans
                                .entry(cell.clone())
                                .or_insert_with(|| parse_spans(cell));
                        }
                    }
                }
                Block::Code(..) | Block::Qr(_) | Block::Rule => {}
            }
        }
        Self { blocks, spans }
    }

    /// [`Self::parse`] for a piece of a message: blank text has no blocks.
    pub(crate) fn parse_part(source: &str) -> Self {
        if source.trim().is_empty() {
            Self::default()
        } else {
            Self::parse(source)
        }
    }

    pub(crate) fn append(&mut self, next: Self) {
        self.blocks.extend(next.blocks);
        self.spans.extend(next.spans);
    }

    fn spans_for(&self, text: &str) -> &[Span] {
        self.spans.get(text).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

#[allow(dead_code)] // kept for non-chat surfaces; chat uses the cached path
pub fn render_markdown(source: &str) -> El {
    render_markdown_parsed(&ParsedMd::parse(source), &MdCtx::plain("md"))
}

/// Render parsed blocks for the surface `ctx` describes.
pub(crate) fn render_markdown_parsed(parsed: &ParsedMd, ctx: &MdCtx) -> El {
    let mut out = md_column();
    for (idx, block) in parsed.blocks.iter().enumerate() {
        out = out.child(render_block(parsed, idx, block, ctx, None));
    }
    out
}

/// The blocks of one message: one selection, copied as text rather than as the separate words
/// it is drawn from.
fn md_column() -> El {
    one_selection(col().key("md").w_full().gap(8.0))
}

/// Where a selected word sits, read from the keys in its path.
#[derive(Default, PartialEq)]
struct Place<'a> {
    /// `md-p3`, `md-table2`: paragraphs, lists and code blocks are blank lines apart.
    block: &'a str,
    /// The table row, whose cells are tabs apart.
    table_row: Option<&'a str>,
    line: &'a str,
}

fn place(path: &str) -> Place<'_> {
    let mut at = Place::default();
    let mut end = 0;
    for seg in path.split('/') {
        let start = end;
        end = start + seg.len() + 1;
        if !seg.starts_with("md-") || seg.starts_with("md-end") || seg.contains("-mention-") {
            continue;
        }
        if at.block.is_empty() {
            at.block = seg.split("-chunk").next().unwrap_or(seg);
        }
        let in_table = seg.strip_prefix("md-table").and_then(|s| s.split_once('-'));
        if in_table.is_some_and(|(_, part)| part == "head" || part.starts_with('r')) {
            at.table_row = Some(seg);
        }
        at.line = &path[..end - 1];
    }
    at
}

/// Selected words (path, text) as the message reads: words of a line run on, wrapped code lines
/// are joined again, and blocks stay apart.
fn join_selected<'a>(words: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let mut out = String::new();
    let mut last: Option<Place> = None;
    for (path, word) in words {
        let here = place(path);
        if let Some(last) = &last {
            let wrapped = here.line.ends_with('+');
            let sep = if here.line == last.line || (wrapped && here.block == last.block) {
                ""
            } else if here.block != last.block {
                "\n\n"
            } else if here.table_row.is_some() && here.table_row == last.table_row {
                "\t"
            } else {
                "\n"
            };
            if !sep.is_empty() {
                out.truncate(out.trim_end_matches(' ').len());
            }
            out.push_str(sep);
        }
        // A blank code line is drawn as one space.
        if !(word == " " && here.line.contains("-chunk")) {
            out.push_str(word);
        }
        last = Some(here);
    }
    out.truncate(out.trim_end_matches(' ').len());
    out
}

/// Makes the selectable texts inside `el` (keyed as this module keys them) one selection.
pub(crate) fn one_selection(el: El) -> El {
    el.selection_group(true)
        .selection_copy(|sel| {
            let texts = sel.texts().iter().filter(|t| t.is_selected());
            Some(join_selected(texts.map(|t| (t.path(), t.text()))))
        })
        // Plain text only: every word is its own element, and the HTML of the text as drawn would
        // paste each one as a paragraph.
        .selection_copy_html(|_| None)
}

/// What the copy button takes: the code, without the `$ ` of a pasted terminal session.
fn code_to_copy(code: &str) -> String {
    let lines = || code.lines().filter(|l| !l.trim().is_empty());
    if lines().next().is_some() && lines().all(|l| l.starts_with("$ ")) {
        let bare: Vec<&str> = code
            .lines()
            .map(|l| l.strip_prefix("$ ").unwrap_or(l))
            .collect();
        bare.join("\n")
    } else {
        code.to_string()
    }
}

/// The name a code block's header shows for the language written after the fence.
fn lang_label(lang: &str) -> String {
    match lang.to_ascii_lowercase().as_str() {
        "" | "text" | "txt" | "plaintext" => "Code".into(),
        "sh" | "bash" | "zsh" | "shell" | "console" | "terminal" | "shellsession" => "Shell".into(),
        "ps1" | "powershell" | "pwsh" => "PowerShell".into(),
        "js" | "javascript" => "JavaScript".into(),
        "ts" | "typescript" => "TypeScript".into(),
        "py" | "python" => "Python".into(),
        "rs" | "rust" => "Rust".into(),
        "json" | "jsonc" | "html" | "css" | "sql" | "toml" | "yaml" | "yml" | "xml" => {
            lang.to_ascii_uppercase()
        }
        _ => lang.chars().take(24).collect(),
    }
}

/// Copies `code`, and says so for a moment. `id` names the block in `State::code_copied`.
pub(crate) fn copy_button(id: &str, code: &str, ctx: &MdCtx) -> El {
    let copied = ctx.copied == Some(id);
    let (label, icon, color) = if copied {
        ("Copied", icons::Icon::Check, ctx.accent_or(TEXT))
    } else {
        ("Copy", icons::Icon::Copy, c(TEXT2))
    };
    let (copy, copied_id) = (code_to_copy(code), id.to_string());
    row()
        .key(format!("{id}-copy"))
        .role("button")
        .label(if copied { "Copied" } else { "Copy code" })
        .h(24.0)
        .px(8.0)
        .gap(5.0)
        .center_y()
        .radius(R_INNER)
        .hover_fill(c(BORDER2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |_st: &mut State, tx: &mut Tx| {
            let id = copied_id.clone();
            tx.copy_then(copy.clone(), move |st: &mut State, res, tx: &mut Tx| {
                if res.is_ok() {
                    st.code_copied = Some((id, st.clock_t));
                    st.code_copied_gen = st.code_copied_gen.wrapping_add(1);
                    tx.wake_after(std::time::Duration::from_secs_f64(COPIED_FOR));
                }
            });
        })
        .child(icons::icon("copy-icon", icon, 13.0, color))
        .child(text(label).font(body(12.0, 500.0)).color(color))
}

/// A code block: its language, a copy button, and one text per visual row (see
/// [`code_line_chunks`]), so a long line wraps inside the box instead of running past it.
/// `key` is the box's element key, `id` the block's name in `State::code_copied`.
pub(crate) fn code_block(
    key: &str,
    id: &str,
    lang: &str,
    code: &str,
    ctx: &MdCtx,
    fade: bool,
) -> El {
    let mut lines = col()
        .key(format!("{key}-body"))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(0.0);
    let mut n = 0usize;
    for line in code_line_chunks(code) {
        for (part, chunk) in line.into_iter().enumerate() {
            let wrapped = if part > 0 { "+" } else { "" };
            let line = ctx.select(
                text(chunk)
                    .key(format!("{key}-chunk{n}{wrapped}"))
                    .font(body(12.5, 400.0).mono())
                    .color(c(TEXT2))
                    .w_full(),
            );
            lines = lines.child(if fade { fade_in(line) } else { line });
            n += 1;
        }
    }
    col()
        .key(key.to_string())
        .w_full()
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .radius(R_CARD)
        .gap(0.0)
        .child(
            row()
                .key(format!("{key}-head"))
                .w_full()
                .h(32.0)
                .pl(12.0)
                .pr(6.0)
                .gap(8.0)
                .center_y()
                .child(
                    text(lang_label(lang))
                        .font(body(12.0, 500.0))
                        .color(c(TEXT3))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(copy_button(id, code, ctx)),
        )
        .child(
            el().key(format!("{key}-div"))
                .w_full()
                .h(1.0)
                .fill(c(BORDER)),
        )
        .child(lines)
}

/// Render a reply that is still arriving, with the same elements and keys as the finished one so
/// nothing moves when it completes. Blocks well behind the growing end are memoized on `version`
/// (everything in `ctx`); the last two are rebuilt, and their new words fade in.
pub(crate) fn render_live(
    live: &LiveReply,
    ctx: &MdCtx,
    version: (u64, u64, u64),
    caret: El,
) -> El {
    let settled = live.settled.blocks.len();
    let total = settled + live.tail.blocks.len();
    let mut out = md_column();
    let blocks = (live.settled.blocks.iter().map(|b| (&live.settled, b)))
        .chain(live.tail.blocks.iter().map(|b| (&live.tail, b)));
    let mut caret = Some(caret);
    for (idx, (parsed, block)) in blocks.enumerate() {
        out = out.child(if idx < settled && idx + 2 < total {
            memo(
                pane::key(format!("{}/md{idx}", ctx.key_prefix)),
                version,
                || {
                    // Wrapped: a memo replaces its root's key.
                    col()
                        .w_full()
                        .child(render_block(parsed, idx, block, ctx, None))
                },
            )
        } else {
            let caret = if idx + 1 == total { caret.take() } else { None };
            let growing = Some(Growing { caret });
            render_block(parsed, idx, block, ctx, growing)
        });
    }
    match caret {
        Some(caret) => out.child(caret),
        None => out,
    }
}

/// A block of a reply that is still arriving.
struct Growing {
    /// Drawn after the last word; only in the last block.
    caret: Option<El>,
}

fn render_block(
    parsed: &ParsedMd,
    idx: usize,
    block: &Block,
    ctx: &MdCtx,
    growing: Option<Growing>,
) -> El {
    let key_prefix = ctx.key_prefix;
    let fade = growing.is_some();
    let mut caret = growing.and_then(|g| g.caret);
    let block_el = {
        match block {
            Block::Heading(level, text) => {
                let size =
                    HEADING_SIZES[((*level).max(1) as usize - 1).min(HEADING_SIZES.len() - 1)];
                render_inline_spans(
                    parsed.spans_for(text),
                    c(TEXT),
                    body(size, 600.0),
                    ctx,
                    &format!("{key_prefix}-mention-{idx}"),
                    fade,
                )
                .children(caret.take())
                .key(format!("md-h{idx}"))
                .mt(4.0)
            }
            Block::Para(text) => render_inline_spans(
                parsed.spans_for(text),
                c(TEXT),
                body(15.0, 400.0),
                ctx,
                &format!("{key_prefix}-mention-{idx}"),
                fade,
            )
            .children(caret.take())
            .key(format!("md-p{idx}")),
            Block::Code(lang, code) => code_block(
                &format!("md-code{idx}"),
                &format!("{key_prefix}/code{idx}"),
                lang,
                code,
                ctx,
                fade,
            ),
            Block::Qr(content) => {
                match qr::view(&format!("{key_prefix}-qr{idx}"), content, 240.0) {
                    Some(code) => col()
                        .key(format!("md-qr{idx}"))
                        .w_full()
                        .py(8.0)
                        .gap(8.0)
                        .items_center()
                        .child(code)
                        .child(
                            render_inline_spans(
                                &parse_spans(content),
                                c(TEXT3),
                                body(13.0, 400.0),
                                ctx,
                                &format!("{key_prefix}-mention-{idx}"),
                                false,
                            )
                            .justify_center(),
                        ),
                    None => text("This is too long for a QR code.")
                        .key(format!("md-qr{idx}"))
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3)),
                }
            }
            Block::List(items) => {
                let mut list = col().key(format!("md-list{idx}")).w_full().gap(4.0);
                for (j, item) in items.iter().enumerate() {
                    let mut row_el = row().key(format!("md-li{idx}-{j}")).w_full().gap(8.0);
                    if item.indent > 0 {
                        // 16pt per nesting level, inside the row's own
                        // full width (padding, not margin, so the row's
                        // right edge stays put).
                        row_el = row_el.pl(f32::from(item.indent) * 16.0);
                    }
                    row_el = match &item.marker {
                        // Ordered items keep their `1.` marker as text
                        // (content-sized, so it can never paint wider
                        // than its slot).
                        Some(marker) => row_el.child(
                            text(marker.clone())
                                .key("md-marker")
                                .font(body(15.0, 400.0))
                                .color(ctx.accent_or(TEXT2))
                                .shrink(),
                        ),
                        None => row_el.child(
                            el().key("md-dot")
                                .size(5.0, 5.0)
                                .radius(2.5)
                                .fill(ctx.accent_or(MENTION))
                                .mt(6.0),
                        ),
                    };
                    list = list.child(
                        row_el.child(
                            render_inline_spans(
                                parsed.spans_for(&item.text),
                                c(TEXT),
                                body(15.0, 400.0),
                                ctx,
                                &format!("{key_prefix}-mention-{idx}-{j}"),
                                fade,
                            )
                            .children(if j + 1 == items.len() {
                                caret.take()
                            } else {
                                None
                            }),
                        ),
                    );
                }
                list
            }
            Block::Quote(text) => row()
                .key(format!("md-quote{idx}"))
                .w_full()
                .gap(10.0)
                .child(
                    el().key("md-qbar")
                        .w(2.0)
                        .h_full()
                        .fill(ctx.accent_or(MENTION)),
                )
                .child(
                    render_inline_spans(
                        parsed.spans_for(text),
                        c(TEXT2),
                        body(15.0, 400.0),
                        ctx,
                        &format!("{key_prefix}-mention-{idx}"),
                        fade,
                    )
                    .children(caret.take()),
                ),
            Block::Rule => el()
                .key(format!("md-rule{idx}"))
                .w_full()
                .h(1.0)
                .fill(c(BORDER2))
                .mt(2.0)
                .mb(2.0),
            Block::Table(table) => {
                let render_cell = |key: String,
                                   cell_text: &str,
                                   align: TableAlign,
                                   color: Color,
                                   style: TextStyle,
                                   mention_prefix: String| {
                    let mut inline = render_inline_spans(
                        parsed.spans_for(cell_text),
                        color,
                        style,
                        ctx,
                        &mention_prefix,
                        fade,
                    );
                    inline = match align {
                        TableAlign::Left => inline,
                        TableAlign::Center => inline.justify_center(),
                        TableAlign::Right => inline.justify_end(),
                    };
                    col()
                        .key(key)
                        .grow(1.0)
                        .flex_basis(0.0)
                        .shrink()
                        .min_w(0.0)
                        .child(inline)
                };

                let mut head = row()
                    .key(format!("md-table{idx}-head"))
                    .w_full()
                    .fill(c("#181818"))
                    .px(10.0)
                    .py(8.0)
                    .gap(8.0);
                for (c_idx, h_cell) in table.headers.iter().enumerate() {
                    let align = table
                        .alignments
                        .get(c_idx)
                        .copied()
                        .unwrap_or(TableAlign::Left);
                    head = head.child(render_cell(
                        format!("md-table{idx}-h{c_idx}"),
                        h_cell,
                        align,
                        c(TEXT),
                        body(13.5, 600.0),
                        format!("{key_prefix}-mention-{idx}-h{c_idx}"),
                    ));
                }

                let mut table_box = col()
                    .key(format!("md-table{idx}"))
                    .w_full()
                    .fill(c("#101010"))
                    .border(1.0, c(BORDER2))
                    .radius(R_CARD)
                    .gap(0.0)
                    .child(head)
                    .child(
                        el().key(format!("md-table{idx}-hdiv"))
                            .w_full()
                            .h(1.0)
                            .fill(c(BORDER2)),
                    );

                for (r_idx, row_cells) in table.rows.iter().enumerate() {
                    if r_idx > 0 {
                        table_box = table_box.child(
                            el().key(format!("md-table{idx}-div{r_idx}"))
                                .w_full()
                                .h(1.0)
                                .fill(c(BORDER)),
                        );
                    }
                    let mut r_el = row()
                        .key(format!("md-table{idx}-r{r_idx}"))
                        .w_full()
                        .px(10.0)
                        .py(7.0)
                        .gap(8.0);
                    for (c_idx, cell) in row_cells.iter().enumerate() {
                        let align = table
                            .alignments
                            .get(c_idx)
                            .copied()
                            .unwrap_or(TableAlign::Left);
                        r_el = r_el.child(render_cell(
                            format!("md-table{idx}-c{r_idx}-{c_idx}"),
                            cell,
                            align,
                            c(TEXT2),
                            body(13.5, 400.0),
                            format!("{key_prefix}-mention-{idx}-r{r_idx}-{c_idx}"),
                        ));
                    }
                    table_box = table_box.child(r_el);
                }
                table_box
            }
        }
    };
    // Code, tables and rules have no line of words to end with the caret.
    match caret {
        Some(caret) => col()
            .key(format!("md-end{idx}"))
            .w_full()
            .child(block_el)
            .child(caret),
        None => block_el,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(spans: &[Span]) -> Vec<&str> {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn blocks_heading_fence_lists_quote_rule_para() {
        let blocks = parse_blocks(
            "# Title\n\n```rust\nlet x = 1;\n```\n\n- one\n- two\n\n1. first\n2. second\n\n> quoted\n> more\n\n---\n\npara line\ncontinued",
        );
        assert_eq!(blocks.len(), 7, "{blocks:?}");
        assert_eq!(blocks[0], Block::Heading(1, "Title".into()));
        assert_eq!(blocks[1], Block::Code("rust".into(), "let x = 1;".into()));
        let bullet = |text: &str| ListItem {
            indent: 0,
            marker: None,
            text: text.into(),
        };
        let ordered = |marker: &str, text: &str| ListItem {
            indent: 0,
            marker: Some(marker.into()),
            text: text.into(),
        };
        assert_eq!(blocks[2], Block::List(vec![bullet("one"), bullet("two")]));
        assert_eq!(
            blocks[3],
            Block::List(vec![ordered("1.", "first"), ordered("2.", "second")])
        );
        assert_eq!(blocks[4], Block::Quote("quoted more".into()));
        assert_eq!(blocks[5], Block::Rule);
        assert_eq!(blocks[6], Block::Para("para line continued".into()));
    }

    #[test]
    fn blocks_empty_and_heading_needs_space() {
        assert_eq!(parse_blocks(""), vec![Block::Para(String::new())]);
        assert_eq!(parse_blocks("#Nope"), vec![Block::Para("#Nope".into())]);
        assert_eq!(
            parse_blocks("### Deep"),
            vec![Block::Heading(3, "Deep".into())]
        );
    }

    #[test]
    fn spans_bold_word_tokens() {
        let spans = parse_spans("**hi** there");
        assert_eq!(texts(&spans), ["hi", " there"]);
        assert!(spans[0].bold && !spans[0].code && !spans[0].italic && spans[0].link.is_none());
        assert!(!spans[1].bold && !spans[1].code && !spans[1].italic && spans[1].link.is_none());

        // A space inside a styled run stays with the word it follows.
        let spans = parse_spans("**hi there** friend");
        assert_eq!(texts(&spans), ["hi ", "there", " friend"]);
        assert!(spans[0].bold && spans[1].bold && !spans[2].bold);
    }

    #[test]
    fn spans_code_keeps_markers_literal_and_italic_toggles() {
        let spans = parse_spans("a `x **y** z` *it* b");
        let joined: String = spans.iter().flat_map(|s| s.text.chars()).collect();
        assert_eq!(joined, "a x **y** z it b");
        let code_texts: Vec<&str> = spans
            .iter()
            .filter(|s| s.code)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(code_texts, ["x ", "**y** ", "z"]);
        let italic = spans.iter().find(|s| s.italic).expect("italic span");
        assert_eq!(italic.text, "it");
        assert!(!italic.bold && !italic.code);
    }

    #[test]
    fn spans_link_label_only() {
        let spans = parse_spans("see [wot docs](https://example.com) now");
        let link_texts: Vec<&str> = spans
            .iter()
            .filter(|s| s.link.is_some())
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(link_texts, ["wot ", "docs"]);
        assert!(spans.iter().all(|s| !s.text.contains("https")));
        assert!(spans.iter().all(|s| !s.text.contains('[')));
        assert_eq!(texts(&spans), ["see ", "wot ", "docs", " now"]);
    }

    #[test]
    fn spans_keep_where_links_go() {
        let links = |t: &str| -> Vec<(String, String)> {
            parse_spans(t)
                .into_iter()
                .filter_map(|s| Some((s.text, s.link?.to_string())))
                .collect()
        };
        let one = |a: &str, b: &str| vec![(a.to_string(), b.to_string())];
        assert_eq!(
            links("[Docs](https://x.io/a_(b))"),
            one("Docs", "https://x.io/a_(b)")
        );
        assert_eq!(links("[a](https://x.io \"T\")"), one("a", "https://x.io"));
        assert_eq!(links("[a](file:///etc/passwd)"), one("a", ""));
        assert_eq!(
            links("see (https://x.io/a)."),
            one("https://x.io/a", "https://x.io/a")
        );
        assert_eq!(
            links("run `http://x.io` now"),
            one("http://x.io", "http://x.io")
        );
        assert!(links("https:// and nothttp://x.io").is_empty());
        let text: String = parse_spans("go https://x.io/a, ok")
            .iter()
            .map(|s| &*s.text)
            .collect();
        assert_eq!(text, "go https://x.io/a, ok");
    }

    #[test]
    fn a_qr_fence_is_its_own_block() {
        assert_eq!(
            parse_blocks("```qr\nhttps://x.io\n```"),
            vec![Block::Qr("https://x.io".into())]
        );
        assert_eq!(
            parse_blocks("```sh\nqr\n```"),
            vec![Block::Code("sh".into(), "qr".into())]
        );
        assert_eq!(
            parse_blocks("```qr\n```"),
            vec![Block::Code("qr".into(), String::new())]
        );
    }

    #[test]
    fn chunk_span_text_splits_long_tokens_losslessly() {
        assert_eq!(chunk_span_text("short"), vec!["short".to_string()]);
        let long = "https://bare.example.com/a/very/long/unbroken/token";
        let chunks = chunk_span_text(long);
        assert!(chunks.len() > 1, "{chunks:?}");
        assert!(chunks.iter().all(|c| c.chars().count() <= 28), "{chunks:?}");
        assert_eq!(chunks.concat(), long, "chunking preserves every char");
        // A leading-space span (word after a marker) keeps its space.
        let joined = chunk_span_text(" word").concat();
        assert_eq!(joined, " word");
    }

    #[test]
    fn blocks_nested_and_ordered_list_items_keep_indent_and_marker() {
        let blocks = parse_blocks(
            "- top\n  - second\n    - third\n\t- tabbed\n1. first\n12. twelfth\n- back",
        );
        assert_eq!(blocks.len(), 1, "{blocks:?}");
        let Block::List(items) = &blocks[0] else {
            panic!("expected list: {blocks:?}")
        };
        let summary: Vec<(u8, Option<&str>, &str)> = items
            .iter()
            .map(|i| (i.indent, i.marker.as_deref(), i.text.as_str()))
            .collect();
        assert_eq!(
            summary,
            [
                (0, None, "top"),
                (1, None, "second"),
                (2, None, "third"),
                (1, None, "tabbed"), // one tab counts as one level (2 cols)
                (0, Some("1."), "first"),
                (0, Some("12."), "twelfth"),
                (0, None, "back"),
            ]
        );
    }

    #[test]
    fn code_line_chunks_wrap_long_lines_losslessly() {
        // The probe line: 315 chars, previously shaped to 2434pt in a
        // 616pt box and painted past the window edge.
        let long = format!(
            "DEPLOY_PATH=/very/long/{} ./deploy.sh --region eu-west-1 --confirm-production",
            "segment/".repeat(30)
        );
        assert_eq!(long.chars().count(), 315);
        let indented = format!("    {}", "x".repeat(80));
        let code = format!("{long}\n\n{indented}\nshort");
        let lines = code_line_chunks(&code);
        // 315 chars -> 5 rows of <=64; blank line -> the " " placeholder;
        // indented 84 chars -> 2 rows (leading spaces ride chunk 0);
        // short line -> 1 row.
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert_eq!(
            lines[0].len(),
            long.chars().count().div_ceil(CODE_CHUNK_CHARS)
        );
        assert_eq!(lines[1], vec![" ".to_string()]);
        assert_eq!(lines[2].len(), 2);
        assert!(lines[2][0].starts_with("    "), "{lines:?}");
        assert_eq!(lines[3], vec!["short".to_string()]);
        for (line, chunks) in code.lines().zip(&lines) {
            assert!(
                chunks.iter().all(|c| c.chars().count() <= CODE_CHUNK_CHARS),
                "{chunks:?}"
            );
            if line.is_empty() {
                assert_eq!(chunks.concat(), " ", "blank line placeholder");
            } else {
                assert_eq!(chunks.concat(), line, "chunking preserves every char");
            }
        }
        // Short / empty code keeps the old single-row behaviour.
        assert_eq!(
            code_line_chunks("let x = 1;"),
            vec![vec!["let x = 1;".to_string()]]
        );
        assert_eq!(code_line_chunks(""), vec![vec![" ".to_string()]]);
        // Char-boundary safe on multi-byte text (counted in chars, not bytes).
        let uni = "é".repeat(80);
        let chunks = code_line_chunks(&uni);
        assert_eq!(chunks[0].len(), 2);
        assert_eq!(chunks[0].concat(), uni);
    }

    #[test]
    fn md_key_same_text_hits_mutated_text_misses() {
        let a = md_key("msg/t1", "**hi** there");
        assert_eq!(a, md_key("msg/t1", "**hi** there"));
        assert_ne!(a, md_key("msg/t1", "**hi** there!"));
        // Same length, different bytes: the hash distinguishes them.
        assert_ne!(md_key("msg/t1", "aaaa"), md_key("msg/t1", "aaab"));
        assert_ne!(a, md_key("msg/t2", "**hi** there"));
    }

    #[test]
    fn parsed_md_reuses_block_and_span_parse() {
        let src = "# T\n\n**hi** there\n\n- one @x\n- two";
        let p = ParsedMd::parse(src);
        assert_eq!(p.blocks, parse_blocks(src));
        assert_eq!(
            p.spans_for("**hi** there"),
            parse_spans("**hi** there").as_slice()
        );
        assert_eq!(p.spans_for("one @x"), parse_spans("one @x").as_slice());
        assert!(p.spans_for("absent").is_empty());
    }

    #[test]
    fn spans_unclosed_markers_flush() {
        let spans = parse_spans("**bold `code");
        let last = spans.last().expect("last span");
        assert!(last.bold && last.code, "{spans:?}");

        let spans = parse_spans("*just italic");
        assert_eq!(texts(&spans), ["just ", "italic"]);
        assert!(spans.iter().all(|s| s.italic));
    }

    #[test]
    fn blocks_gfm_table_with_alignments_and_inline_pipes() {
        let src = "\
Intro line
| Name | Role | Score |
| :--- | :---: | ---: |
| **Alice** | `a | b` | 10 |
| Bob | Escaped \\| pipe | 20 |
";
        let blocks = parse_blocks(src);
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        assert_eq!(blocks[0], Block::Para("Intro line".into()));
        let Block::Table(t) = &blocks[1] else {
            panic!("expected table: {blocks:?}");
        };
        assert_eq!(t.headers, ["Name", "Role", "Score"]);
        assert_eq!(
            t.alignments,
            [TableAlign::Left, TableAlign::Center, TableAlign::Right]
        );
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0], ["**Alice**", "`a | b`", "10"]);
        assert_eq!(t.rows[1], ["Bob", "Escaped | pipe", "20"]);

        let parsed = ParsedMd::parse(src);
        assert!(!parsed.spans_for("**Alice**").is_empty());
        assert!(!parsed.spans_for("Name").is_empty());
    }

    #[test]
    fn table_row_normalizes_missing_and_extra_cells() {
        let src = "A | B\n--- | ---\n| only-one\n| 1 | 2 | 3 |";
        let blocks = parse_blocks(src);
        assert_eq!(blocks.len(), 1);
        let Block::Table(t) = &blocks[0] else {
            panic!("expected table");
        };
        assert_eq!(t.rows[0], ["only-one", ""]);
        assert_eq!(t.rows[1], ["1", "2"]);
    }

    #[test]
    fn a_line_that_is_only_a_code_span_is_a_code_block() {
        let code = |s: &str| Block::Code(String::new(), s.into());
        assert_eq!(
            parse_blocks("Run:\n\n`npm install`\n\nthen `npm start` it."),
            [
                Block::Para("Run:".into()),
                code("npm install"),
                Block::Para("then `npm start` it.".into()),
            ]
        );
        assert_eq!(parse_blocks("`a b`\n`c`"), [code("a b\nc")]);
        // Fences opened and closed on one line do not swallow the rest of the message.
        assert_eq!(
            parse_blocks("```npm i```\n\nDone"),
            [code("npm i"), Block::Para("Done".into())]
        );
        for prose in ["`a` and `b`", "``", "`", "`open"] {
            assert!(matches!(parse_blocks(prose)[0], Block::Para(_)), "{prose}");
        }
    }

    #[test]
    fn the_copy_button_takes_the_command_not_the_prompt() {
        assert_eq!(code_to_copy("$ make\n\n$ make test"), "make\n\nmake test");
        assert_eq!(
            code_to_copy("$ make\nok"),
            "$ make\nok",
            "output is kept as is"
        );
        assert_eq!(code_to_copy("let x = 1;"), "let x = 1;");
        assert_eq!(lang_label("bash"), "Shell");
        assert_eq!(lang_label(""), "Code");
    }

    #[test]
    fn a_selection_copies_as_it_reads() {
        let words = [
            ("md-p0/1", "Hello "),
            ("md-p0/msg-mention-0-1/2", "Ada"),
            ("md-p0/3", " there "),
            ("m%2Fmd1/md-list1/md-li1-0/md-inline/0", "one"),
            ("m%2Fmd1/md-list1/md-li1-1/md-inline/0", "two"),
            ("md-code2/md-code2-body/md-code2-chunk0", "long "),
            ("md-code2/md-code2-body/md-code2-chunk1+", "line"),
            ("md-code2/md-code2-body/md-code2-chunk2", " "),
            ("md-code2/md-code2-body/md-code2-chunk3", "  end"),
            ("md-table3/md-table3-head/md-table3-h0/md-inline/0", "a"),
            ("md-table3/md-table3-head/md-table3-h1/md-inline/0", "b"),
            ("md-table3/md-table3-r0/md-table3-c0-0/md-inline/0", "1"),
        ];
        assert_eq!(
            join_selected(words.into_iter()),
            "Hello Ada there\n\none\ntwo\n\nlong line\n\n  end\n\na\tb\n1"
        );
    }
}
