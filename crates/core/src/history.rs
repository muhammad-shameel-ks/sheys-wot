//! Rebuild the LLM conversation from the event log.

use serde_json::Value;
use wot_protocol::SessionEvent;

use crate::llm::{ChatMessage, FunctionCall, Media, ToolCallMsg};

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

/// How a mid-run steering message (`SteerReceived`) is presented to the
/// sub-agent: one deterministic user-role rendering, shared by the history
/// builder and every token estimator that mirrors it, so a rebuild (and
/// the estimates over it) is byte-identical every time.
pub(crate) fn steer_text(from_bot: &str, text: &str) -> String {
    let from = from_bot.trim();
    if from.is_empty() {
        format!("[Steering message from the parent agent: {text}]")
    } else {
        format!("[Steering message from the parent agent (@{from}): {text}]")
    }
}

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
        let media = frames
            .iter()
            .enumerate()
            .map(|(i, f)| Media::png(format!("history-{}.png", i + 1), f.clone()))
            .collect();
        ChatMessage::user_with_media(text, std::sync::Arc::new(media))
    })
}

/// What a prompt build needs to attach media: the model's policy and the bytes already loaded
/// (`attachments::load_media`, run off the executor before building).
pub struct MediaCtx<'a> {
    pub policy: &'a crate::attachments::MediaPolicy,
    pub loaded: &'a std::collections::HashMap<String, std::sync::Arc<String>>,
}

/// A user message with its attachment note and inline media. Without a `MediaCtx` the note is
/// the plain one and nothing is attached.
fn user_message(
    text: &str,
    attachments: &[wot_protocol::Attachment],
    ctx: Option<&MediaCtx>,
    spent: &mut u64,
) -> ChatMessage {
    if attachments.is_empty() {
        return ChatMessage::user(text);
    }
    let Some(ctx) = ctx else {
        return ChatMessage::user(crate::attachments::with_note(text, attachments).into_owned());
    };
    let (text, media) =
        crate::attachments::render(text, attachments, ctx.policy, spent, ctx.loaded);
    if media.is_empty() {
        ChatMessage::user(text)
    } else {
        ChatMessage::user_with_media(text, std::sync::Arc::new(media))
    }
}

/// `system` first, then the conversation. Tool calls that never got a result
/// (crash, cancel) are closed with a synthetic result so providers accept the history.
/// `events` carry their log sequence numbers: history before the last `Compacted` event's
/// `first_kept_seq` is replaced by its summary/frames, and `Shaken` outputs become stubs.
pub fn build_messages(system: &str, events: &[(u64, SessionEvent)]) -> Vec<ChatMessage> {
    build_messages_with_media(system, events, None)
}

/// [`build_messages`] for a model: attachments the policy accepts go inline as media, the rest
/// are named in the note with the reason. Still a pure function of its inputs.
pub fn build_messages_with_media(
    system: &str,
    events: &[(u64, SessionEvent)],
    media: Option<&MediaCtx>,
) -> Vec<ChatMessage> {
    let mut spent = 0u64;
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
    let mut pending_steers: Vec<String> = Vec::new();
    macro_rules! emit_steers {
        () => {
            for steer in pending_steers.drain(..) {
                out.push(ChatMessage::user(steer));
            }
        };
    }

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
            SessionEvent::UserMessage {
                text, attachments, ..
            } => {
                flush(&mut pending, &mut out);
                close_unresolved(&mut unresolved, &mut out);
                emit_steers!();
                out.push(user_message(text, attachments, media, &mut spent));
            }
            // A steer is appended at send time, so its seq usually sits
            // mid-step (between streaming deltas or between a tool call
            // and its result). Buffer it and emit only once no tool
            // calls are unresolved (see the emit points below) — never
            // between an assistant tool-calls message and its results.
            SessionEvent::SteerReceived { text, from_bot, .. } => {
                if unresolved.is_empty() && pending.is_empty() {
                    // Nothing in flight at this seq: emit right here, so
                    // the position is stable no matter what appends next
                    // (the live step-boundary prompt and every rebuild
                    // agree). Only a steer that lands mid-batch/mid-text
                    // defers to the next emit point below.
                    emit_steers!();
                    out.push(ChatMessage::user(steer_text(from_bot, text)));
                } else {
                    pending_steers.push(steer_text(from_bot, text));
                }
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
                emit_steers!();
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
            SessionEvent::AssistantMessageDone { .. } => {
                flush(&mut pending, &mut out);
                if unresolved.is_empty() {
                    emit_steers!();
                }
            }
            SessionEvent::ToolCallFinished { call, output, .. } => {
                flush(&mut pending, &mut out);
                unresolved.retain(|id| id != &call.0);
                let output = if shaken.contains(call.0.as_str()) {
                    SHAKE_STUB.to_owned()
                } else {
                    output.clone()
                };
                out.push(ChatMessage::tool_result(call.0.clone(), output));
                // The last result of a batch: the buffered steers land
                // right after it, before the next step's text.
                if unresolved.is_empty() {
                    emit_steers!();
                }
            }
            _ => {}
        }
    }
    flush(&mut pending, &mut out);
    close_unresolved(&mut unresolved, &mut out);
    emit_steers!();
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
                attachments: Vec::new(),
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
                attachments: Vec::new(),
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
                diff: String::new(),
                turn: t.clone(),
                call: c1,
                ok: true,
                output: "data".into(),
            },
            // c2 never finished (crash), then the user speaks again
            SessionEvent::UserMessage {
                turn: TurnId::new(),
                text: "again".into(),
                attachments: Vec::new(),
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
                attachments: Vec::new(),
            },
            SessionEvent::ToolCallStarted {
                turn: t.clone(),
                call: c.clone(),
                tool: "read".into(),
                args: json!({}),
            },
            SessionEvent::AssistantMessageDone { turn: t.clone() },
            SessionEvent::ToolCallFinished {
                diff: String::new(),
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
                attachments: Vec::new(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t1.clone(),
                text: "kept".into(),
            },
            SessionEvent::TurnCompleted { turn: t1 },
            SessionEvent::UserMessage {
                turn: t2.clone(),
                text: "drop".into(),
                attachments: Vec::new(),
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
                attachments: Vec::new(),
            },
        ]);
        let m = build_messages("sys", &events);
        let contents: Vec<_> = m.iter().filter_map(|x| x.content.as_deref()).collect();
        assert_eq!(contents, ["sys", "keep", "kept", "edited"]);
    }

    #[test]
    fn steering_messages_present_after_tool_results_in_order_exactly_once() {
        // Mid-batch fixture: the first steer sits BETWEEN ToolCallStarted
        // and its ToolCallFinished (its send-time seq), so it must be
        // deferred past the tool result — never rendered between the
        // assistant tool-calls message and its result, and never via a
        // synthetic interrupted result.
        let t = TurnId::new();
        let c = ToolCallId("c".into());
        let steer = |text: &str| SessionEvent::SteerReceived {
            turn: TurnId::new(),
            id: format!("steer-{text}"),
            from_bot: "default".into(),
            text: text.into(),
        };
        let events = vec![
            SessionEvent::UserMessage {
                turn: t.clone(),
                text: "task".into(),
                attachments: Vec::new(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: "working".into(),
            },
            SessionEvent::ToolCallStarted {
                turn: t.clone(),
                call: c.clone(),
                tool: "read".into(),
                args: json!({}),
            },
            steer("focus on tests"),
            SessionEvent::AssistantMessageDone { turn: t.clone() },
            SessionEvent::ToolCallFinished {
                diff: String::new(),
                turn: t.clone(),
                call: c,
                ok: true,
                output: "data".into(),
            },
            steer("and skip deploy"),
            SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: "will do".into(),
            },
        ];
        let m = build_messages("sys", &numbered(events.clone()));
        let roles: Vec<_> = m.iter().map(|m| m.role).collect();
        assert_eq!(
            roles,
            [
                "system",
                "user",
                "assistant",
                "tool",
                "user",
                "user",
                "assistant"
            ]
        );
        assert_eq!(m[2].content.as_deref(), Some("working"));
        assert_eq!(m[3].tool_call_id.as_deref(), Some("c"));
        assert_eq!(
            m[4].content.as_deref(),
            Some("[Steering message from the parent agent (@default): focus on tests]")
        );
        assert_eq!(
            m[5].content.as_deref(),
            Some("[Steering message from the parent agent (@default): and skip deploy]")
        );
        assert_eq!(m[6].content.as_deref(), Some("will do"));
        // Rebuilds are identical: no duplication, no drops.
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            serde_json::to_string(&build_messages("sys", &numbered(events))).unwrap()
        );
    }
}
