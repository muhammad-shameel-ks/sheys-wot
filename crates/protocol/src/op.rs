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
    /// Create a session. `workspace` is the directory the agent works in;
    /// when omitted the bot's own workspace is used.
    CreateSession {
        bot: BotId,
        #[serde(default)]
        workspace: Option<String>,
    },
    /// Subscribe to a session. Without `since_seq` the daemon sends an `Ack`, a
    /// `Snapshot`, then live `Delta`s. With `since_seq` it skips the snapshot and
    /// replays every `Delta` with `seq > since_seq` before going live (fast resume).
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
        #[serde(default)]
        options: TurnOptions,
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

/// Thinking effort for one turn. `Auto` means "don't send the parameter".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum EffortChoice {
    Auto,
    Low,
    Medium,
    High,
}

/// How much the agent may do without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum ApprovalMode {
    /// Reads and read-only shell commands run freely; edits and other commands ask.
    Ask,
    /// Like `Ask`, plus file writes/edits inside the workspace run freely.
    Auto,
    /// Never ask. Only for sandboxed, disposable workspaces.
    Yolo,
}

/// Per-turn overrides. Anything left unset falls back to the user's saved settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct TurnOptions {
    /// Model fallback chain; empty means the saved default model.
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub effort: Option<EffortChoice>,
    #[serde(default)]
    pub max_steps: Option<u32>,
    #[serde(default)]
    pub mode: Option<ApprovalMode>,
}
