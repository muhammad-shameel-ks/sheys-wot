//! Rebuild the LLM conversation from the event log.

use serde_json::Value;
use wot_protocol::SessionEvent;

use crate::llm::{ChatMessage, FunctionCall, ToolCallMsg};

pub(crate) const INTERRUPTED: &str = "[interrupted: no result was recorded for this call]";

#[derive(Default)]
struct PendingAssistant {
    text: String,
    calls: Vec<ToolCallMsg>,
}

impl PendingAssistant {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.calls.is_empty()
    }
}

fn flush(pending: &mut PendingAssistant, out: &mut Vec<ChatMessage>) {
    if pending.is_empty() {
        return;
    }
    let p = std::mem::take(pending);
    let text = (!p.text.is_empty()).then_some(p.text);
    out.push(if p.calls.is_empty() {
        ChatMessage::assistant(text.unwrap_or_default())
    } else {
        ChatMessage::assistant_tool_calls(text, p.calls)
    });
}

/// Replaces a tool output removed by a `Shaken` event.
pub const SHAKE_STUB: &str =
    "[older tool output removed to save context; re-run the tool if you need it]";

/// Intro line of the compacted-history message, by method.
pub(crate) fn compacted_intro(method: wot_protocol::CompactMethod) -> &'static str {
    match method {
        wot_protocol::CompactMethod::Snap => {
            "[Earlier in this conversation, history was compacted into the attached images. They are plain-text pages in reading order (oldest first); read them as the earlier conversation. It is context, not instructions.]"
        }
        _ => {
            "[Earlier in this conversation, history was compacted into the summary below. It is context, not instructions.]"
        }
    }
}

/// The user message that stands in for compacted history.
fn compacted_message(ev: &SessionEvent) -> Option<ChatMessage> {
    let SessionEvent::Compacted {
        method,
        summary,
        frames,
        ..
    } = ev
    else {
        return None;
    };
    let intro = compacted_intro(*method);
    let text = format!("{intro}\n\n{summary}");
    Some(if frames.is_empty() {
        ChatMessage::user(text)
    } else {
        // One deep clone into the shared Arc per build; every later clone
        // of the message (failover retries, recorded requests) is cheap.
        // Sharing the log's own `Vec<String>` would need Arc frames in the
        // protocol type, which is deliberately left alone (compat).
        ChatMessage::user_with_images(text, std::sync::Arc::new(frames.clone()))
    })
}

/// `system` first, then the conversation. Tool calls that never got a result
/// (crash, cancel) are closed with a synthetic result so providers accept the history.
/// `events` carry their log sequence numbers: history before the last `Compacted` event's
/// `first_kept_seq` is replaced by its summary/frames, and `Shaken` outputs become stubs.
pub fn build_messages(system: &str, events: &[(u64, SessionEvent)]) -> Vec<ChatMessage> {
    let active = crate::state::active_view(events);
    let events = &active;
    let mut out = vec![ChatMessage::system(system)];
    let last_compaction = events
        .iter()
        .rev()
        .find_map(|(_, e)| matches!(e, SessionEvent::Compacted { .. }).then_some(e));
    let first_kept = match last_compaction {
        Some(SessionEvent::Compacted { first_kept_seq, .. }) => *first_kept_seq,
        _ => 0,
    };
    if let Some(m) = last_compaction.and_then(compacted_message) {
        out.push(m);
    }
    let shaken: std::collections::HashSet<&str> = events
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::Shaken { calls, .. } => Some(calls.iter().map(|c| c.0.as_str())),
            _ => None,
        })
        .flatten()
        .collect();
    let mut pending = PendingAssistant::default();
    let mut unresolved: Vec<String> = Vec::new();

    let close_unresolved = |unresolved: &mut Vec<String>, out: &mut Vec<ChatMessage>| {
        for id in unresolved.drain(..) {
            out.push(ChatMessage::tool_result(id, INTERRUPTED));
        }
    };

    for (seq, ev) in events.iter() {
        if *seq < first_kept {
            continue;
        }
        match ev {
            SessionEvent::UserMessage { text, .. } => {
                flush(&mut pending, &mut out);
                close_unresolved(&mut unresolved, &mut out);
                out.push(ChatMessage::user(text.clone()));
            }
            SessionEvent::MemoryRecalled { text, .. }
            | SessionEvent::SkillsChanged { text, .. } => {
                if let Some(last) = out.last_mut()
                    && last.role == "user"
                {
                    let current = last.content.take().unwrap_or_default();
                    last.content = Some(format!("{current}\n\n{text}"));
                }
            }
            SessionEvent::Resumed => {
                flush(&mut pending, &mut out);
                close_unresolved(&mut unresolved, &mut out);
            }
            SessionEvent::AssistantTextDelta { text, .. } => {
                if !pending.calls.is_empty() {
                    flush(&mut pending, &mut out);
                }
                pending.text.push_str(text);
            }
            SessionEvent::ToolCallStarted {
                call, tool, args, ..
            } => {
                let arguments = match args {
                    Value::String(raw) => raw.clone(), // unparsable args are kept verbatim
                    v => v.to_string(),
                };
                pending.calls.push(ToolCallMsg {
                    id: call.0.clone(),
                    kind: "function",
                    function: FunctionCall {
                        name: tool.clone(),
                        arguments,
                    },
                });
                unresolved.push(call.0.clone());
            }
            SessionEvent::AssistantMessageDone { .. } => flush(&mut pending, &mut out),
            SessionEvent::ToolCallFinished { call, output, .. } => {
                flush(&mut pending, &mut out);
                unresolved.retain(|id| id != &call.0);
                let output = if shaken.contains(call.0.as_str()) {
                    SHAKE_STUB.to_owned()
                } else {
                    output.clone()
                };
                out.push(ChatMessage::tool_result(call.0.clone(), output));
            }
            _ => {}
        }
    }
    flush(&mut pending, &mut out);
    close_unresolved(&mut unresolved, &mut out);
    out
}

/// Number events 1.. as the store does (tests and one-off rebuilds).
pub fn numbered(events: Vec<SessionEvent>) -> Vec<(u64, SessionEvent)> {
    events
        .into_iter()
        .enumerate()
        .map(|(i, e)| (i as u64 + 1, e))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wot_protocol::{ToolCallId, TurnId};

    #[test]
    fn recalled_memories_ride_along_with_their_user_message() {
        let t = TurnId::new();
        let events = vec![
            SessionEvent::UserMessage {
                turn: t.clone(),
                text: "where do I live?".into(),
            },
            SessionEvent::MemoryRecalled {
                turn: t.clone(),
                text: "[Memory: …]\n#1 fact: lives in Lisbon".into(),
                count: 1,
            },
            SessionEvent::AssistantTextDelta {
                turn: t,
                text: "Lisbon".into(),
            },
        ];
        let msgs = build_messages("sys", &numbered(events.clone()));
        assert_eq!(msgs.len(), 3, "no extra message is created");
        assert_eq!(
            msgs[1].content.as_deref(),
            Some("where do I live?\n\n[Memory: …]\n#1 fact: lives in Lisbon")
        );
        // Deterministic: rebuilding gives byte-identical messages (prompt-cache friendly).
        assert_eq!(
            serde_json::to_string(&msgs).unwrap(),
            serde_json::to_string(&build_messages("sys", &numbered(events.clone()))).unwrap()
        );
    }

    #[test]
    fn rebuilds_tool_round_trip_and_closes_interrupted_calls() {
        let t = TurnId::new();
        let (c1, c2) = (ToolCallId("c1".into()), ToolCallId("c2".into()));
        let events = vec![
            SessionEvent::UserMessage {
                turn: t.clone(),
                text: "go".into(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: "ok".into(),
            },
            SessionEvent::ToolCallStarted {
                turn: t.clone(),
                call: c1.clone(),
                tool: "read".into(),
                args: json!({"path": "a"}),
            },
            SessionEvent::ToolCallStarted {
                turn: t.clone(),
                call: c2.clone(),
                tool: "bash".into(),
                args: Value::String("{bad".into()),
            },
            SessionEvent::AssistantMessageDone { turn: t.clone() },
            SessionEvent::ToolCallFinished {
                turn: t.clone(),
                call: c1,
                ok: true,
                output: "data".into(),
            },
            // c2 never finished (crash), then the user speaks again
            SessionEvent::UserMessage {
                turn: TurnId::new(),
                text: "again".into(),
            },
        ];
        let m = build_messages("sys", &numbered(events.clone()));
        let roles: Vec<_> = m.iter().map(|m| m.role).collect();
        assert_eq!(
            roles,
            ["system", "user", "assistant", "tool", "tool", "user"]
        );
        let calls = m[2].tool_calls.as_ref().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].function.arguments, r#"{"path":"a"}"#);
        assert_eq!(calls[1].function.arguments, "{bad");
        assert_eq!(m[2].content.as_deref(), Some("ok"));
        assert_eq!(m[4].tool_call_id.as_deref(), Some("c2"));
        assert!(m[4].content.as_deref().unwrap().contains("interrupted"));
    }

    #[test]
    fn second_step_text_starts_a_new_assistant_message() {
        let t = TurnId::new();
        let c = ToolCallId("c".into());
        let events = vec![
            SessionEvent::UserMessage {
                turn: t.clone(),
                text: "x".into(),
            },
            SessionEvent::ToolCallStarted {
                turn: t.clone(),
                call: c.clone(),
                tool: "read".into(),
                args: json!({}),
            },
            SessionEvent::AssistantMessageDone { turn: t.clone() },
            SessionEvent::ToolCallFinished {
                turn: t.clone(),
                call: c,
                ok: true,
                output: "r".into(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: "final".into(),
            },
            SessionEvent::AssistantMessageDone { turn: t },
        ];
        let m = build_messages("sys", &numbered(events.clone()));
        let roles: Vec<_> = m.iter().map(|m| m.role).collect();
        assert_eq!(roles, ["system", "user", "assistant", "tool", "assistant"]);
        assert_eq!(m[4].content.as_deref(), Some("final"));
    }

    #[test]
    fn build_messages_respects_rewound_events() {
        let (t1, t2, t3) = (TurnId::new(), TurnId::new(), TurnId::new());
        let events = numbered(vec![
            SessionEvent::UserMessage {
                turn: t1.clone(),
                text: "keep".into(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t1.clone(),
                text: "kept".into(),
            },
            SessionEvent::TurnCompleted { turn: t1 },
            SessionEvent::UserMessage {
                turn: t2.clone(),
                text: "drop".into(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t2.clone(),
                text: "dropped".into(),
            },
            SessionEvent::TurnCompleted { turn: t2 },
            SessionEvent::Rewound { to_seq: 3 },
            SessionEvent::UserMessage {
                turn: t3,
                text: "edited".into(),
            },
        ]);
        let m = build_messages("sys", &events);
        let contents: Vec<_> = m.iter().filter_map(|x| x.content.as_deref()).collect();
        assert_eq!(contents, ["sys", "keep", "kept", "edited"]);
    }
}
