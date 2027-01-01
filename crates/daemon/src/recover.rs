//! Startup recovery: close out turns that were running when a previous daemon died.

use wot_core::journal::Journal;
use wot_core::store::StoreError;
use wot_protocol::{SessionEvent, SessionStatus, TurnId};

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
        let turn = snapshot
            .messages
            .last()
            .map(|m| m.turn.clone())
            .unwrap_or_else(TurnId::new);
        journal.append(
            &summary.id,
            &SessionEvent::TurnFailed {
                turn,
                message: "interrupted: the daemon restarted".into(),
            },
            None,
        )?;
        repaired += 1;
    }
    Ok(repaired)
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
