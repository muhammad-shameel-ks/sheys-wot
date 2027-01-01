//! Work: driving coding-agent CLIs as full agents, and the git behind workspaces.
//!
//! [`Adapter`]s turn one CLI's wire protocol into [`AgentEvent`]s. They hold no policy: the daemon
//! owns the session log, the queue, approvals and lifecycle (`wot-daemon`'s `work` module).

pub mod claude;
pub mod git;
pub mod opencode;
pub mod store;
pub mod tools;

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::mpsc;
use wot_protocol::{
    ApprovalDecision, ApprovalMode, Attachment, EffortChoice, Spend, TodoItem, WorkQuestion,
};

/// Everything needed to start (or pick up again) one native session.
#[derive(Debug, Clone)]
pub struct OpenSpec {
    /// The CLI's executable.
    pub command: String,
    /// The workspace.
    pub cwd: PathBuf,
    pub options: AgentOptions,
    /// The CLI's own session id from [`AgentEvent::NativeId`], to continue that conversation.
    pub resume: Option<String>,
    /// Added to the CLI's own system prompt, never replacing it.
    pub instructions: String,
    /// The stdio MCP server that gives the agent its wot tools.
    pub mcp: Option<McpCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentOptions {
    pub model: Option<String>,
    pub effort: Option<EffortChoice>,
    /// `Ask`: every call the CLI would ask about becomes [`AgentEvent::Permission`]. `Auto`: file
    /// edits inside the workspace run, the rest asks. `Yolo`: the CLI never asks.
    pub mode: ApprovalMode,
}

#[derive(Debug, Clone)]
pub struct McpCommand {
    /// Server name as the agent sees it.
    pub name: String,
    pub command: PathBuf,
    pub args: Vec<String>,
    /// Holds the agent's token: give it to the MCP server only, never to the agent's own
    /// environment, a command line or a log.
    pub env: Vec<(String, String)>,
}

/// How a message reaches an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// The agent is idle: start a turn.
    Turn,
    /// A turn is running: the agent reads it at its next step, in the same turn.
    Steer,
}

/// What an agent does, in order.
///
/// Every accepted [`Delivery::Turn`] ends in exactly one `TurnCompleted`, `TurnInterrupted`,
/// `TurnFailed` or `Exited`. An adapter drops late events of a turn that already ended, and closes
/// open tool calls (`ToolFinished { ok: false }`) before it ends the turn.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentEvent {
    /// The CLI's session id; stored so the conversation survives a daemon restart.
    NativeId(String),
    Text(String),
    /// The text so far is one finished message; more text starts a new one.
    TextDone,
    ToolStarted {
        /// Unique within the session.
        call: String,
        /// wot's own name where the tool is equivalent (`bash`, `read`, `write`, `edit`, `grep`,
        /// `glob`, `websearch`, `fetch`, `task`), so clients show their usual summary; else the
        /// CLI's name.
        tool: String,
        /// With wot's argument names for those tools (`command`, `path`, `pattern`, `url`).
        args: serde_json::Value,
    },
    ToolFinished {
        call: String,
        ok: bool,
        /// At most [`crate::tools::MAX_OUTPUT_BYTES`].
        output: String,
        /// Unified diff hunks of a file change, else empty.
        diff: String,
    },
    /// The agent waits for [`AgentSession::answer_permission`].
    Permission {
        id: String,
        call: Option<String>,
        tool: String,
        /// The command line, path or diff the user decides on.
        summary: String,
        /// The CLI can remember "allow" for the rest of the session.
        session_approvable: bool,
    },
    /// The agent waits for [`AgentSession::answer_question`].
    Question(WorkQuestion),
    /// A permission or question nobody has to answer any more.
    Withdrawn {
        id: String,
    },
    Todos(Vec<TodoItem>),
    /// Something the CLI's own sub-agent did. The daemon gives each `child` a read-only session
    /// under this one. Its first event is `Text`, `ToolStarted` or the like; it ends with one of
    /// the turn-ending events. Permissions and questions of a child are sent as the parent's own.
    Child {
        /// Unique within the session.
        child: String,
        /// The enclosing child, when sub-agents nest.
        parent: Option<String>,
        title: String,
        event: Box<AgentEvent>,
    },
    /// Tokens and cost since the last report.
    Usage(Spend),
    TurnCompleted,
    TurnInterrupted,
    TurnFailed(String),
    /// The process ended by itself. The session is unusable; open a new one with `resume`.
    Exited(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkError {
    /// Shown to the user as is: say what is wrong and what to do.
    #[error("{0}")]
    Failed(String),
    /// [`OpenSpec::resume`] names a conversation the CLI no longer has.
    #[error("the earlier conversation no longer exists")]
    ResumeLost,
    /// This CLI (version) cannot do that.
    #[error("not supported: {0}")]
    Unsupported(String),
}

/// One live native session. Dropping it stops the process.
#[async_trait]
pub trait AgentSession: Send + Sync {
    /// Returns once the CLI accepted the message. An error means the agent will not act on it.
    async fn send(
        &self,
        text: &str,
        attachments: &[Attachment],
        delivery: Delivery,
    ) -> Result<(), WorkError>;
    /// Applies from the next turn at the latest. `Unsupported`: the daemon reopens with `resume`.
    async fn configure(&self, options: &AgentOptions) -> Result<(), WorkError>;
    /// Stop the running turn; the conversation goes on. Pending requests are withdrawn.
    async fn interrupt(&self) -> Result<(), WorkError>;
    async fn answer_permission(
        &self,
        id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), WorkError>;
    /// `None` declines.
    async fn answer_question(
        &self,
        id: &str,
        answers: Option<Vec<Vec<String>>>,
    ) -> Result<(), WorkError>;
    /// Stop the process (and what it started), waiting briefly for a clean exit.
    async fn close(&self);
}

pub type Opened = (Arc<dyn AgentSession>, mpsc::Receiver<AgentEvent>);

#[async_trait]
pub trait Adapter: Send + Sync {
    async fn open(&self, spec: OpenSpec) -> Result<Opened, WorkError>;
}

/// The adapter for a provider id, if this build can drive it as a coding agent.
pub fn adapter(provider: &str) -> Option<Arc<dyn Adapter>> {
    match provider {
        "opencode" => Some(Arc::new(opencode::OpenCode::default())),
        "claude-code" => Some(Arc::new(claude::ClaudeCode)),
        _ => None,
    }
}
