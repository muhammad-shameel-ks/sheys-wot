//! `Op::WorkTool`: a coding agent calling its wot tools. The MCP process is only a pipe; who is
//! asking, and whether the user has to agree, is decided here.

use std::sync::Arc;

use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;
use wot_core::agent::Approver;
use wot_core::work::tools::{self, Call, Caller, Plan, WorkDoor};
use wot_protocol::{
    ApprovalDecision, ApprovalId, PendingApproval, SessionEvent, ToolCallId, TurnId,
};

use crate::Daemon;

/// The Work runtime, as the two doors see it. `None` until one is connected.
pub(crate) fn door(daemon: &Daemon) -> Option<Arc<dyn WorkDoor>> {
    daemon.work_door.get().cloned()
}

/// The agent behind `token` right now.
pub(crate) fn caller(daemon: &Daemon, token: &str) -> Option<Caller> {
    door(daemon)?.caller_for_token(token)
}

/// Run one call. `gone` fires when the agent's connection ends, which withdraws a waiting card.
pub(crate) async fn handle(
    daemon: &Arc<Daemon>,
    token: &str,
    name: &str,
    args: Value,
    gone: CancellationToken,
) -> Result<String, String> {
    let (Some(host), Some(caller)) = (door(daemon), caller(daemon, token)) else {
        return Err("this agent is no longer part of Work".into());
    };
    match tools::parse(name, &args)? {
        Call::Start(args) => {
            let plan = tools::plan(host.as_ref(), &caller, *args).await?;
            if plan.needs_approval(caller.mode) {
                approve(daemon, &caller, &plan, gone).await?;
            }
            tools::start(host.as_ref(), &caller, plan).await
        }
        call => tools::run(host.as_ref(), &caller, call).await,
    }
}

/// A card in the calling agent's own session, kept in its log so every client sees it.
async fn approve(
    daemon: &Arc<Daemon>,
    caller: &Caller,
    plan: &Plan,
    gone: CancellationToken,
) -> Result<(), String> {
    let pending = PendingApproval {
        id: ApprovalId::new(),
        turn: TurnId::new(),
        call: ToolCallId::new(),
        tool: "work".into(),
        summary: plan.card(),
        session_approvable: false,
        session_pattern: None,
    };
    let journal = daemon.journal();
    let log = |event: &SessionEvent| {
        journal
            .append(&caller.session, event, None)
            .map_err(|e| format!("could not ask the user: {e}"))
    };
    let mut events = journal.subscribe();
    log(&SessionEvent::ApprovalRequested {
        approval: pending.clone(),
    })?;
    // A card nobody is waiting behind any more must not start anything later.
    let turn_over = async {
        loop {
            match events.recv().await {
                Ok(c) if c.session == caller.session => {
                    if matches!(
                        c.event,
                        SessionEvent::TurnCompleted { .. }
                            | SessionEvent::TurnFailed { .. }
                            | SessionEvent::Paused { .. }
                    ) {
                        return;
                    }
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    };
    let decision = tokio::select! {
        biased;
        _ = gone.cancelled() => None,
        _ = turn_over => None,
        d = daemon.approvals.decide(&pending) => Some(d),
    };
    let approved = decision.is_some_and(|d| d != ApprovalDecision::Deny);
    log(&SessionEvent::ApprovalResolved {
        approval: pending.id,
        approved,
    })?;
    match decision {
        Some(_) if approved => Ok(()),
        Some(_) => Err("the user denied it: do not try again, do the work yourself or stop".into()),
        None => Err("the request was withdrawn before the user answered".into()),
    }
}
