//! Shared prompt-based JSON tool protocol for CLI agents that have no raw
//! chat-completions surface (OpenCode, Oh My Pi). The CLI runs as a pure model:
//! its own tools/permissions are off, and this protocol carries our tool list in
//! the prompt and reads back one JSON object (`reply` + `tool_calls`).

use serde_json::{Value, json};

use super::{ChatMessage, LlmError, LlmEvent, TokenUsage, ToolSpec};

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
/// the latest user message's images (attached via the CLI's file flag).
pub(crate) fn format_transcript(messages: &[ChatMessage]) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut images = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        match msg.role {
            "system" => continue,
            "user" => {
                let is_last_user = !messages[idx + 1..].iter().any(|m| m.role == "user");
                if is_last_user {
                    images = msg.images.as_ref().clone();
                }
                out.push_str("USER:\n");
                if let Some(text) = &msg.content {
                    out.push_str(text);
                }
                if !msg.images.is_empty() {
                    for _ in 0..msg.images.len() {
                        out.push_str("\n[image attached]");
                    }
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
            emitted |= saw_tool;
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
            id: Some(format!("call_{i}")),
            name: Some(name.to_owned()),
            arguments: Some(args),
        });
    }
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
