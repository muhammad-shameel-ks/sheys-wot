//! Semantic stuck detector (OpenHands-style). Looks only at the current run of a turn (events
//! after the last user message or resume) and reports a loop before it burns more tokens.
//!
//! [`GuardDigest`] folds events in incrementally as a run appends them: the
//! action ring keeps only the last few preformatted `tool args => output`
//! keys, run tokens are a running sum, and monologue state is two small
//! buffers. [`detect`]/[`run_tokens`] are the same fold over a whole log
//! (one pass, no per-event string re-formatting beyond the ring entries),
//! so the agent's per-step guard check is O(1)-ish instead of three walks.

use std::collections::{HashMap, VecDeque};

use wot_protocol::SessionEvent;

/// Identical action + observation this many times in a row.
const REPEAT: usize = 4;
/// The same failing result this many times in a row (even with different arguments).
const ERROR_REPEAT: usize = 5;
/// Two different actions alternating A,B,A,B,A,B.
const PING_PONG: usize = 6;
/// Refused calls (denied by the user, blocked by the guardian, off limits) in one run: past
/// this the wot is hunting for a way around a "no", not making progress.
const REFUSALS: usize = 3;
/// Consecutive assistant monologues with no tool calls (or identical repeated replies).
const MONOLOGUE_REPEAT: usize = 3;

#[derive(Debug, PartialEq, Eq)]
struct Action {
    key: String,
    ok: bool,
    err: String,
}

/// Incremental guard state. Feed events in log order with [`Self::observe`]
/// (a `UserMessage`/`Resumed` starts a fresh run exactly as the whole-log
/// detector's start index does); query with [`Self::detect`] /
/// [`Self::run_tokens`].
#[derive(Default)]
pub struct GuardDigest {
    /// Input+output tokens since the current run started.
    tokens: u64,
    /// Call id -> preformatted `"{tool} {args}"`, for calls in the current
    /// run that have not finished yet. Formatted once per call, not per check.
    pending: HashMap<String, String>,
    /// Last `PING_PONG` finished actions of the current run.
    ring: VecDeque<Action>,
    /// Refused calls in the current run.
    refusals: usize,
    // Monologue part 1: consecutive tool-less assistant messages in-run.
    m_in_run: usize,
    m_saw_tool: bool,
    m_buf: String,
    // Monologue part 2: trailing tool-less replies since the last resume.
    recent: VecDeque<String>,
    t_has_tool: bool,
    t_buf: String,
}

fn head(s: &str) -> String {
    s.chars().take(160).collect()
}

/// A tool result that is a "no" rather than a failure.
fn is_refusal(output: &str) -> bool {
    output.starts_with("denied by the user")
        || output.starts_with("blocked by the guardian")
        || output.starts_with(crate::tools::internals::OFF_LIMITS)
}

fn normalize_text(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl GuardDigest {
    fn reset_run(&mut self) {
        self.tokens = 0;
        self.pending.clear();
        self.ring.clear();
        self.refusals = 0;
        self.m_in_run = 0;
        self.m_saw_tool = false;
        self.m_buf.clear();
    }

    fn push_ring(&mut self, a: Action) {
        self.ring.push_back(a);
        while self.ring.len() > PING_PONG {
            self.ring.pop_front();
        }
    }

    fn push_recent(&mut self, s: String) {
        self.recent.push_back(s);
        while self.recent.len() > MONOLOGUE_REPEAT {
            self.recent.pop_front();
        }
    }

    pub fn observe(&mut self, ev: &SessionEvent) {
        match ev {
            SessionEvent::UserMessage { .. } => {
                self.reset_run();
                self.t_has_tool = false;
                self.t_buf.clear();
            }
            SessionEvent::Resumed => {
                self.reset_run();
                self.recent.clear();
                self.t_has_tool = false;
                self.t_buf.clear();
            }
            SessionEvent::ToolCallStarted {
                call, tool, args, ..
            } => {
                self.pending
                    .insert(call.0.clone(), format!("{tool} {args}"));
                self.m_saw_tool = true;
                self.m_in_run = 0;
                self.m_buf.clear();
                self.t_has_tool = true;
                self.recent.clear();
                self.t_buf.clear();
            }
            SessionEvent::ToolCallFinished {
                call, ok, output, ..
            } => {
                if !*ok && is_refusal(output) {
                    self.refusals += 1;
                }
                if let Some(a) = self.pending.remove(&call.0) {
                    self.push_ring(Action {
                        key: format!("{a}\n=> {output}"),
                        ok: *ok,
                        err: if *ok { String::new() } else { head(output) },
                    });
                }
            }
            SessionEvent::AssistantTextDelta { text, .. } => {
                self.m_buf.push_str(text);
                self.t_buf.push_str(text);
            }
            SessionEvent::AssistantMessageDone { .. } => {
                if !self.m_saw_tool && !self.m_buf.trim().is_empty() {
                    self.m_in_run += 1;
                } else {
                    self.m_in_run = 0;
                }
                self.m_saw_tool = false;
                self.m_buf.clear();

                if self.t_has_tool {
                    self.recent.clear();
                } else {
                    let norm = normalize_text(&self.t_buf);
                    if norm.is_empty() {
                        self.recent.clear();
                    } else {
                        self.push_recent(norm);
                    }
                }
                self.t_has_tool = false;
                self.t_buf.clear();
            }
            // A parent steering message is NOT a run start: it must not
            // reset the run (pending tool calls, ring and run tokens all
            // survive), or repeated steers could evade the spend cap and
            // in-flight finishes would lose their pending entry.
            SessionEvent::SteerReceived { .. } => {}
            SessionEvent::Usage { spend, .. } => {
                self.tokens = self
                    .tokens
                    .saturating_add(spend.input_tokens.saturating_add(spend.output_tokens));
            }
            _ => {}
        }
    }

    /// Why the run looks stuck, if it does (same verdicts as [`detect`]).
    pub fn detect(&self) -> Option<String> {
        if self.refusals >= REFUSALS {
            return Some(format!(
                "{REFUSALS} calls were refused in this run (denied, blocked or off limits) and it \
                 kept trying other ways"
            ));
        }
        let a = &self.ring;
        let n = a.len();
        if n >= REPEAT && a.iter().skip(n - REPEAT).all(|x| x.key == a[n - 1].key) {
            return Some(format!(
                "the same tool call and result repeated {REPEAT} times in a row"
            ));
        }
        if n >= ERROR_REPEAT {
            let t: Vec<&Action> = a.iter().skip(n - ERROR_REPEAT).collect();
            if t.iter().all(|x| !x.ok && x.err == t[0].err) {
                return Some(format!(
                    "the same error came back {ERROR_REPEAT} times in a row: {}",
                    t[0].err
                ));
            }
        }
        if n >= PING_PONG {
            let t: Vec<&Action> = a.iter().skip(n - PING_PONG).collect();
            if t[0].key != t[1].key && (0..PING_PONG).all(|i| t[i].key == t[i % 2].key) {
                return Some(format!(
                    "two actions alternating with no progress ({PING_PONG} steps)"
                ));
            }
        }
        if self.m_in_run >= MONOLOGUE_REPEAT {
            return Some(format!(
                "{MONOLOGUE_REPEAT} assistant monologues in a row with no tool progress"
            ));
        }
        if self.recent.len() >= MONOLOGUE_REPEAT {
            let tail: Vec<&String> = self
                .recent
                .iter()
                .skip(self.recent.len() - MONOLOGUE_REPEAT)
                .collect();
            if tail.iter().all(|t| *t == tail[0]) {
                return Some(format!(
                    "the same no-progress assistant reply repeated {MONOLOGUE_REPEAT} times in a row"
                ));
            }
        }
        None
    }

    /// Tokens (input + output) reported since the current run started.
    pub fn run_tokens(&self) -> u64 {
        self.tokens
    }
}

fn digest_of(events: &[(u64, SessionEvent)]) -> GuardDigest {
    let active = crate::state::active_view(events);
    let mut d = GuardDigest::default();
    for (_, e) in active.iter() {
        d.observe(e);
    }
    d
}

/// Why the run looks stuck, if it does.
pub fn detect(events: &[(u64, SessionEvent)]) -> Option<String> {
    digest_of(events).detect()
}

/// Tokens (input + output) reported since the current run started.
pub fn run_tokens(events: &[(u64, SessionEvent)]) -> u64 {
    digest_of(events).run_tokens()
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
                diff: String::new(),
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
            attachments: Vec::new(),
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
    fn repeated_refusals_pause_even_when_each_try_differs() {
        let outs = [
            "denied by the user",
            "off limits: running the `wot` command line. …",
            "blocked by the guardian: nope. …",
        ];
        let l = log((0..2)
            .map(|i| call(i, "bash", json!({"c":i}), false, outs[i]))
            .collect());
        assert!(detect(&l).is_none());
        let mut calls: Vec<_> = (0..3)
            .map(|i| call(i, "bash", json!({"c":i}), false, outs[i]))
            .collect();
        // Progress in between does not reset the count: it is per run.
        calls.insert(1, call(9, "read", json!({}), true, "fine"));
        assert!(detect(&log(calls)).unwrap().contains("refused"));
        // Ordinary failures are not refusals.
        let l = log((0..4)
            .map(|i| call(i, "bash", json!({"c":i}), false, &format!("exit {i}")))
            .collect());
        assert!(detect(&l).is_none());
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

    #[test]
    fn three_no_progress_monologues_in_run_are_detected() {
        let turn = TurnId::new();
        let evs = vec![
            (
                1,
                SessionEvent::UserMessage {
                    turn: turn.clone(),
                    text: "fix it".into(),
                    attachments: Vec::new(),
                },
            ),
            (
                2,
                SessionEvent::AssistantTextDelta {
                    turn: turn.clone(),
                    text: "Thinking step 1".into(),
                },
            ),
            (3, SessionEvent::AssistantMessageDone { turn: turn.clone() }),
            (
                4,
                SessionEvent::AssistantTextDelta {
                    turn: turn.clone(),
                    text: "Thinking step 2".into(),
                },
            ),
            (5, SessionEvent::AssistantMessageDone { turn: turn.clone() }),
            (
                6,
                SessionEvent::AssistantTextDelta {
                    turn: turn.clone(),
                    text: "Thinking step 3".into(),
                },
            ),
            (7, SessionEvent::AssistantMessageDone { turn }),
        ];
        assert!(detect(&evs).unwrap().contains("monologues"));
    }

    #[test]
    fn identical_repeated_replies_across_turns_are_detected_but_varied_chat_is_fine() {
        let mut evs = Vec::new();
        let mut seq = 1u64;
        for i in 0..3 {
            let turn = TurnId::new();
            evs.push((
                seq,
                SessionEvent::UserMessage {
                    turn: turn.clone(),
                    text: format!("q{i}"),
                    attachments: Vec::new(),
                },
            ));
            seq += 1;
            evs.push((
                seq,
                SessionEvent::AssistantTextDelta {
                    turn: turn.clone(),
                    text: "I cannot do that yet.".into(),
                },
            ));
            seq += 1;
            evs.push((seq, SessionEvent::AssistantMessageDone { turn }));
            seq += 1;
        }
        assert!(detect(&evs).unwrap().contains("repeated 3 times"));

        // Different conversational replies do not trip the detector.
        evs[4].1 = SessionEvent::AssistantTextDelta {
            turn: TurnId::new(),
            text: "Different answer".into(),
        };
        assert!(detect(&evs).is_none());
    }

    #[test]
    fn incremental_digest_matches_whole_log_detect() {
        // Feed the same fixtures event-by-event: the digest verdict and
        // run tokens must equal the whole-log fold at every prefix.
        let l = log((0..6)
            .map(|i| {
                if i % 2 == 0 {
                    call(i, "edit", json!({}), true, "a")
                } else {
                    call(i, "bash", json!({}), true, "b")
                }
            })
            .collect());
        let mut d = GuardDigest::default();
        for i in 0..=l.len() {
            assert_eq!(d.detect(), detect(&l[..i]), "prefix {i}");
            if i < l.len() {
                let (_, e) = &l[i];
                // Usage events interleaved by hand would change both
                // sides equally; here just fold the event itself.
                d.observe(e);
            }
        }
        assert_eq!(d.run_tokens(), run_tokens(&l));
    }
}
