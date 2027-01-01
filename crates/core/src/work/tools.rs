//! What a caller (a wot in a chat, or a coding agent through its MCP server) can do in Work.
//!
//! One list of actions, two doors: the wot's `work` tool (`crate::tools`) and the coding agents'
//! MCP server (`wot work-mcp` -> `Op::WorkTool`).

use futures_util::future::BoxFuture;
use wot_protocol::{
    ApprovalMode, BotId, ProjectInfo, SessionId, WorkAgentInfo, WorkAgentSpec, WorkPlacement,
    WorkspaceInfo,
};

/// Agents may start agents this deep (an agent the user or a wot started is at depth 1).
pub const MAX_DEPTH: u32 = 2;
/// Unarchived agents one caller may have started.
pub const MAX_CHILDREN: usize = 4;
/// Turns running at once, over all coding agents.
pub const MAX_RUNNING: usize = 6;

/// Who asks. Built by the daemon from the session or the agent's token, never from arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub session: SessionId,
    pub bot: BotId,
    /// 0 for a wot.
    pub depth: u32,
    /// The caller's own workspace, when it is a coding agent.
    pub workspace: Option<String>,
    /// The caller's approval mode: nobody can start an agent that asks less than they do.
    pub mode: ApprovalMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartRequest {
    /// Project id, name or absolute path of a project in Work. Unset: the caller's own.
    pub project: Option<String>,
    pub placement: WorkPlacement,
    pub agent: WorkAgentSpec,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overview {
    pub projects: Vec<ProjectInfo>,
    pub workspaces: Vec<WorkspaceInfo>,
    pub agents: Vec<WorkAgentInfo>,
    /// Installed, enabled agents that can be started, with their model ids.
    pub providers: Vec<(String, Vec<String>)>,
}

/// The daemon's side. Errors are written for the calling model.
pub trait WorkHost: Send + Sync {
    fn overview<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Overview, String>>;
    /// Start an agent whose report goes to the caller when its turn ends. Enforces the limits
    /// above; whether the user must approve first is the door's business.
    fn start<'a>(
        &'a self,
        caller: &'a Caller,
        request: StartRequest,
    ) -> BoxFuture<'a, Result<(WorkspaceInfo, WorkAgentInfo), String>>;
    /// State and last message of an agent the caller started.
    fn read<'a>(
        &'a self,
        caller: &'a Caller,
        agent: &'a SessionId,
    ) -> BoxFuture<'a, Result<(WorkAgentInfo, String), String>>;
    /// Message an agent the caller started: a new turn when idle, else steering.
    fn send<'a>(
        &'a self,
        caller: &'a Caller,
        agent: &'a SessionId,
        text: String,
    ) -> BoxFuture<'a, Result<(), String>>;
    /// Stop the running turn of an agent the caller started.
    fn stop<'a>(
        &'a self,
        caller: &'a Caller,
        agent: &'a SessionId,
    ) -> BoxFuture<'a, Result<(), String>>;
}
