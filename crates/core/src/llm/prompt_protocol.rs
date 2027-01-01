//! Shared prompt-based JSON tool protocol for CLI agents that have no raw
//! chat-completions surface (OpenCode, Oh My Pi). The CLI runs as a pure model:
//! its own tools/permissions are off, and this protocol carries our tool list in
//! the prompt and reads back one JSON object (`reply` + `tool_calls`).

use serde_json::{Value, json};

use super::{ChatMessage, LlmError, LlmEvent, Media, MediaKind, TokenUsage, ToolSpec};

pub(crate) fn system_prompt(messages: &[ChatMessage]) -> String {
    messages
        .iter()
        .filter(|m| m.role == "system")
        .filter_map(|m| m.content.as_deref())
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Render the neutral conversation as plain text. Returns the transcript and
/// the latest user message's images (attached via the CLI's file flag). Only images: the
/// agent CLIs are not known to take video, audio or PDFs this way, so those reach the model
/// by path (the history builder's note says so).
pub(crate) fn format_transcript(messages: &[ChatMessage]) -> (String, Vec<Media>) {
    let mut out = String::new();
    let mut images = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        match msg.role {
            "system" => continue,
            "user" => {
                let is_last_user = !messages[idx + 1..].iter().any(|m| m.role == "user");
                if is_last_user {
                    images = image_media(&msg.media);
                }
                out.push_str("USER:\n");
                if let Some(text) = &msg.content {
                    out.push_str(text);
                }
                for _ in 0..image_media(&msg.media).len() {
                    out.push_str("\n[image attached]");
                }
                out.push_str("\n\n");
            }
            "assistant" => {
                out.push_str("ASSISTANT:\n");
                if let Some(text) = &msg.content {
                    out.push_str(text);
                }
                if let Some(calls) = &msg.tool_calls {
                    for call in calls {
                        out.push_str(&format!(
                            "\n<tool_call name=\"{}\">{}</tool_call>",
                            call.function.name, call.function.arguments
                        ));
                    }
                }
                out.push_str("\n\n");
            }
            "tool" => {
                out.push_str("TOOL RESULT");
                if let Some(id) = &msg.tool_call_id {
                    out.push_str(&format!(" (call {id})"));
                }
                out.push_str(":\n");
                if let Some(text) = &msg.content {
                    out.push_str(text);
                }
                out.push_str("\n\n");
            }
            _ => {}
        }
    }
    (out.trim_end().to_owned(), images)
}

/// The images among `media`.
pub(crate) fn image_media(media: &[Media]) -> Vec<Media> {
    media
        .iter()
        .filter(|m| m.kind() == Some(MediaKind::Image))
        .cloned()
        .collect()
}

/// File extension for an image type (`png` when unknown).
pub(crate) fn image_extension(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        _ => "png",
    }
}

pub(crate) fn agent_prompt(system: &str, tools: &[ToolSpec]) -> String {
    let manifest = tools
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "parameters": t.parameters,
            })
        })
        .collect::<Vec<_>>();
    let manifest = serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "[]".into());
    format!(
        "{system}\n\n# Tool protocol for this harness\n\
You are the model inside sheys-wot. Tools are executed by the harness, never by you.\n\
Reply with ONE JSON object and nothing else:\n\
{{\"reply\":\"user-facing text (may be empty)\",\"tool_calls\":[{{\"name\":\"tool name\",\"arguments\":{{...}}}}]}}\n\
Rules:\n\
- Use only tools listed below; arguments must match the tool's JSON Schema.\n\
- If no tool is needed, omit tool_calls or use [].\n\
- Put the normal answer in \"reply\".\n\
- Output valid JSON only: no markdown fences, no text outside the object.\n\n\
Available tools:\n{manifest}\n"
    )
}

/// Turn the CLI's final text (JSON protocol object or plain text fallback)
/// into the neutral event sequence ending in `Finish`.
pub(crate) fn reply_events(
    raw: &str,
    reasoning: &str,
    usage: Option<TokenUsage>,
    empty_message: &str,
) -> Result<Vec<LlmEvent>, LlmError> {
    let raw = raw.trim();
    let mut events = Vec::new();
    if !reasoning.trim().is_empty() {
        events.push(LlmEvent::ReasoningDelta(reasoning.to_owned()));
    }
    let mut saw_tool = false;
    let mut emitted = false;

    if let Some(obj) = parse_reply_object(raw) {
        let reply = obj
            .get("reply")
            .or_else(|| obj.get("text"))
            .or_else(|| obj.get("content"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if !reply.trim().is_empty() {
            events.push(LlmEvent::TextDelta(reply.to_owned()));
            emitted = true;
        }
        let calls = obj
            .get("tool_calls")
            .or_else(|| obj.get("toolCalls"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if obj.get("name").and_then(Value::as_str).is_some()
            && (obj.get("arguments").is_some() || obj.get("input").is_some())
        {
            let mut single = obj.clone();
            if let Some(map) = single.as_object_mut() {
                map.remove("reply");
                map.remove("text");
                map.remove("content");
                map.remove("tool_calls");
                map.remove("toolCalls");
            }
            let mut combined = calls.clone();
            combined.push(single);
            emit_tool_calls(&combined, &mut events, &mut saw_tool);
            emitted = true;
        } else {
            emit_tool_calls(&calls, &mut events, &mut saw_tool);
            // An empty protocol object is a valid "nothing more to say" (e.g. after `react`),
            // never text to show.
            emitted |= saw_tool || is_empty_reply(&obj);
        }
    }
    if !emitted && !raw.is_empty() {
        events.push(LlmEvent::TextDelta(raw.to_owned()));
        emitted = true;
    }
    if !emitted {
        return Err(LlmError::Api(empty_message.to_owned()));
    }
    if let Some(u) = usage {
        events.push(LlmEvent::Usage(u));
    }
    events.push(LlmEvent::Finish(
        if saw_tool { "tool_calls" } else { "stop" }.to_owned(),
    ));
    Ok(events)
}

/// Streams the `reply` text out of a protocol object while the CLI is still writing it. Anything
/// that does not start like the object is held back for `reply_events`, which sees the whole text.
#[derive(Default)]
pub(crate) struct ReplyStream {
    state: Scan,
    depth: u32,
    /// Last string at the top level, i.e. the key when a `:` follows.
    word: String,
    in_value: bool,
    escape: Option<String>,
    high: Option<u32>,
    sent: String,
    sent_reasoning: bool,
}

#[derive(Default, PartialEq)]
enum Scan {
    #[default]
    Start,
    Fence,
    Object,
    Text,
    Reply,
    Done,
}

impl ReplyStream {
    pub(crate) fn text(&mut self, delta: &str) -> Option<LlmEvent> {
        let from = self.sent.len();
        for c in delta.chars() {
            self.scan(c);
        }
        let new = &self.sent[from..];
        (!new.is_empty()).then(|| LlmEvent::TextDelta(new.to_owned()))
    }

    pub(crate) fn reasoning(&mut self, delta: &str) -> LlmEvent {
        self.sent_reasoning = true;
        LlmEvent::ReasoningDelta(delta.to_owned())
    }

    pub(crate) fn started(&self) -> bool {
        self.sent_reasoning || !self.sent.is_empty()
    }

    /// The events of the complete reply, without what was already streamed.
    pub(crate) fn rest(&self, events: Vec<LlmEvent>) -> Vec<LlmEvent> {
        events
            .into_iter()
            .filter_map(|ev| match ev {
                LlmEvent::ReasoningDelta(_) if self.sent_reasoning => None,
                LlmEvent::TextDelta(t) if !self.sent.is_empty() => t
                    .strip_prefix(&self.sent)
                    .filter(|rest| !rest.is_empty())
                    .map(|rest| LlmEvent::TextDelta(rest.to_owned())),
                ev => Some(ev),
            })
            .collect()
    }

    fn scan(&mut self, c: char) {
        match self.state {
            Scan::Done => {}
            Scan::Start if c.is_whitespace() => {}
            Scan::Start if c == '`' => self.state = Scan::Fence,
            Scan::Start | Scan::Fence if c == '{' => {
                self.state = Scan::Object;
                self.depth = 1;
            }
            Scan::Start => self.state = Scan::Done,
            Scan::Fence => {}
            Scan::Object => match c {
                '"' if self.depth == 1 && self.in_value && self.word == "reply" => {
                    self.state = Scan::Reply;
                }
                '"' => {
                    self.state = Scan::Text;
                    if self.depth == 1 && !self.in_value {
                        self.word.clear();
                    }
                }
                '{' | '[' => self.depth += 1,
                '}' | ']' => {
                    self.depth = self.depth.saturating_sub(1);
                    if self.depth == 0 {
                        self.state = Scan::Done;
                    }
                }
                ':' if self.depth == 1 => self.in_value = true,
                ',' if self.depth == 1 => self.in_value = false,
                _ => {}
            },
            Scan::Text => {
                if self.escape.take().is_some() {
                } else if c == '\\' {
                    self.escape = Some(String::new());
                } else if c == '"' {
                    self.state = Scan::Object;
                } else if self.depth == 1 && !self.in_value {
                    self.word.push(c);
                }
            }
            Scan::Reply => self.reply_char(c),
        }
    }

    fn reply_char(&mut self, c: char) {
        let Some(mut esc) = self.escape.take() else {
            match c {
                '\\' => self.escape = Some(String::new()),
                '"' => self.state = Scan::Done,
                c => self.sent.push(c),
            }
            return;
        };
        if esc.is_empty() && c != 'u' {
            self.sent.push(match c {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                c => c,
            });
            return;
        }
        esc.push(c);
        if esc.len() < 5 {
            self.escape = Some(esc);
            return;
        }
        let unit = u32::from_str_radix(&esc[1..], 16).unwrap_or(0xfffd);
        let code = match (self.high.take(), unit) {
            (_, 0xd800..=0xdbff) => {
                self.high = Some(unit);
                return;
            }
            (Some(high), 0xdc00..=0xdfff) => 0x10000 + ((high - 0xd800) << 10) + (unit - 0xdc00),
            _ => unit,
        };
        self.sent.push(char::from_u32(code).unwrap_or('\u{fffd}'));
    }
}

/// These CLIs give calls no id. Ids must be unique across the whole session, not just one step:
/// results are matched to calls by id.
fn next_call_id() -> String {
    format!("call_{}", wot_protocol::TurnId::new().0.replace('-', ""))
}

fn emit_tool_calls(calls: &[Value], events: &mut Vec<LlmEvent>, saw_tool: &mut bool) {
    for (i, call) in calls.iter().enumerate() {
        let Some(name) = call.get("name").and_then(Value::as_str) else {
            continue;
        };
        let args = call
            .get("arguments")
            .or_else(|| call.get("input"))
            .cloned()
            .unwrap_or_else(|| json!({}));
        let args = match args {
            Value::String(s) => s,
            other => other.to_string(),
        };
        *saw_tool = true;
        events.push(LlmEvent::ToolCallDelta {
            index: i as u32,
            id: Some(next_call_id()),
            name: Some(name.to_owned()),
            arguments: Some(args),
        });
    }
}

/// A protocol object that carries neither text nor tool calls.
fn is_empty_reply(obj: &Value) -> bool {
    let blank = |v: &Value| match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    };
    let mut fields = ["reply", "tool_calls", "toolCalls"]
        .iter()
        .filter_map(|k| obj.get(k))
        .peekable();
    fields.peek().is_some() && fields.all(blank)
}

fn parse_reply_object(raw: &str) -> Option<Value> {
    if raw.is_empty() {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(raw)
        && v.is_object()
    {
        return Some(v);
    }
    // Tolerate a ```json fence or chatter around one JSON object.
    let mut body = raw.trim();
    if let Some(rest) = body.strip_prefix("```") {
        let rest = rest.trim_start_matches("json").trim_start_matches("JSON");
        body = rest.trim_start();
    }
    if let Some(end) = body.rfind("```") {
        body = body[..end].trim();
    }
    if let Ok(v) = serde_json::from_str::<Value>(body)
        && v.is_object()
    {
        return Some(v);
    }
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str::<Value>(&raw[start..=end])
        .ok()
        .filter(Value::is_object)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn streamed(raw: &str) -> (Vec<String>, String) {
        let mut stream = ReplyStream::default();
        let mut parts = Vec::new();
        for c in raw.chars() {
            if let Some(LlmEvent::TextDelta(t)) = stream.text(&c.to_string()) {
                parts.push(t);
            }
        }
        let rest = stream.rest(reply_events(raw, "", None, "").unwrap());
        let whole = rest.iter().filter_map(|e| match e {
            LlmEvent::TextDelta(t) => Some(t.as_str()),
            _ => None,
        });
        let whole = parts.concat() + &whole.collect::<String>();
        (parts, whole)
    }

    #[test]
    fn the_reply_streams_out_of_the_protocol_object() {
        let reply = "a \"quoted\" line\n\ttab \\ é 😀";
        let args = json!({"reply": "not this", "x": [{"reply": "nor this"}]});
        let raw = json!({"note": "reply", "reply": reply, "tool_calls": [{"name": "t", "arguments": args}]});
        for raw in [raw.to_string(), format!("```json\n{raw:#}\n```")] {
            let (parts, whole) = streamed(&raw);
            assert!(parts.len() > 10, "{raw}");
            assert_eq!(whole, reply);
        }
        assert_eq!(
            streamed(r#"{"reply":"\u00e9 \ud83d\ude00"}"#).0.concat(),
            "é 😀"
        );
        // Tool arguments come first: still only the reply is shown.
        let late = json!({"calls": [args], "zreply": 1}).to_string();
        let mut stream = ReplyStream::default();
        assert!(stream.text(&late).is_none() && !stream.started());
        // Plain text and other shapes arrive once, at the end.
        assert_eq!(streamed("plain {text}"), (vec![], "plain {text}".into()));
        assert_eq!(streamed(r#"{"text":"hi"}"#), (vec![], "hi".into()));
    }

    #[test]
    fn an_empty_protocol_object_is_never_shown() {
        for raw in [
            r#"{"reply":"","tool_calls":[]}"#,
            r#"{"reply":""}"#,
            r#"{"tool_calls":[]}"#,
            "```json\n{\"reply\":\"\",\"tool_calls\":null}\n```",
        ] {
            assert_eq!(streamed(raw), (vec![], String::new()), "{raw}");
            let events = reply_events(raw, "", None, "").unwrap();
            assert!(
                matches!(&events[..], [LlmEvent::Finish(why)] if why == "stop"),
                "{raw}"
            );
        }
        // JSON that is not the protocol is still an answer; no output is still an error.
        assert_eq!(streamed(r#"{"a":1}"#).1, r#"{"a":1}"#);
        assert!(reply_events("", "", None, "none").is_err());
    }

    #[test]
    fn call_ids_stay_unique_across_steps() {
        let raw = r#"{"tool_calls":[{"name":"a"},{"name":"b"}]}"#;
        let ids: Vec<String> = [raw, raw]
            .iter()
            .flat_map(|r| reply_events(r, "", None, "").unwrap())
            .filter_map(|e| match e {
                LlmEvent::ToolCallDelta { id, .. } => id,
                _ => None,
            })
            .collect();
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!((ids.len(), unique.len()), (4, 4), "{ids:?}");
    }
}
