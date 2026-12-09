use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ApprovalId, BotId, ReqId, SessionId};

/// Everything a client sends to the daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct ClientMessage {
    pub req_id: ReqId,
    pub op: Op,
}

/// Commands a client can submit. The core is UI-agnostic: it only ever sees `Op`s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum Op {
    /// First message on a connection.
    Hello {
        client: String,
        protocol_version: u32,
        /// Per-device token (revocable). `None` on trusted local sockets.
        token: Option<String>,
    },
    ListBots,
    ListSessions,
    CreateSession {
        bot: BotId,
    },
    /// Subscribe to a session. The daemon replies with a `Snapshot`, then
    /// streams `Delta`s with `seq > since_seq`.
    Subscribe {
        session: SessionId,
        since_seq: Option<u64>,
    },
    Unsubscribe {
        session: SessionId,
    },
    /// Submit a user message. Idempotent on `idempotency_key`.
    SendMessage {
        session: SessionId,
        text: String,
        idempotency_key: String,
    },
    /// Answer a pending approval card.
    Approve {
        approval: ApprovalId,
        decision: ApprovalDecision,
    },
    /// Cancel the running turn.
    Cancel {
        session: SessionId,
    },
    /// Resume a session paused by the stuck detector or a spend cap.
    Resume {
        session: SessionId,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum ApprovalDecision {
    ApproveOnce,
    ApproveForSession,
    Deny,
}
