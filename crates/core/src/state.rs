//! Pure folding of the event log into view state.

use wot_protocol::{
    BotId, CompactMethod, Message, Notice, PendingApproval, QueuedMessage, Role, SessionEvent,
    SessionId, SessionSnapshot, SessionStatus, Spend,
};

/// Status after applying one event. Also used by the store to keep the
/// `sessions.status` column in step with the log.
pub fn next_status(current: SessionStatus, event: &SessionEvent) -> SessionStatus {
    use SessionEvent as E;
    match event {
        E::UserMessage { .. }
        | E::Resumed
        | E::ApprovalResolved { .. }
        | E::SecretResolved { .. } => SessionStatus::Running,
        E::ApprovalRequested { .. } | E::SecretRequested { .. } => SessionStatus::AwaitingApproval,
        E::Paused { .. } => SessionStatus::Paused,
        E::TurnCompleted { .. } | E::TurnFailed { .. } | E::Rewound { .. } => SessionStatus::Idle,
        _ => current,
    }
}

/// Filter out events superseded by `SessionEvent::Rewound` entries, keeping chronological order.
pub fn active_events(events: &[(u64, SessionEvent)]) -> Vec<(u64, SessionEvent)> {
    let mut active: Vec<(u64, SessionEvent)> = Vec::with_capacity(events.len());
    for (seq, ev) in events {
        if let SessionEvent::Rewound { to_seq } = ev {
            active.retain(|(s, _)| *s <= *to_seq);
        } else {
            active.push((*seq, ev.clone()));
        }
    }
    active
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
pub fn fold_numbered<'a>(
    id: SessionId,
    bot: BotId,
    events: impl IntoIterator<Item = (u64, &'a SessionEvent)>,
) -> SessionSnapshot {
    let mut snap = SessionSnapshot {
        id,
        bot,
        status: SessionStatus::Idle,
        messages: Vec::new(),
        pending_approvals: Vec::new(),
        spend: Spend::default(),
        notices: Vec::new(),
        queue: Vec::new(),
        pending_secrets: Vec::new(),
    };

    let mut active: Vec<(u64, &'a SessionEvent)> = Vec::new();
    for (seq, ev) in events {
        snap.status = next_status(snap.status, ev);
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
            }
            SessionEvent::MessageQueued { id, text } => snap.queue.push(QueuedMessage {
                id: id.clone(),
                text: text.clone(),
            }),
            SessionEvent::MessageDequeued { id, .. } => snap.queue.retain(|q| &q.id != id),
            SessionEvent::Rewound { to_seq } => {
                active.retain(|(s, _)| *s <= *to_seq);
            }
            _ => active.push((seq, ev)),
        }
    }

    for (_, ev) in active {
        match ev {
            SessionEvent::UserMessage { turn, text } => snap.messages.push(Message {
                turn: turn.clone(),
                role: Role::User,
                text: text.clone(),
            }),
            SessionEvent::AssistantTextDelta { turn, text } => {
                match snap
                    .messages
                    .last_mut()
                    .filter(|m| m.role == Role::Assistant && &m.turn == turn)
                {
                    Some(m) => m.text.push_str(text),
                    None => snap.messages.push(Message {
                        turn: turn.clone(),
                        role: Role::Assistant,
                        text: text.clone(),
                    }),
                }
            }
            SessionEvent::SecretRequested { request } => snap.pending_secrets.push(request.clone()),
            SessionEvent::SecretResolved { id, .. } => snap.pending_secrets.retain(|r| &r.id != id),
            SessionEvent::ApprovalRequested { approval } => {
                snap.pending_approvals
                    .push(PendingApproval { ..approval.clone() });
            }
            SessionEvent::ApprovalResolved { approval, .. } => {
                snap.pending_approvals.retain(|p| &p.id != approval);
            }
            SessionEvent::Compacted {
                method,
                summary,
                tokens_before,
                tokens_after,
                manual,
                saved_memories,
                ..
            } => snap.notices.push(Notice {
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
    snap
}

#[cfg(test)]
mod tests {
    use super::*;
    use wot_protocol::{ApprovalId, ToolCallId, TurnId};

    #[test]
    fn folds_a_turn() {
        let turn = TurnId::new();
        let approval = PendingApproval {
            id: ApprovalId::new(),
            turn: turn.clone(),
            call: ToolCallId::new(),
            tool: "bash".into(),
            summary: "ls".into(),
        };
        let events = vec![
            SessionEvent::UserMessage {
                turn: turn.clone(),
                text: "hi".into(),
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
}
