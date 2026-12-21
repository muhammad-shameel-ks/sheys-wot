//! Markdown-lite for assistant bubbles and skill/memory body text.
//!
//! A small, hand-rolled dialect (no external parser):
//!
//! - Blocks: ATX headings, fenced code, `-`/`*`/`1.` lists, `>` quotes,
//!   `---`/`***` rules and blank-line separated paragraphs.
//! - Inline: `**bold**`, `*italic*`, `` `code` `` and `[label](url)`
//!   (the URL is dropped; the label renders as a mention-coloured link span).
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

use crate::{BORDER, BORDER2, Bot, MENTION, TEXT, TEXT2, body, c};
use rune::{Color, El, TextStyle, col, el, row, text};
use std::collections::HashMap;

/// Colour for inline code spans.
const CODE_COLOR: &str = "#7ee0c3";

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
    Code(String),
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
    pub(crate) link: bool,
}

fn is_fence(line: &str) -> bool {
    line.trim_start().starts_with("```")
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
            blocks.push(Block::Code(code));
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
        blocks.push(Block::Para(parts.join(" ")));
    }
    if blocks.is_empty() {
        vec![Block::Para(String::new())]
    } else {
        blocks
    }
}

fn flush_span(
    spans: &mut Vec<Span>,
    buf: &mut String,
    bold: bool,
    code: bool,
    italic: bool,
    link: bool,
) {
    if !buf.is_empty() {
        spans.push(Span {
            text: std::mem::take(buf),
            bold,
            code,
            italic,
            link,
        });
    }
}

/// If `chars[start..]` is `[label](url)`, return the label and the index just
/// past the closing `)`.
fn parse_link(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut j = start + 1;
    while j < chars.len() && chars[j] != ']' {
        j += 1;
    }
    if j >= chars.len() || j + 1 >= chars.len() || chars[j + 1] != '(' {
        return None;
    }
    let mut k = j + 2;
    while k < chars.len() && chars[k] != ')' {
        k += 1;
    }
    if k >= chars.len() {
        return None;
    }
    Some((chars[start + 1..j].iter().collect(), k + 1))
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
                if let Some((label, end)) = parse_link(&chars, i) {
                    flush_span(&mut spans, &mut buf, bold, code, italic, false);
                    for mut span in parse_spans(&label) {
                        span.link = true;
                        spans.push(span);
                    }
                    i = end;
                    continue;
                }
                // Not a link: `[` is literal text.
            } else if ch == '`' {
                flush_span(&mut spans, &mut buf, bold, code, italic, false);
                code = !code;
                i += 1;
                continue;
            } else if ch == '*' {
                flush_span(&mut spans, &mut buf, bold, code, italic, false);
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
            flush_span(&mut spans, &mut buf, bold, code, italic, false);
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
                flush_span(&mut spans, &mut buf, bold, code, italic, false);
            }
            i += 1;
            continue;
        }
        buf.push(ch);
        i += 1;
    }
    flush_span(&mut spans, &mut buf, bold, code, italic, false);
    spans
}

/// Style + colour for one span, derived from the caller's base style/colour.
fn span_style(span: &Span, base_color: Color, style: TextStyle) -> (TextStyle, Color) {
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
        colr = c(CODE_COLOR);
    }
    if span.link {
        colr = c(MENTION);
    }
    // @mentions: plain word spans only (the pre-existing rich_text rule).
    let trimmed = span.text.trim();
    let is_mention = !span.bold
        && !span.code
        && !span.italic
        && !span.link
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
/// ~7.7pt (probe: a 315-char line shaped to 2434pt), so 72 chars ≈ 556pt
/// — inside the 567pt inner width of the narrowest (900px window) code
/// box and the 616pt inner width at 1280px.
pub(crate) const CODE_CHUNK_CHARS: usize = 72;

#[allow(dead_code)] // kept for non-chat surfaces; chat uses the cached path
pub fn render_inline(source: &str, base_color: Color, style: TextStyle) -> El {
    render_inline_spans(
        &parse_spans(source),
        base_color,
        style,
        None,
        "md-mention-0",
    )
}

fn render_inline_spans(
    spans: &[Span],
    base_color: Color,
    style: TextStyle,
    bots: Option<&[Bot]>,
    chip_prefix: &str,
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
        let (st, colr) = span_style(span, base_color, style);
        // Mention chips (chat bodies only, when a roster is supplied):
        // a plain (unbolded, non-code/italic/link) @word span becomes
        // the same avatar chip wrap_text used to require its own path
        // for — leading/trailing spaces and trailing punctuation stay
        // as plain text elements around the chip.
        if let Some(bots) = bots
            && !span.bold
            && !span.code
            && !span.italic
            && !span.link
        {
            let trimmed = span.text.trim();
            if trimmed.len() > 1 {
                if let Some((mention, suffix)) = crate::split_mention_word(trimmed) {
                    if span.text.starts_with(' ') {
                        out = out.child(text(" ".to_string()).font(st).color(base_color).shrink());
                    }
                    out = out.child(crate::mention_chip(
                        format!("{chip_prefix}-{si}"),
                        bots,
                        &mention,
                    ));
                    if !suffix.is_empty() {
                        out = out.child(text(suffix).font(st).color(base_color).shrink());
                    }
                    if span.text.ends_with(' ') {
                        out = out.child(text(" ".to_string()).font(st).color(base_color).shrink());
                    }
                    continue;
                }
            }
        }
        for piece in chunk_span_text(&span.text) {
            out = out.child(text(piece).font(st).color(colr).shrink());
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
#[derive(Debug)]
pub(crate) struct ParsedMd {
    blocks: Vec<Block>,
    spans: HashMap<String, Vec<Span>>,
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
                Block::Code(_) | Block::Rule => {}
            }
        }
        Self { blocks, spans }
    }

    fn spans_for(&self, text: &str) -> &[Span] {
        self.spans.get(text).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

#[allow(dead_code)] // kept for non-chat surfaces; chat uses the cached path
pub fn render_markdown(source: &str) -> El {
    render_markdown_parsed(&ParsedMd::parse(source), None, "md")
}

/// Render parsed blocks. `bots` enables @mention chips in chat bodies
/// (assistant rows pass the roster; other surfaces pass `None` and
/// mentions stay coloured text). `key_prefix` namespaces chip keys
/// per message (the assistant item key) so chips stay unique.
pub(crate) fn render_markdown_parsed(
    parsed: &ParsedMd,
    bots: Option<&[Bot]>,
    key_prefix: &str,
) -> El {
    let mut out = col().key("md").w_full().gap(8.0);
    for (idx, block) in parsed.blocks.iter().enumerate() {
        let el_block = match block {
            Block::Heading(level, text) => {
                let size =
                    HEADING_SIZES[((*level).max(1) as usize - 1).min(HEADING_SIZES.len() - 1)];
                render_inline_spans(
                    parsed.spans_for(text),
                    c(TEXT),
                    body(size, 600.0),
                    bots,
                    &format!("{key_prefix}-mention-{idx}"),
                )
                .key(format!("md-h{idx}"))
                .mt(4.0)
            }
            Block::Para(text) => render_inline_spans(
                parsed.spans_for(text),
                c(TEXT),
                body(15.0, 400.0),
                bots,
                &format!("{key_prefix}-mention-{idx}"),
            )
            .key(format!("md-p{idx}")),
            Block::Code(code) => {
                // One text per visual row (see `code_line_chunks`): a
                // long line wraps mid-line inside the box instead of
                // shaping to a single line wider than the window.
                let mut code_box = col()
                    .key(format!("md-code{idx}"))
                    .w_full()
                    .fill(c("#101010"))
                    .border(1.0, c(BORDER2))
                    .radius(12.0)
                    .px(12.0)
                    .py(10.0)
                    .gap(0.0);
                let mut n = 0usize;
                for line in code_line_chunks(code) {
                    for chunk in line {
                        code_box = code_box.child(
                            text(chunk)
                                .key(format!("md-code{idx}-chunk{n}"))
                                .font(body(12.5, 400.0).mono())
                                .color(c(TEXT2))
                                .w_full(),
                        );
                        n += 1;
                    }
                }
                code_box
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
                                .color(c(TEXT2))
                                .shrink(),
                        ),
                        None => row_el.child(
                            el().key("md-dot")
                                .size(5.0, 5.0)
                                .radius(2.5)
                                .fill(c(MENTION))
                                .mt(6.0),
                        ),
                    };
                    list = list.child(row_el.child(render_inline_spans(
                        parsed.spans_for(&item.text),
                        c(TEXT),
                        body(15.0, 400.0),
                        bots,
                        &format!("{key_prefix}-mention-{idx}-{j}"),
                    )));
                }
                list
            }
            Block::Quote(text) => row()
                .key(format!("md-quote{idx}"))
                .w_full()
                .gap(10.0)
                .child(el().key("md-qbar").w(2.0).h_full().fill(c(MENTION)))
                .child(render_inline_spans(
                    parsed.spans_for(text),
                    c(TEXT2),
                    body(15.0, 400.0),
                    bots,
                    &format!("{key_prefix}-mention-{idx}"),
                )),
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
                        bots,
                        &mention_prefix,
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
                    .radius(12.0)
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
        };
        out = out.child(el_block);
    }
    out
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
        assert_eq!(blocks[1], Block::Code("let x = 1;".into()));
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
        assert!(spans[0].bold && !spans[0].code && !spans[0].italic && !spans[0].link);
        assert!(!spans[1].bold && !spans[1].code && !spans[1].italic && !spans[1].link);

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
            .filter(|s| s.link)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(link_texts, ["wot ", "docs"]);
        assert!(spans.iter().all(|s| !s.text.contains("https")));
        assert!(spans.iter().all(|s| !s.text.contains('[')));
        assert_eq!(texts(&spans), ["see ", "wot ", "docs", " now"]);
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
        // 315 chars -> 5 rows of <=72; blank line -> the " " placeholder;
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
}
