//! Bridges the agent's `Approver` to `Op::Approve` messages from any client.
//!
//! The agent appends `ApprovalRequested` to the log *before* it starts waiting, so a
//! fast client can answer before `decide` has registered. Early answers are buffered.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use tokio::sync::oneshot;
use wot_core::agent::Approver;
use wot_protocol::{ApprovalDecision, ApprovalId, PendingApproval};

/// Cap on answers buffered for approvals nobody is waiting on (junk-flood guard).
const MAX_EARLY: usize = 256;

#[derive(Default)]
struct Inner {
    waiting: HashMap<ApprovalId, oneshot::Sender<ApprovalDecision>>,
    early: HashMap<ApprovalId, ApprovalDecision>,
}

#[derive(Default)]
pub struct ApprovalHub {
    inner: Arc<Mutex<Inner>>,
}

/// Removes the waiter if `decide` is dropped (turn cancelled) before an answer arrives.
struct WaitGuard {
    inner: Arc<Mutex<Inner>>,
    id: ApprovalId,
}

impl Drop for WaitGuard {
    fn drop(&mut self) {
        self.inner
            .lock()
            .expect("approval hub poisoned")
            .waiting
            .remove(&self.id);
    }
}

impl ApprovalHub {
    /// Deliver a client's answer. Unknown ids are buffered briefly (see module docs).
    /// Returns true when a live waiter received it; false when buffered
    /// (no waiter right now — the daemon uses this to resolve approvals
    /// orphaned in the log by a cancelled turn).
    pub fn resolve(&self, id: &ApprovalId, decision: ApprovalDecision) -> bool {
        let mut g = self.inner.lock().expect("approval hub poisoned");
        match g.waiting.remove(id) {
            Some(tx) => {
                let _ = tx.send(decision);
                true
            }
            None if g.early.len() < MAX_EARLY => {
                g.early.insert(id.clone(), decision);
                false
            }
            None => false,
        }
    }

    /// Debug reset: deny every waiter and forget buffered early answers.
    pub fn cancel_all(&self) {
        let mut g = self.inner.lock().expect("approval hub poisoned");
        for (_, tx) in g.waiting.drain() {
            let _ = tx.send(ApprovalDecision::Deny);
        }
        g.early.clear();
    }

    pub fn waiting(&self) -> usize {
        self.inner
            .lock()
            .expect("approval hub poisoned")
            .waiting
            .len()
    }
}

impl Approver for ApprovalHub {
    fn decide<'a>(&'a self, approval: &'a PendingApproval) -> BoxFuture<'a, ApprovalDecision> {
        Box::pin(async move {
            let rx = {
                let mut g = self.inner.lock().expect("approval hub poisoned");
                if let Some(d) = g.early.remove(&approval.id) {
                    return d;
                }
                let (tx, rx) = oneshot::channel();
                g.waiting.insert(approval.id.clone(), tx);
                rx
            };
            let _guard = WaitGuard {
                inner: self.inner.clone(),
                id: approval.id.clone(),
            };
            rx.await.unwrap_or(ApprovalDecision::Deny)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wot_protocol::{ToolCallId, TurnId};

    fn pending() -> PendingApproval {
        PendingApproval {
            id: ApprovalId::new(),
            turn: TurnId::new(),
            call: ToolCallId::new(),
            tool: "bash".into(),
            summary: "ls".into(),
            session_approvable: true,
            session_pattern: Some("cargo test".into()),
        }
    }

    #[tokio::test]
    async fn answer_after_wait_and_before_wait_both_work() {
        let hub = Arc::new(ApprovalHub::default());

        let a = pending();
        let h = hub.clone();
        let a2 = a.clone();
        let waiter = tokio::spawn(async move { h.decide(&a2).await });
        while hub.waiting() == 0 {
            tokio::task::yield_now().await;
        }
        assert!(hub.resolve(&a.id, ApprovalDecision::ApproveOnce));
        assert_eq!(waiter.await.unwrap(), ApprovalDecision::ApproveOnce);

        // Answer arrives before the agent starts waiting.
        let b = pending();
        assert!(!hub.resolve(&b.id, ApprovalDecision::ApproveForSession));
        assert_eq!(hub.decide(&b).await, ApprovalDecision::ApproveForSession);
    }

    #[tokio::test]
    async fn dropped_wait_leaves_no_waiter_behind() {
        let hub = Arc::new(ApprovalHub::default());
        let a = pending();
        let h = hub.clone();
        let a2 = a.clone();
        let waiter = tokio::spawn(async move { h.decide(&a2).await });
        while hub.waiting() == 0 {
            tokio::task::yield_now().await;
        }
        waiter.abort();
        let _ = waiter.await;
        assert_eq!(hub.waiting(), 0);
    }

    #[test]
    fn early_answers_are_capped() {
        let hub = ApprovalHub::default();
        for _ in 0..(MAX_EARLY + 50) {
            hub.resolve(&ApprovalId::new(), ApprovalDecision::Deny);
        }
        assert_eq!(hub.inner.lock().unwrap().early.len(), MAX_EARLY);
    }
}
