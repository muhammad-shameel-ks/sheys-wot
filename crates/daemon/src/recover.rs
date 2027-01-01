//! Startup recovery: close out turns that were running when a previous daemon died.

use wot_core::journal::Journal;
use wot_core::store::StoreError;
use wot_protocol::{KIND_WORK, SessionEvent, SessionId, SessionStatus, TurnId};

use crate::work::runtime::{End, report};

/// For every session left `Running` or `AwaitingApproval`: deny its pending approvals
/// and record the turn as failed. Orphaned tool calls are closed when the history is
/// next rebuilt. Returns how many sessions were repaired.
pub fn recover_interrupted(journal: &Journal) -> Result<usize, StoreError> {
    // Sub-agent and script runs cannot finish after a restart.
    let _ = journal
        .store()
        .fail_orphaned_runs(wot_core::memory::now_ms());
    let mut repaired = 0;
    for summary in journal.store().list_sessions()? {
        if !matches!(
            summary.status,
            SessionStatus::Running | SessionStatus::AwaitingApproval
        ) {
            continue;
        }
        let (snapshot, _) = journal.store().snapshot(&summary.id)?;
        for approval in snapshot.pending_approvals {
            journal.append(
                &summary.id,
                &SessionEvent::ApprovalResolved {
                    approval: approval.id,
                    approved: false,
                },
                None,
            )?;
        }
        for req in snapshot.pending_secrets {
            journal.append(
                &summary.id,
                &SessionEvent::SecretResolved {
                    id: req.id,
                    stored: false,
                },
                None,
            )?;
        }
        for question in snapshot.pending_questions {
            journal.append(
                &summary.id,
                &SessionEvent::QuestionResolved {
                    id: question.id,
                    answers: None,
                },
                None,
            )?;
        }
        let turn = snapshot
            .messages
            .last()
            .map(|m| m.turn.clone())
            .unwrap_or_else(TurnId::new);
        let mut message = "interrupted: the daemon restarted";
        if summary.kind.as_deref() == Some(KIND_WORK) {
            message = "interrupted: the daemon restarted. Send a message to continue.";
            close_work_turn(journal, &summary.id, &turn, message)?;
        }
        journal.append(
            &summary.id,
            &SessionEvent::TurnFailed {
                turn,
                message: message.into(),
            },
            None,
        )?;
        repaired += 1;
    }
    Ok(repaired)
}

/// A coding agent's log is never rebuilt for a model, so its open tool calls are closed here;
/// and whoever started it is told.
fn close_work_turn(
    journal: &Journal,
    session: &SessionId,
    turn: &TurnId,
    message: &str,
) -> Result<(), StoreError> {
    let mut open = Vec::new();
    for (_, event) in journal.store().events_since(session, 0)? {
        match event {
            SessionEvent::ToolCallStarted { turn, call, .. } => open.push((turn, call)),
            SessionEvent::ToolCallFinished { call, .. } => open.retain(|(_, c)| *c != call),
            _ => {}
        }
    }
    for (turn, call) in open {
        journal.append(
            session,
            &SessionEvent::ToolCallFinished {
                turn,
                call,
                ok: false,
                output: "interrupted".into(),
                diff: String::new(),
            },
            None,
        )?;
    }
    let store = journal.store();
    store.set_work_error(session, Some(message))?;
    if let Some(row) = store.work_agent(session)?
        && let Some(r) = report(store, &row, turn, &End::Failed(message.into()))
    {
        store.add_work_report(&r)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wot_core::store::Store;
    use wot_protocol::{ApprovalId, BotId, PendingApproval, ToolCallId};

    #[test]
    fn repairs_running_sessions_and_leaves_others_alone() {
        let j = Journal::new(Store::open_in_memory().unwrap());
        let bot = BotId("b".into());
        let turn = TurnId::new();

        let stuck = j.store().create_session(&bot, None).unwrap();
        j.append(
            &stuck,
            &SessionEvent::UserMessage {
                turn: turn.clone(),
                text: "x".into(),
                attachments: Vec::new(),
            },
            None,
        )
        .unwrap();
        j.append(
            &stuck,
            &SessionEvent::ApprovalRequested {
                approval: PendingApproval {
                    id: ApprovalId::new(),
                    turn: turn.clone(),
                    call: ToolCallId::new(),
                    tool: "bash".into(),
                    summary: "rm -rf".into(),
                    session_approvable: true,
                    session_pattern: Some("rm -rf".into()),
                },
            },
            None,
        )
        .unwrap();

        let idle = j.store().create_session(&bot, None).unwrap();
        let paused = j.store().create_session(&bot, None).unwrap();
        j.append(
            &paused,
            &SessionEvent::Paused {
                reason: wot_protocol::PauseReason::User,
            },
            None,
        )
        .unwrap();

        assert_eq!(recover_interrupted(&j).unwrap(), 1);
        let (snap, _) = j.store().snapshot(&stuck).unwrap();
        assert_eq!(snap.status, SessionStatus::Idle);
        assert!(snap.pending_approvals.is_empty());
        assert_eq!(
            j.store().snapshot(&idle).unwrap().0.status,
            SessionStatus::Idle
        );
        assert_eq!(
            j.store().snapshot(&paused).unwrap().0.status,
            SessionStatus::Paused
        );

        // Running it again changes nothing.
        assert_eq!(recover_interrupted(&j).unwrap(), 0);
    }
}
