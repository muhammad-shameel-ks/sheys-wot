use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ApprovalId, BotId, ReqId, SessionId, ToolCallId, TurnId};

/// Everything the daemon sends to a client.
///
/// Handshake: `Hello` -> (client sends `Op::Hello`) -> `Snapshot` -> `Delta`...
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum ServerMessage {
    Hello {
        protocol_version: u32,
        server_version: String,
    },
    /// Full state of one session at `seq`. Sent on subscribe / reconnect.
    Snapshot {
        session: SessionSnapshot,
        seq: u64,
    },
    /// One appended event from the durable event log. `seq` is per-session,
    /// gap-free and monotonic, so clients can resume with `since_seq`.
    Delta {
        seq: u64,
        session: SessionId,
        event: SessionEvent,
    },
    Bots {
        req_id: ReqId,
        bots: Vec<BotInfo>,
    },
    Sessions {
        req_id: ReqId,
        sessions: Vec<SessionSummary>,
    },
    Ack {
        req_id: ReqId,
    },
    /// Reply to `Op::CreateSession`.
    SessionCreated {
        req_id: ReqId,
        session: SessionId,
    },
    Error {
        req_id: Option<ReqId>,
        code: ErrorCode,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum ErrorCode {
    Unauthorized,
    ProtocolMismatch,
    NotFound,
    BadRequest,
    Busy,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct BotInfo {
    pub id: BotId,
    pub model_role_default: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct SessionSummary {
    pub id: SessionId,
    pub bot: BotId,
    pub status: SessionStatus,
    /// Directory the agent works in (absent for sessions created before workspaces existed).
    pub workspace: Option<String>,
    #[ts(type = "number")]
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct SessionSnapshot {
    pub id: SessionId,
    pub bot: BotId,
    pub status: SessionStatus,
    pub messages: Vec<Message>,
    pub pending_approvals: Vec<PendingApproval>,
    pub spend: Spend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum SessionStatus {
    Idle,
    Running,
    AwaitingApproval,
    /// Stopped by the stuck detector or a spend cap; needs `Op::Resume`.
    Paused,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct Message {
    pub turn: TurnId,
    pub role: Role,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct PendingApproval {
    pub id: ApprovalId,
    pub turn: TurnId,
    pub call: ToolCallId,
    pub tool: String,
    /// Human-readable summary of what will happen (command line, file diff, ...).
    pub summary: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct Spend {
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    #[ts(type = "number")]
    pub cached_tokens: u64,
    /// Provider-reported or estimated cost, in micro-USD.
    #[ts(type = "number")]
    pub cost_micro_usd: u64,
}

/// Why a session was auto-paused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum PauseReason {
    /// Semantic stuck detector fired (identical loops, ping-pong, ...).
    Stuck {
        detail: String,
    },
    /// A `--warn-cost` / `--max-cost` style cap was hit.
    SpendCap {
        detail: String,
    },
    User,
}

/// The append-only event log entry. The log is the single source of truth;
/// snapshots are derived by folding events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum SessionEvent {
    UserMessage {
        turn: TurnId,
        text: String,
    },
    AssistantTextDelta {
        turn: TurnId,
        text: String,
    },
    AssistantMessageDone {
        turn: TurnId,
    },
    ToolCallStarted {
        turn: TurnId,
        call: ToolCallId,
        tool: String,
        /// Raw JSON arguments as sent by the model.
        #[ts(type = "unknown")]
        args: serde_json::Value,
    },
    ToolCallFinished {
        turn: TurnId,
        call: ToolCallId,
        ok: bool,
        /// Bounded, secret-scrubbed output (never raw megabytes of stdout).
        output: String,
    },
    ApprovalRequested {
        approval: PendingApproval,
    },
    ApprovalResolved {
        approval: ApprovalId,
        approved: bool,
    },
    Usage {
        turn: TurnId,
        spend: Spend,
    },
    Paused {
        reason: PauseReason,
    },
    Resumed,
    TurnCompleted {
        turn: TurnId,
    },
    TurnFailed {
        turn: TurnId,
        message: String,
    },
}
