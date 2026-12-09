//! Semantic stuck detector (OpenHands-style). Looks only at the current run of a turn (events
//! after the last user message or resume) and reports a loop before it burns more tokens.

use std::collections::HashMap;

use wot_protocol::SessionEvent;

/// Identical action + observation this many times in a row.
const REPEAT: usize = 4;
/// The same failing result this many times in a row (even with different arguments).
const ERROR_REPEAT: usize = 5;
/// Two different actions alternating A,B,A,B,A,B.
const PING_PONG: usize = 6;

#[derive(Debug, PartialEq, Eq)]
struct Action {
    key: String,
    ok: bool,
    err: String,
}

fn actions(events: &[(u64, SessionEvent)]) -> Vec<Action> {
    let start = events
        .iter()
        .rposition(|(_, e)| matches!(e, SessionEvent::UserMessage { .. } | SessionEvent::Resumed))
        .map_or(0, |i| i + 1);
    let mut calls: HashMap<&str, String> = HashMap::new();
    let mut out = Vec::new();
    for (_, e) in &events[start..] {
        match e {
            SessionEvent::ToolCallStarted {
                call, tool, args, ..
            } => {
                calls.insert(call.0.as_str(), format!("{tool} {args}"));
            }
            SessionEvent::ToolCallFinished {
                call, ok, output, ..
            } => {
                if let Some(a) = calls.remove(call.0.as_str()) {
                    out.push(Action {
                        key: format!("{a}\n=> {output}"),
                        ok: *ok,
                        err: if *ok { String::new() } else { head(output) },
                    });
                }
            }
            _ => {}
        }
    }
    out
}

fn head(s: &str) -> String {
    s.chars().take(160).collect()
}

/// Why the run looks stuck, if it does.
pub fn detect(events: &[(u64, SessionEvent)]) -> Option<String> {
    let a = actions(events);
    let n = a.len();
    if n >= REPEAT && a[n - REPEAT..].iter().all(|x| x.key == a[n - 1].key) {
        return Some(format!(
            "the same tool call and result repeated {REPEAT} times in a row"
        ));
    }
    if n >= ERROR_REPEAT {
        let t = &a[n - ERROR_REPEAT..];
        if t.iter().all(|x| !x.ok && x.err == t[0].err) {
            return Some(format!(
                "the same error came back {ERROR_REPEAT} times in a row: {}",
                t[0].err
            ));
        }
    }
    if n >= PING_PONG {
        let t = &a[n - PING_PONG..];
        if t[0].key != t[1].key && (0..PING_PONG).all(|i| t[i].key == t[i % 2].key) {
            return Some(format!(
                "two actions alternating with no progress ({PING_PONG} steps)"
            ));
        }
    }
    None
}

/// Tokens (input + output) reported since the current run started.
pub fn run_tokens(events: &[(u64, SessionEvent)]) -> u64 {
    let start = events
        .iter()
        .rposition(|(_, e)| matches!(e, SessionEvent::UserMessage { .. } | SessionEvent::Resumed))
        .map_or(0, |i| i + 1);
    events[start..]
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::Usage { spend, .. } => Some(spend.input_tokens + spend.output_tokens),
            _ => None,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wot_protocol::{ToolCallId, TurnId};

    fn call(
        i: usize,
        tool: &str,
        args: serde_json::Value,
        ok: bool,
        out: &str,
    ) -> Vec<SessionEvent> {
        let id = ToolCallId(format!("c{i}"));
        let turn = TurnId::new();
        vec![
            SessionEvent::ToolCallStarted {
                turn: turn.clone(),
                call: id.clone(),
                tool: tool.into(),
                args,
            },
            SessionEvent::ToolCallFinished {
                turn,
                call: id,
                ok,
                output: out.into(),
            },
        ]
    }

    fn log(calls: Vec<Vec<SessionEvent>>) -> Vec<(u64, SessionEvent)> {
        let mut v = vec![SessionEvent::UserMessage {
            turn: TurnId::new(),
            text: "go".into(),
        }];
        v.extend(calls.into_iter().flatten());
        v.into_iter().zip(1u64..).map(|(e, s)| (s, e)).collect()
    }

    #[test]
    fn identical_calls_are_a_loop() {
        let l = log((0..4)
            .map(|i| call(i, "read", json!({"p":"a"}), true, "same"))
            .collect());
        assert!(detect(&l).unwrap().contains("repeated 4 times"));
        let l = log((0..3)
            .map(|i| call(i, "read", json!({"p":"a"}), true, "same"))
            .collect());
        assert!(detect(&l).is_none());
    }

    #[test]
    fn varied_progress_is_fine() {
        let l = log((0..8)
            .map(|i| call(i, "read", json!({"p":i}), true, &format!("r{i}")))
            .collect());
        assert!(detect(&l).is_none());
    }

    #[test]
    fn repeating_errors_even_with_new_arguments() {
        let l = log((0..5)
            .map(|i| call(i, "bash", json!({"c":i}), false, "boom"))
            .collect());
        assert!(detect(&l).unwrap().contains("same error"));
    }

    #[test]
    fn ping_pong_is_detected() {
        let l = log((0..6)
            .map(|i| {
                if i % 2 == 0 {
                    call(i, "edit", json!({}), true, "a")
                } else {
                    call(i, "bash", json!({}), true, "b")
                }
            })
            .collect());
        assert!(detect(&l).unwrap().contains("alternating"));
    }

    #[test]
    fn only_the_current_run_counts() {
        let mut l = log((0..4)
            .map(|i| call(i, "read", json!({}), true, "same"))
            .collect());
        let n = l.len() as u64;
        l.push((n + 1, SessionEvent::Resumed));
        assert!(detect(&l).is_none());
    }
}
