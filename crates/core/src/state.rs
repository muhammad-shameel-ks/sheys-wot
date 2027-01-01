//! Pure folding of the event log into view state.

use std::collections::HashSet;

use wot_protocol::{
    BotId, CompactMethod, Message, Notice, PendingApproval, QueuedMessage, Role, SessionEvent,
    SessionId, SessionSnapshot, SessionStatus, SessionUsage, Spend, TodoStatus, TurnId,
};

/// Status after applying one event. Also used by the store to keep the
/// `sessions.status` column in step with the log.
pub fn next_status(current: SessionStatus, event: &SessionEvent) -> SessionStatus {
    use SessionEvent as E;
    match event {
        E::UserMessage { .. }
        | E::Resumed
        | E::SecretResolved { .. }
        | E::QuestionResolved { .. } => SessionStatus::Running,
        E::ApprovalRequested { .. } | E::SecretRequested { .. } | E::QuestionRequested { .. } => {
            SessionStatus::AwaitingApproval
        }
        // A card withdrawn after its turn ended leaves the session as it is.
        E::ApprovalResolved { .. } if current == SessionStatus::AwaitingApproval => {
            SessionStatus::Running
        }
        E::Paused { .. } => SessionStatus::Paused,
        // A steer mid-run changes no status: a running session stays
        // running, a paused one stays paused (steers are only appended
        // to running runs, but the fold stays total either way).
        E::SteerReceived { .. } => current,
        E::TurnCompleted { .. } | E::TurnFailed { .. } | E::Rewound { .. } => SessionStatus::Idle,
        _ => current,
    }
}

/// Whether a user-role message is an automatic report (background task, sub-agent, phone pairing),
/// not the user.
pub(crate) fn is_delivery(text: &str) -> bool {
    [
        "[Background task",
        "[Sub-agent",
        "[Phone pairing",
        "[Coding agent",
    ]
    .iter()
    .any(|p| text.starts_with(p))
}

/// Filter out events superseded by `SessionEvent::Rewound` entries, keeping chronological order.
pub fn active_events(events: &[(u64, SessionEvent)]) -> Vec<(u64, SessionEvent)> {
    active_view(events).into_owned()
}

/// Borrowing [`active_events`]: when the log has no `Rewound`, the input is
/// returned as-is (no per-event clones of strings/frames); only a log that
/// actually rewinds pays for the owned, filtered copy. Same output either way.
pub fn active_view(events: &[(u64, SessionEvent)]) -> std::borrow::Cow<'_, [(u64, SessionEvent)]> {
    if !events
        .iter()
        .any(|(_, e)| matches!(e, SessionEvent::Rewound { .. }))
    {
        return std::borrow::Cow::Borrowed(events);
    }
    let mut active: Vec<(u64, SessionEvent)> = Vec::with_capacity(events.len());
    for (seq, ev) in events {
        if let SessionEvent::Rewound { to_seq } = ev {
            active.retain(|(s, _)| *s <= *to_seq);
        } else {
            active.push((*seq, ev.clone()));
        }
    }
    std::borrow::Cow::Owned(active)
}

/// Fold events (oldest first, sequential 1..) into a snapshot.
pub fn fold<'a>(
    id: SessionId,
    bot: BotId,
    events: impl IntoIterator<Item = &'a SessionEvent>,
) -> SessionSnapshot {
    fold_numbered(id, bot, (1u64..).zip(events))
}

/// Fold numbered `(seq, event)` pairs (oldest first) into a snapshot, honoring `Rewound`.
/// No event timestamps are known here, so messages carry `ts_ms = 0`.
pub fn fold_numbered<'a>(
    id: SessionId,
    bot: BotId,
    events: impl IntoIterator<Item = (u64, &'a SessionEvent)>,
) -> SessionSnapshot {
    fold_numbered_timed(id, bot, events.into_iter().map(|(s, e)| (s, 0i64, e)))
}

/// Like [`fold_numbered`], but each event also carries its stored `ts_ms`
/// (the event log's append time). Message timestamps come from here: a user
/// message takes its event's ts; an assistant message takes the
/// turn-completed ts when its turn completed (its last delta's ts until
/// then, cleared back to 0 for turns that never completed), so snapshot
/// history can show run durations without a second source.
pub fn fold_numbered_timed<'a>(
    id: SessionId,
    bot: BotId,
    events: impl IntoIterator<Item = (u64, i64, &'a SessionEvent)>,
) -> SessionSnapshot {
    let mut snap = SessionSnapshot {
        id,
        bot,
        status: SessionStatus::Idle,
        messages: Vec::new(),
        pending_approvals: Vec::new(),
        spend: Spend::default(),
        usage: Some(SessionUsage::default()),
        notices: Vec::new(),
        queue: Vec::new(),
        pending_secrets: Vec::new(),
        pending_pairing: None,
        todos: Vec::new(),
        pending_questions: Vec::new(),
    };

    let mut active: Vec<(u64, i64, &'a SessionEvent)> = Vec::new();
    // Usage side-channel for `SessionUsage`: (seq, input+output, input)
    // per `Usage` event and the seqs that start a run (`UserMessage` /
    // `Resumed`, exactly `stuck::run_tokens`'s boundaries), both pruned
    // by `Rewound` alongside `active` so the derived run tokens match
    // `stuck::run_tokens` over the active log.
    let mut usage_marks: Vec<(u64, u64, u64)> = Vec::new();
    let mut run_starts: Vec<u64> = Vec::new();
    for (seq, ts_ms, ev) in events {
        snap.status = next_status(snap.status, ev);
        if matches!(ev, SessionEvent::UserMessage { .. } | SessionEvent::Resumed) {
            run_starts.push(seq);
        }
        match ev {
            SessionEvent::Usage { spend, .. } => {
                snap.spend.input_tokens =
                    snap.spend.input_tokens.saturating_add(spend.input_tokens);
                snap.spend.output_tokens =
                    snap.spend.output_tokens.saturating_add(spend.output_tokens);
                snap.spend.cached_tokens =
                    snap.spend.cached_tokens.saturating_add(spend.cached_tokens);
                snap.spend.cost_micro_usd = snap
                    .spend
                    .cost_micro_usd
                    .saturating_add(spend.cost_micro_usd);
                usage_marks.push((
                    seq,
                    spend.input_tokens.saturating_add(spend.output_tokens),
                    spend.input_tokens,
                ));
            }
            SessionEvent::MessageQueued {
                id,
                text,
                attachments,
            } => snap.queue.push(QueuedMessage {
                id: id.clone(),
                text: text.clone(),
                attachments: attachments.clone(),
            }),
            SessionEvent::MessageDequeued { id, .. } => snap.queue.retain(|q| &q.id != id),
            SessionEvent::Rewound { to_seq } => {
                active.retain(|(s, _, _)| *s <= *to_seq);
                usage_marks.retain(|(s, _, _)| *s <= *to_seq);
                run_starts.retain(|s| *s <= *to_seq);
            }
            _ => active.push((seq, ts_ms, ev)),
        }
    }

    let mut completed_turns: HashSet<TurnId> = HashSet::new();
    for (_, ts_ms, ev) in active {
        match ev {
            SessionEvent::UserMessage {
                turn,
                text,
                attachments,
            } => {
                // A finished list has served its purpose once the user moves on; an automatic
                // delivery is not the user. Clients mirror this rule.
                if !is_delivery(text) && snap.todos.iter().all(|t| t.status == TodoStatus::Done) {
                    snap.todos.clear();
                }
                snap.messages.push(Message {
                    turn: turn.clone(),
                    role: Role::User,
                    text: text.clone(),
                    ts_ms,
                    reactions: Vec::new(),
                    attachments: attachments.clone(),
                });
            }
            SessionEvent::TodosUpdated { todos } => snap.todos = todos.clone(),
            SessionEvent::MessageReacted { turn, emoji } => {
                if let Some(m) = snap
                    .messages
                    .iter_mut()
                    .find(|m| m.role == Role::User && &m.turn == turn)
                    && !m.reactions.contains(emoji)
                {
                    m.reactions.push(emoji.clone());
                }
            }
            SessionEvent::AssistantTextDelta { turn, text } => {
                match snap
                    .messages
                    .last_mut()
                    .filter(|m| m.role == Role::Assistant && &m.turn == turn)
                {
                    Some(m) => {
                        m.text.push_str(text);
                        if ts_ms != 0 {
                            m.ts_ms = ts_ms;
                        }
                    }
                    None => snap.messages.push(Message {
                        turn: turn.clone(),
                        role: Role::Assistant,
                        text: text.clone(),
                        ts_ms,
                        reactions: Vec::new(),
                        attachments: Vec::new(),
                    }),
                }
            }
            // A completed turn's duration ends here, not at its last text
            // delta: stamp the turn's last assistant message with this
            // event's ts so snapshot "Worked" matches the live meta.
            SessionEvent::TurnCompleted { turn } => {
                completed_turns.insert(turn.clone());
                if ts_ms != 0
                    && let Some(m) = snap
                        .messages
                        .iter_mut()
                        .rev()
                        .find(|m| m.role == Role::Assistant && &m.turn == turn)
                {
                    m.ts_ms = ts_ms;
                }
            }
            // A parent agent's mid-run steering message folds to a user
            // Message under its own unique turn (so desktop keys never
            // collide with the running turn), carrying the same framing
            // the history builder presents to the sub-agent. It is not a
            // run start (see `run_starts` above) and does not move status.
            SessionEvent::SteerReceived {
                turn,
                from_bot,
                text,
                ..
            } => snap.messages.push(Message {
                turn: turn.clone(),
                role: Role::User,
                text: crate::history::steer_text(from_bot, text),
                ts_ms,
                reactions: Vec::new(),
                attachments: Vec::new(),
            }),
            SessionEvent::SecretRequested { request } => snap.pending_secrets.push(request.clone()),
            SessionEvent::SecretResolved { id, .. } => snap.pending_secrets.retain(|r| &r.id != id),
            SessionEvent::QuestionRequested { question } => {
                snap.pending_questions.push(question.clone());
            }
            SessionEvent::QuestionResolved { id, .. } => {
                snap.pending_questions.retain(|q| &q.id != id);
            }
            SessionEvent::PairingRequested { request } => {
                snap.pending_pairing = Some(request.clone());
            }
            SessionEvent::PairingResolved { id, outcome, phone } => {
                snap.pending_pairing.take_if(|p| &p.id == id);
                snap.notices.push(Notice {
                    at_message: snap.messages.len() as u32,
                    kind: "pairing".into(),
                    title: match phone {
                        Some(phone) => format!("Paired with {phone}"),
                        None => format!("Phone pairing {outcome}"),
                    },
                    detail: String::new(),
                });
            }
            SessionEvent::ApprovalRequested { approval } => {
                snap.pending_approvals
                    .push(PendingApproval { ..approval.clone() });
            }
            SessionEvent::ApprovalResolved { approval, .. } => {
                snap.pending_approvals.retain(|p| &p.id != approval);
            }
            SessionEvent::ToolCallStarted { tool, .. } => {
                if let Some(u) = snap.usage.as_mut() {
                    u.tool_calls = u.tool_calls.saturating_add(1);
                    if tool == "skill" {
                        u.skill_calls = u.skill_calls.saturating_add(1);
                    }
                    if let Some(srv) = mcp_server_of(tool) {
                        u.mcp_calls = u.mcp_calls.saturating_add(1);
                        if !u.mcp_servers.iter().any(|x| x == srv) {
                            u.mcp_servers.push(srv.to_string());
                        }
                    }
                }
            }
            SessionEvent::Compacted {
                method,
                summary,
                tokens_before,
                tokens_after,
                manual,
                saved_memories,
                ..
            } => {
                if let Some(u) = snap.usage.as_mut() {
                    let saved = tokens_before.saturating_sub(*tokens_after);
                    u.compaction_saved_total =
                        Some(u.compaction_saved_total.unwrap_or(0).saturating_add(saved));
                    u.compaction_last_before = Some(*tokens_before);
                    u.compaction_last_after = Some(*tokens_after);
                }
                snap.notices.push(Notice {
                    at_message: snap.messages.len() as u32,
                    kind: "compacted".into(),
                    title: format!(
                        "Compacted ({}{}): {} → {} tokens{}",
                        match method {
                            CompactMethod::Remote => "provider",
                            CompactMethod::Snap => "snap",
                            CompactMethod::Summary => "summary",
                        },
                        if *manual { ", manual" } else { "" },
                        tokens_before,
                        tokens_after,
                        if *saved_memories > 0 {
                            format!(" · saved {saved_memories} to memory")
                        } else {
                            String::new()
                        }
                    ),
                    detail: summary.clone(),
                });
            }
            // Both compaction tiers free context: `Shaken` savings count
            // toward the panel's compaction-saved total and can be the
            // most recent pair, exactly like `Compacted` above. This arm
            // runs over the active (post-rewind) log, so rewound-away
            // shakes are excluded like rewound compactions.
            SessionEvent::Shaken {
                tokens_before,
                tokens_after,
                ..
            } => {
                if let Some(u) = snap.usage.as_mut() {
                    let saved = tokens_before.saturating_sub(*tokens_after);
                    u.compaction_saved_total =
                        Some(u.compaction_saved_total.unwrap_or(0).saturating_add(saved));
                    u.compaction_last_before = Some(*tokens_before);
                    u.compaction_last_after = Some(*tokens_after);
                }
            }
            SessionEvent::MediaDropped {
                model,
                kinds,
                reason,
                ..
            } => snap.notices.push(Notice {
                at_message: snap.messages.len() as u32,
                kind: "media_dropped".into(),
                title: format!("Left out {} for {model}", kinds.join(", ")),
                detail: reason.clone(),
            }),
            SessionEvent::SkillLearned {
                name,
                kind,
                scope,
                reason,
                ..
            } => snap.notices.push(Notice {
                at_message: snap.messages.len() as u32,
                kind: "skill_learned".into(),
                title: format!(
                    "{} skill {name} ({scope})",
                    if kind == "create" {
                        "Learned"
                    } else {
                        "Improved"
                    }
                ),
                detail: reason.clone(),
            }),
            _ => {}
        }
    }
    // Assistant timestamps exist only for completed turns (their
    // completion ts): a running/failed/paused turn's last-delta ts would
    // let a client render a finished "Worked" meta for unfinished work.
    for m in &mut snap.messages {
        if m.role == Role::Assistant && !completed_turns.contains(&m.turn) {
            m.ts_ms = 0;
        }
    }
    // Run tokens + context fallback from the pruned side-channel: the
    // run is everything after the last active run-start (matching
    // `stuck::run_tokens`); the context fallback is the last active
    // `Usage` report's input size (the daemon replaces it with its
    // system+events estimate when it can).
    if let Some(u) = snap.usage.as_mut() {
        let last_start = run_starts.last().copied().unwrap_or(0);
        u.run_tokens = usage_marks
            .iter()
            .filter(|(s, _, _)| *s > last_start)
            .fold(0u64, |acc, (_, t, _)| acc.saturating_add(*t));
        if u.context_tokens.is_none()
            && let Some((_, _, input)) = usage_marks.last()
            && *input > 0
        {
            u.context_tokens = Some(*input);
        }
    }
    snap
}

/// MCP server name from a tool name `mcp__<server>__<tool>`.
fn mcp_server_of(tool: &str) -> Option<&str> {
    let srv = tool.strip_prefix("mcp__")?.split("__").next()?;
    if srv.is_empty() { None } else { Some(srv) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wot_protocol::{ApprovalId, ToolCallId, TurnId};

    #[test]
    fn active_view_borrows_without_a_rewind_and_filters_with_one() {
        let t = TurnId::new();
        let ev = |text: &str| SessionEvent::UserMessage {
            turn: t.clone(),
            text: text.into(),
            attachments: Vec::new(),
        };
        let plain = vec![(1, ev("a")), (2, ev("b"))];
        match active_view(&plain) {
            std::borrow::Cow::Borrowed(slice) => {
                assert!(std::ptr::eq(slice, plain.as_slice()), "no clones made")
            }
            std::borrow::Cow::Owned(_) => panic!("expected a borrowed view"),
        }

        let rewound = vec![
            (1, ev("keep")),
            (2, ev("drop")),
            (3, SessionEvent::Rewound { to_seq: 1 }),
            (4, ev("after")),
        ];
        let view = active_view(&rewound);
        let seqs: Vec<u64> = view.iter().map(|(s, _)| *s).collect();
        assert_eq!(seqs, [1, 4]);
        assert_eq!(view.as_ref(), active_events(&rewound).as_slice());
    }

    #[test]
    fn folds_a_turn() {
        let turn = TurnId::new();
        let approval = PendingApproval {
            id: ApprovalId::new(),
            turn: turn.clone(),
            call: ToolCallId::new(),
            tool: "bash".into(),
            summary: "ls".into(),
            session_approvable: true,
            session_pattern: Some("cargo test".into()),
        };
        let events = vec![
            SessionEvent::UserMessage {
                turn: turn.clone(),
                text: "hi".into(),
                attachments: Vec::new(),
            },
            SessionEvent::AssistantTextDelta {
                turn: turn.clone(),
                text: "hel".into(),
            },
            SessionEvent::AssistantTextDelta {
                turn: turn.clone(),
                text: "lo".into(),
            },
            SessionEvent::ApprovalRequested {
                approval: approval.clone(),
            },
        ];
        let snap = fold(SessionId::new(), BotId("b".into()), &events);
        assert_eq!(snap.messages.len(), 2);
        assert_eq!(snap.messages[1].text, "hello");
        assert_eq!(snap.status, SessionStatus::AwaitingApproval);
        assert_eq!(snap.pending_approvals.len(), 1);
        assert_eq!(
            snap.pending_approvals[0].session_pattern.as_deref(),
            Some("cargo test"),
            "the snapshot fold round-trips the display pattern"
        );

        let mut events = events;
        events.push(SessionEvent::ApprovalResolved {
            approval: approval.id,
            approved: true,
        });
        events.push(SessionEvent::Usage {
            turn: turn.clone(),
            spend: Spend {
                input_tokens: 10,
                output_tokens: 5,
                cached_tokens: 0,
                cost_micro_usd: 3,
            },
        });
        events.push(SessionEvent::TurnCompleted { turn });
        let snap = fold(SessionId::new(), BotId("b".into()), &events);
        assert!(snap.pending_approvals.is_empty());
        assert_eq!(snap.status, SessionStatus::Idle);
        assert_eq!(snap.spend.input_tokens, 10);
    }

    #[test]
    fn fold_computes_usage_counters_run_tokens_and_compaction_savings() {
        let t1 = TurnId::new();
        let t2 = TurnId::new();
        let started = |turn: &TurnId, tool: &str| SessionEvent::ToolCallStarted {
            turn: turn.clone(),
            call: ToolCallId::new(),
            tool: tool.into(),
            args: serde_json::Value::Null,
        };
        let usage = |turn: &TurnId, input: u64, output: u64| SessionEvent::Usage {
            turn: turn.clone(),
            spend: Spend {
                input_tokens: input,
                output_tokens: output,
                cached_tokens: 0,
                cost_micro_usd: 0,
            },
        };
        let events = vec![
            SessionEvent::UserMessage {
                turn: t1.clone(),
                text: "one".into(),
                attachments: Vec::new(),
            },
            started(&t1, "bash"),
            started(&t1, "skill"),
            started(&t1, "mcp__github__search"),
            started(&t1, "mcp__figma__get"),
            started(&t1, "mcp__github__get_file"),
            usage(&t1, 100, 50),
            SessionEvent::Compacted {
                method: CompactMethod::Summary,
                summary: "s".into(),
                first_kept_seq: 1,
                tokens_before: 1000,
                tokens_after: 250,
                files_read: vec![],
                files_modified: vec![],
                frames: vec![],
                archive: String::new(),
                saved_memories: 0,
                focus: None,
                manual: false,
            },
            SessionEvent::UserMessage {
                turn: t2.clone(),
                text: "two".into(),
                attachments: Vec::new(),
            },
            usage(&t2, 40, 10),
            usage(&t2, 60, 5),
        ];
        let snap = fold(SessionId::new(), BotId("b".into()), &events);
        let u = snap.usage.expect("fold always records usage");
        assert_eq!(u.tool_calls, 5);
        assert_eq!(u.skill_calls, 1);
        assert_eq!(u.mcp_calls, 3);
        assert_eq!(u.mcp_servers, ["github", "figma"]);
        assert_eq!(u.compaction_saved_total, Some(750));
        assert_eq!(u.compaction_last_before, Some(1000));
        assert_eq!(u.compaction_last_after, Some(250));
        // Second run only: (40+10) + (60+5); first run's 150 excluded.
        assert_eq!(u.run_tokens, 115);
        // Context fallback: last Usage report's input size.
        assert_eq!(u.context_tokens, Some(60));
        // Daemon enrichment fields stay unset in the pure fold.
        assert_eq!(u.window, None);
        assert_eq!(u.guard_cap, None);
    }

    #[test]
    fn fold_compaction_savings_sum_compacted_and_shaken_and_respect_rewind() {
        let t = TurnId::new();
        let compacted = |before: u64, after: u64| SessionEvent::Compacted {
            method: CompactMethod::Summary,
            summary: "s".into(),
            first_kept_seq: 1,
            tokens_before: before,
            tokens_after: after,
            files_read: vec![],
            files_modified: vec![],
            frames: vec![],
            archive: String::new(),
            saved_memories: 0,
            focus: None,
            manual: false,
        };
        let shaken = |before: u64, after: u64| SessionEvent::Shaken {
            calls: vec![ToolCallId::new()],
            tokens_before: before,
            tokens_after: after,
        };
        let numbered = |events: &[(u64, SessionEvent)]| {
            fold_numbered(
                SessionId::new(),
                BotId("b".into()),
                events.iter().map(|(s, e)| (*s, e)),
            )
            .usage
            .expect("fold always records usage")
        };
        let log: Vec<(u64, SessionEvent)> = vec![
            (
                1,
                SessionEvent::UserMessage {
                    turn: t.clone(),
                    text: "hi".into(),
                    attachments: Vec::new(),
                },
            ),
            (2, compacted(1000, 250)),  // saves 750
            (3, shaken(500, 300)),      // saves 200
            (4, compacted(2000, 1000)), // saves 1000, most recent pair
        ];
        let u = numbered(&log);
        assert_eq!(u.compaction_saved_total, Some(1950), "both tiers summed");
        assert_eq!(u.compaction_last_before, Some(2000));
        assert_eq!(u.compaction_last_after, Some(1000));

        // Rewind past the seq-4 compaction: total/last fall back to the
        // shaken pair (the most recent remaining tier event).
        let mut rewound = log;
        rewound.push((5, SessionEvent::Rewound { to_seq: 3 }));
        let u = numbered(&rewound);
        assert_eq!(
            u.compaction_saved_total,
            Some(950),
            "750 + 200, seq 4 excluded"
        );
        assert_eq!(
            u.compaction_last_before,
            Some(500),
            "last is the shaken pair"
        );
        assert_eq!(u.compaction_last_after, Some(300));
    }

    #[test]
    fn folds_reactions_deduped_in_order_on_the_user_message() {
        let t = TurnId::new();
        let other = TurnId::new();
        let events = vec![
            SessionEvent::UserMessage {
                turn: t.clone(),
                text: "hi".into(),
                attachments: Vec::new(),
            },
            SessionEvent::MessageReacted {
                turn: t.clone(),
                emoji: "👍".into(),
            },
            SessionEvent::MessageReacted {
                turn: t.clone(),
                emoji: "👍".into(),
            },
            SessionEvent::MessageReacted {
                turn: t.clone(),
                emoji: "❤️".into(),
            },
            SessionEvent::MessageReacted {
                turn: other,
                emoji: "🔥".into(),
            },
        ];
        let snap = fold(SessionId::new(), BotId("b".into()), &events);
        assert_eq!(snap.messages[0].reactions, ["👍", "❤️"]);
    }

    #[test]
    fn rewound_hides_undone_messages_but_preserves_spend() {
        let t1 = TurnId::new();
        let t2 = TurnId::new();
        let t3 = TurnId::new();
        let events = vec![
            (
                1,
                SessionEvent::UserMessage {
                    turn: t1.clone(),
                    text: "first".into(),
                    attachments: Vec::new(),
                },
            ),
            (
                2,
                SessionEvent::AssistantTextDelta {
                    turn: t1.clone(),
                    text: "one".into(),
                },
            ),
            (3, SessionEvent::TurnCompleted { turn: t1 }),
            (
                4,
                SessionEvent::UserMessage {
                    turn: t2.clone(),
                    text: "wrong".into(),
                    attachments: Vec::new(),
                },
            ),
            (
                5,
                SessionEvent::Usage {
                    turn: t2.clone(),
                    spend: Spend {
                        input_tokens: 42,
                        output_tokens: 7,
                        cached_tokens: 0,
                        cost_micro_usd: 1,
                    },
                },
            ),
            (
                6,
                SessionEvent::AssistantTextDelta {
                    turn: t2.clone(),
                    text: "bad".into(),
                },
            ),
            (7, SessionEvent::TurnCompleted { turn: t2 }),
            (8, SessionEvent::Rewound { to_seq: 3 }),
            (
                9,
                SessionEvent::UserMessage {
                    turn: t3.clone(),
                    text: "right".into(),
                    attachments: Vec::new(),
                },
            ),
            (
                10,
                SessionEvent::AssistantTextDelta {
                    turn: t3,
                    text: "good".into(),
                },
            ),
        ];
        let snap = fold_numbered(
            SessionId::new(),
            BotId("b".into()),
            events.iter().map(|(s, e)| (*s, e)),
        );
        let texts: Vec<_> = snap.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["first", "one", "right", "good"]);
        assert_eq!(snap.spend.input_tokens, 42);
    }

    #[test]
    fn timed_fold_stamps_messages_and_completion() {
        let t = TurnId::new();
        let events = [
            (
                1,
                1_000i64,
                SessionEvent::UserMessage {
                    turn: t.clone(),
                    text: "hi".into(),
                    attachments: Vec::new(),
                },
            ),
            (
                2,
                3_000,
                SessionEvent::AssistantTextDelta {
                    turn: t.clone(),
                    text: "hel".into(),
                },
            ),
            (
                3,
                5_000,
                SessionEvent::AssistantTextDelta {
                    turn: t.clone(),
                    text: "lo".into(),
                },
            ),
            (4, 15_000, SessionEvent::TurnCompleted { turn: t }),
        ];
        let snap = fold_numbered_timed(
            SessionId::new(),
            BotId("b".into()),
            events.iter().map(|(s, ts, e)| (*s, *ts, e)),
        );
        assert_eq!(snap.messages[0].ts_ms, 1_000);
        // Latest delta wins until completion, then the completion ts:
        // 15000 - 1000 is the run duration a snapshot client displays.
        assert_eq!(snap.messages[1].ts_ms, 15_000);
        assert_eq!(snap.messages[1].text, "hello");

        // A turn that never completed keeps no assistant ts, so no
        // finished "Worked" meta can be derived for it.
        let t2 = TurnId::new();
        let open = [
            (
                1,
                2_000i64,
                SessionEvent::UserMessage {
                    turn: t2.clone(),
                    text: "hi".into(),
                    attachments: Vec::new(),
                },
            ),
            (
                2,
                9_000,
                SessionEvent::AssistantTextDelta {
                    turn: t2,
                    text: "partial".into(),
                },
            ),
        ];
        let snap = fold_numbered_timed(
            SessionId::new(),
            BotId("b".into()),
            open.iter().map(|(s, ts, e)| (*s, *ts, e)),
        );
        assert_eq!(snap.messages[0].ts_ms, 2_000);
        assert_eq!(snap.messages[1].ts_ms, 0);

        // The untimed fold (old callers) stamps nothing.
        let plain = fold_numbered(
            SessionId::new(),
            BotId("b".into()),
            events.iter().map(|(s, _, e)| (*s, e)),
        );
        assert!(plain.messages.iter().all(|m| m.ts_ms == 0));
    }
}
