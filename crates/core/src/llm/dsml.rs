//! Stream filter and parser for DeepSeek DSML tool-call markup.
//!
//! Some OpenAI-compatible inference servers (e.g. DeepSeek models on OpenCode Go)
//! occasionally fail to parse DSML tool calls server-side and stream them raw
//! inside `delta.content`, e.g.:
//!
//! ```text
//! < | DSML | calls>
//!   < | DSML | invoke name="wots">
//!     < | DSML | parameter name="action" string="true">list</ | DSML | parameter>
//!   </ | DSML | invoke>
//! </ | DSML | calls>
//! ```
//!
//! [`DsmlStreamFilter`] buffers potential DSML opening prefixes during
//! streaming so raw markup is never flushed as `AssistantTextDelta`, parses
//! completed DSML blocks into [`LlmEvent::ToolCallDelta`]s, and passes all
//! ordinary text (including `<` in math/HTML/markdown) through untouched.

use serde_json::{Map, Value};

use super::LlmEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Calls,
    FunctionCalls,
    Invoke,
}

impl BlockKind {
    fn tag_name(self) -> &'static str {
        match self {
            BlockKind::Calls => "calls",
            BlockKind::FunctionCalls => "function_calls",
            BlockKind::Invoke => "invoke",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    MaybeOpen,
    InBlock(BlockKind),
}

/// Stateful stream filter that extracts DSML tool calls from `LlmEvent::TextDelta`.
pub struct DsmlStreamFilter {
    mode: Mode,
    buf: String,
    next_tool_index: u32,
}

impl Default for DsmlStreamFilter {
    fn default() -> Self {
        Self {
            mode: Mode::Normal,
            buf: String::new(),
            next_tool_index: 0,
        }
    }
}

impl DsmlStreamFilter {
    /// Record a native `ToolCallDelta` index so synthesized DSML tool calls
    /// never collide with native ones.
    pub fn observe_tool_index(&mut self, index: u32) {
        if index >= self.next_tool_index {
            self.next_tool_index = index.saturating_add(1);
        }
    }

    /// Feed a `TextDelta` chunk and return zero or more `TextDelta` /
    /// `ToolCallDelta` events.
    pub fn push_text(&mut self, chunk: &str) -> Vec<LlmEvent> {
        let mut out = Vec::new();
        self.process_str(chunk, &mut out);
        out
    }

    /// Flush any buffered text or truncated DSML block at end-of-stream.
    pub fn finish(&mut self) -> Vec<LlmEvent> {
        let mut out = Vec::new();
        let buf = std::mem::take(&mut self.buf);
        match self.mode {
            Mode::Normal => {
                if !buf.is_empty() {
                    out.push(LlmEvent::TextDelta(buf));
                }
            }
            Mode::MaybeOpen => {
                if !buf.is_empty() {
                    out.push(LlmEvent::TextDelta(buf));
                }
            }
            Mode::InBlock(_) => {
                // Stream ended before closing tag: salvage any complete <invoke>s
                // and drop the raw DSML markup rather than leaking it to the user.
                self.emit_parsed_invokes(&buf, &mut out);
            }
        }
        self.mode = Mode::Normal;
        out
    }

    fn process_str(&mut self, input: &str, out: &mut Vec<LlmEvent>) {
        if input.is_empty() && self.buf.is_empty() {
            return;
        }
        let mut work = if self.buf.is_empty() {
            input.to_string()
        } else {
            let mut combined = std::mem::take(&mut self.buf);
            combined.push_str(input);
            combined
        };

        loop {
            match self.mode {
                Mode::Normal => {
                    if let Some(pos) = work.find('<') {
                        if pos > 0 {
                            out.push(LlmEvent::TextDelta(work[..pos].to_string()));
                        }
                        work = work[pos..].to_string();
                        self.mode = Mode::MaybeOpen;
                    } else {
                        if !work.is_empty() {
                            out.push(LlmEvent::TextDelta(work));
                        }
                        break;
                    }
                }
                Mode::MaybeOpen => {
                    match match_dsml_open_prefix(&work) {
                        OpenMatch::Complete(kind) => {
                            self.mode = Mode::InBlock(kind);
                        }
                        OpenMatch::Partial => {
                            if work.len() > 96 {
                                // Pathological whitespace; not a DSML tag.
                                out.push(LlmEvent::TextDelta(work[..1].to_string()));
                                work = work[1..].to_string();
                                self.mode = Mode::Normal;
                            } else {
                                self.buf = work;
                                break;
                            }
                        }
                        OpenMatch::NoMatch => {
                            // Emit the leading '<' as plain text and continue scanning
                            // the remainder in case another '<' starts a DSML block.
                            out.push(LlmEvent::TextDelta(work[..1].to_string()));
                            work = work[1..].to_string();
                            self.mode = Mode::Normal;
                        }
                    }
                }
                Mode::InBlock(kind) => {
                    if let Some(close_end) = find_dsml_close(&work, kind.tag_name()) {
                        let block = &work[..close_end];
                        self.emit_parsed_invokes(block, out);
                        work = work[close_end..].to_string();
                        self.mode = Mode::Normal;
                        if work.is_empty() {
                            break;
                        }
                    } else {
                        self.buf = work;
                        break;
                    }
                }
            }
        }
    }

    fn emit_parsed_invokes(&mut self, block: &str, out: &mut Vec<LlmEvent>) {
        for call in parse_dsml_invokes(block) {
            let idx = self.next_tool_index;
            self.next_tool_index = self.next_tool_index.saturating_add(1);
            out.push(LlmEvent::ToolCallDelta {
                index: idx,
                id: Some(format!("dsml_{idx}")),
                name: Some(call.name),
                arguments: Some(call.arguments),
            });
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedDsmlCall {
    name: String,
    arguments: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenMatch {
    Complete(BlockKind),
    Partial,
    NoMatch,
}

fn is_pipe(ch: char) -> bool {
    ch == '|' || ch == '｜'
}

/// Skip ASCII spaces/tabs/newlines, returning `(new_idx, hit_end)`.
fn skip_ws(s: &str, mut i: usize) -> usize {
    while let Some(ch) = s[i..].chars().next() {
        if ch.is_ascii_whitespace() {
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    i
}

/// Match `s` (starting at `'<'`) against a DSML block opener:
/// `< [ws] [|｜] [ws] DSML [ws] [|｜] [ws] (calls | function_calls | invoke) ... >`
fn match_dsml_open_prefix(s: &str) -> OpenMatch {
    if !s.starts_with('<') {
        return OpenMatch::NoMatch;
    }
    let mut i = 1;
    i = skip_ws(s, i);
    if i >= s.len() {
        return OpenMatch::Partial;
    }
    let Some(ch) = s[i..].chars().next() else {
        return OpenMatch::Partial;
    };
    if !is_pipe(ch) {
        return OpenMatch::NoMatch;
    }
    i += ch.len_utf8();
    i = skip_ws(s, i);
    if i >= s.len() {
        return OpenMatch::Partial;
    }
    // Expect "DSML"
    const MARKER: &str = "DSML";
    let rem = &s[i..];
    if rem.len() < MARKER.len() {
        return if MARKER.starts_with(rem) {
            OpenMatch::Partial
        } else {
            OpenMatch::NoMatch
        };
    }
    if !rem.starts_with(MARKER) {
        return OpenMatch::NoMatch;
    }
    i += MARKER.len();
    i = skip_ws(s, i);
    if i >= s.len() {
        return OpenMatch::Partial;
    }
    let Some(ch) = s[i..].chars().next() else {
        return OpenMatch::Partial;
    };
    if !is_pipe(ch) {
        return OpenMatch::NoMatch;
    }
    i += ch.len_utf8();
    i = skip_ws(s, i);
    if i >= s.len() {
        return OpenMatch::Partial;
    }
    let rem = &s[i..];
    let candidates = [
        ("function_calls", BlockKind::FunctionCalls),
        ("calls", BlockKind::Calls),
        ("invoke", BlockKind::Invoke),
    ];
    for (kw, kind) in candidates {
        if rem.len() < kw.len() {
            if kw.starts_with(rem) {
                return OpenMatch::Partial;
            }
            continue;
        }
        if let Some(after) = rem.strip_prefix(kw) {
            // Must be followed by '>' or whitespace (or end-of-buffer).
            if after.is_empty() {
                return OpenMatch::Partial;
            }
            let next_ch = after.chars().next().unwrap();
            if next_ch == '>' || next_ch.is_ascii_whitespace() {
                // For `calls` / `function_calls`, wait for '>' to complete the opening tag.
                // For `invoke`, wait for '>' as well.
                return if rem.contains('>') {
                    OpenMatch::Complete(kind)
                } else {
                    OpenMatch::Partial
                };
            }
        }
    }
    OpenMatch::NoMatch
}

/// Match a DSML tag prefix at `s` (`s` starts with `"</"` if `closing`, else `"<"`):
/// Returns `Some((tag_name_start_byte, tag_end_byte_exclusive))` if a full `< ... DSML ... tag ... >`
/// is at the start of `s`.
fn parse_dsml_tag_at(s: &str, closing: bool) -> Option<(&str, usize, usize)> {
    let mut i = if closing {
        if !s.starts_with("</") {
            return None;
        }
        2
    } else {
        if !s.starts_with('<') || s.starts_with("</") {
            return None;
        }
        1
    };
    i = skip_ws(s, i);
    let ch = s[i..].chars().next()?;
    if !is_pipe(ch) {
        return None;
    }
    i += ch.len_utf8();
    i = skip_ws(s, i);
    if !s[i..].starts_with("DSML") {
        return None;
    }
    i += 4;
    i = skip_ws(s, i);
    let ch = s[i..].chars().next()?;
    if !is_pipe(ch) {
        return None;
    }
    i += ch.len_utf8();
    i = skip_ws(s, i);
    let name_start = i;
    while let Some(c) = s[i..].chars().next() {
        if c.is_ascii_alphanumeric() || c == '_' {
            i += c.len_utf8();
        } else {
            break;
        }
    }
    if i == name_start {
        return None;
    }
    let tag_name = &s[name_start..i];
    let attrs_start = i;
    // Find closing '>' respecting quoted attribute values.
    let mut quote: Option<char> = None;
    while let Some(c) = s[i..].chars().next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => {
                return Some((tag_name, attrs_start, i + 1));
            }
            None => {}
        }
        i += c.len_utf8();
    }
    None
}

/// Find the end byte offset of `</ ... DSML ... target_tag >` in `s`.
fn find_dsml_close(s: &str, target_tag: &str) -> Option<usize> {
    let mut pos = 0;
    while let Some(rel) = s[pos..].find("</") {
        let idx = pos + rel;
        if let Some((tag, _, end)) = parse_dsml_tag_at(&s[idx..], true)
            && tag == target_tag
        {
            return Some(idx + end);
        }
        pos = idx + 2;
    }
    None
}

/// Find the next opening DSML tag with `target_tag` in `s`, returning
/// `(tag_start, attrs_str, tag_end)`.
fn find_dsml_open<'a>(s: &'a str, target_tag: &str) -> Option<(usize, &'a str, usize)> {
    let mut pos = 0;
    while let Some(rel) = s[pos..].find('<') {
        let idx = pos + rel;
        if let Some((tag, attrs_start, end)) = parse_dsml_tag_at(&s[idx..], false)
            && tag == target_tag
        {
            let attrs = s[idx + attrs_start..idx + end - 1].trim();
            return Some((idx, attrs, idx + end));
        }
        pos = idx + 1;
    }
    None
}

/// Extract an XML-style attribute value (`key="val"` or `key='val'`).
fn extract_attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let mut i = 0;
    while i < attrs.len() {
        i = skip_ws(attrs, i);
        if i >= attrs.len() {
            break;
        }
        let k_start = i;
        while let Some(c) = attrs[i..].chars().next() {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                i += c.len_utf8();
            } else {
                break;
            }
        }
        let found_key = &attrs[k_start..i];
        i = skip_ws(attrs, i);
        if !attrs[i..].starts_with('=') {
            // Advance past unexpected token.
            if let Some(c) = attrs[i..].chars().next() {
                i += c.len_utf8();
            }
            continue;
        }
        i += 1; // '='
        i = skip_ws(attrs, i);
        let Some(q) = attrs[i..].chars().next().filter(|&c| c == '"' || c == '\'') else {
            continue;
        };
        i += q.len_utf8();
        let v_start = i;
        let Some(rel_end) = attrs[v_start..].find(q) else {
            break;
        };
        let val = &attrs[v_start..v_start + rel_end];
        i = v_start + rel_end + q.len_utf8();
        if found_key == key {
            return Some(val);
        }
    }
    None
}

fn parse_dsml_invokes(block: &str) -> Vec<ParsedDsmlCall> {
    let mut calls = Vec::new();
    let mut pos = 0;
    while let Some((rel_start, attrs, rel_body_start)) = find_dsml_open(&block[pos..], "invoke") {
        let body_start = pos + rel_body_start;
        let Some(rel_close_end) = find_dsml_close(&block[body_start..], "invoke") else {
            break;
        };
        let close_end = body_start + rel_close_end;
        // Find where the closing tag itself started so we don't include it in body.
        let body_end = block[body_start..close_end]
            .rfind("</")
            .map(|r| body_start + r)
            .unwrap_or(close_end);
        let body = &block[body_start..body_end];

        if let Some(name) = extract_attr(attrs, "name") {
            let mut args = Map::new();
            let mut p_pos = 0;
            while let Some((_, p_attrs, p_body_rel)) = find_dsml_open(&body[p_pos..], "parameter") {
                let p_body_start = p_pos + p_body_rel;
                let Some(p_close_rel) = find_dsml_close(&body[p_body_start..], "parameter") else {
                    break;
                };
                let p_close_end = p_body_start + p_close_rel;
                let p_body_end = body[p_body_start..p_close_end]
                    .rfind("</")
                    .map(|r| p_body_start + r)
                    .unwrap_or(p_close_end);
                let raw_val = &body[p_body_start..p_body_end];

                if let Some(p_name) = extract_attr(p_attrs, "name") {
                    let force_string = extract_attr(p_attrs, "string") == Some("true");
                    let val = if force_string {
                        Value::String(raw_val.to_string())
                    } else {
                        serde_json::from_str::<Value>(raw_val.trim())
                            .unwrap_or_else(|_| Value::String(raw_val.to_string()))
                    };
                    args.insert(p_name.to_string(), val);
                }
                p_pos = p_close_end;
            }
            calls.push(ParsedDsmlCall {
                name: name.to_string(),
                arguments: Value::Object(args).to_string(),
            });
        }
        let _ = rel_start;
        pos = close_end;
    }
    calls
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ToolCallAssembler;

    #[test]
    fn parses_spaced_dsml_calls_across_tiny_chunks() {
        let stream = concat!(
            "Let me check.< | DSML | calls> ",
            "< | DSML | invoke name=\"sessions\"> ",
            "< | DSML | parameter name=\"action\" string=\"true\">search</ | DSML | parameter> ",
            "< | DSML | parameter name=\"query\" string=\"true\">deleted @default</ | DSML | parameter> ",
            "</ | DSML | invoke> ",
            "< | DSML | invoke name=\"wots\"> ",
            "< | DSML | parameter name=\"action\" string=\"true\">sessions</ | DSML | parameter> ",
            "< | DSML | parameter name=\"limit\" string=\"false\">10</ | DSML | parameter> ",
            "</ | DSML | invoke> </ | DSML | calls>Done."
        );

        let mut filter = DsmlStreamFilter::default();
        let mut events = Vec::new();
        // Feed 3 bytes at a time to stress streaming boundaries.
        let bytes = stream.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let mut end = (i + 3).min(bytes.len());
            while !stream.is_char_boundary(end) {
                end += 1;
            }
            events.extend(filter.push_text(&stream[i..end]));
            i = end;
        }
        events.extend(filter.finish());

        let mut text = String::new();
        let mut asm = ToolCallAssembler::default();
        for ev in &events {
            if let LlmEvent::TextDelta(t) = ev {
                text.push_str(t);
            }
            asm.push(ev);
        }
        assert_eq!(text, "Let me check.Done.");
        let calls = asm.finish();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "sessions");
        let a0: Value = serde_json::from_str(&calls[0].arguments).unwrap();
        assert_eq!(
            a0,
            serde_json::json!({"action": "search", "query": "deleted @default"})
        );
        assert_eq!(calls[1].name, "wots");
        let a1: Value = serde_json::from_str(&calls[1].arguments).unwrap();
        assert_eq!(a1, serde_json::json!({"action": "sessions", "limit": 10}));
    }

    #[test]
    fn parses_fullwidth_function_calls() {
        let input = "<｜DSML｜function_calls><｜DSML｜invoke name=\"bash\"><｜DSML｜parameter name=\"command\" string=\"true\">echo a > b</｜DSML｜parameter></｜DSML｜invoke></｜DSML｜function_calls>";
        let mut filter = DsmlStreamFilter::default();
        let mut events = filter.push_text(input);
        events.extend(filter.finish());
        assert!(
            events.iter().all(|e| !matches!(e, LlmEvent::TextDelta(_))),
            "no text should leak: {events:?}"
        );
        let mut asm = ToolCallAssembler::default();
        for ev in &events {
            asm.push(ev);
        }
        let calls = asm.finish();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "bash");
        let args: Value = serde_json::from_str(&calls[0].arguments).unwrap();
        assert_eq!(args, serde_json::json!({"command": "echo a > b"}));
    }

    #[test]
    fn preserves_normal_angle_brackets_and_partial_tags() {
        let input = "x < 5 and <div>hi</div> and trailing <";
        let mut filter = DsmlStreamFilter::default();
        let mut events = Vec::new();
        for ch in input.chars() {
            let mut buf = [0u8; 4];
            events.extend(filter.push_text(ch.encode_utf8(&mut buf)));
        }
        events.extend(filter.finish());
        let text: String = events
            .into_iter()
            .filter_map(|e| match e {
                LlmEvent::TextDelta(t) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(text, input);
    }

    #[test]
    fn avoids_colliding_with_native_tool_indices() {
        let mut filter = DsmlStreamFilter::default();
        filter.observe_tool_index(0);
        filter.observe_tool_index(2);
        let events = filter.push_text(
            "< | DSML | calls>< | DSML | invoke name=\"wots\">< | DSML | parameter name=\"action\" string=\"true\">list</ | DSML | parameter></ | DSML | invoke></ | DSML | calls>",
        );
        assert_eq!(events.len(), 1);
        match &events[0] {
            LlmEvent::ToolCallDelta { index, name, .. } => {
                assert_eq!(*index, 3);
                assert_eq!(name.as_deref(), Some("wots"));
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
}
