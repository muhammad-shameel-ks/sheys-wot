//! The wot's `work` tool: coding agents in the user's projects. `start` is approved and run by
//! the agent loop (`Agent::work_start`); the other actions cannot do more than the user already
//! allowed those agents to, so they run without asking.

use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use wot_protocol::{ApprovalMode, BotId, SessionId};

use super::{Risk, Tool, ToolCtx, ToolResult};
use crate::llm::ToolSpec;
use crate::work::tools::{self, Caller, WorkHost};

#[derive(Clone)]
pub struct WorkCtx {
    pub host: Arc<dyn WorkHost>,
    pub session: SessionId,
    pub bot: BotId,
}

impl std::fmt::Debug for WorkCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WorkCtx({})", self.bot)
    }
}

impl WorkCtx {
    /// The wot as a caller, in the mode of this turn.
    pub fn caller(&self, mode: ApprovalMode) -> Caller {
        Caller {
            session: self.session.clone(),
            bot: self.bot.clone(),
            depth: 0,
            workspace: None,
            mode,
        }
    }
}

pub struct WorkTool {
    pub ctx: WorkCtx,
    pub mode: ApprovalMode,
}

impl Tool for WorkTool {
    fn name(&self) -> &str {
        "work"
    }

    fn spec(&self) -> ToolSpec {
        let mut properties = tools::start_properties();
        properties["action"] =
            json!({ "type": "string", "enum": ["overview", "start", "read", "send", "stop"] });
        properties["agent"] =
            json!({ "type": "string", "description": "read/send/stop: agent id." });
        properties["message"] =
            json!({ "type": "string", "description": "send: what to tell it." });
        ToolSpec {
            name: "work".into(),
            description:
                "Coding agents (OpenCode, Claude Code) working in the user's projects with \
                their own tools. Use for real coding work in a project (several files, builds, \
                tests), not small edits you can make yourself. `overview` lists projects, \
                workspaces, agents, providers and models; `start` starts one (use the agent and \
                model the user named, otherwise ask, or take the only one enabled; a new worktree \
                unless they want otherwise). The agent sees nothing of this chat: give it a \
                complete, self-contained task. Its report arrives by itself as a \
                `[Coding agent ...]` message, so do not poll; tell the user what you started. \
                `read`, `send` and `stop` follow up on agents you started."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": properties,
                "required": ["action"],
            }),
        }
    }

    fn approval_summary(&self, _args: &Value) -> Option<String> {
        None
    }

    fn risk(&self, _args: &Value, _workspace: &Path) -> Risk {
        Risk::ReadOnly
    }

    fn call<'a>(&'a self, _ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let action = args.get("action").and_then(Value::as_str).unwrap_or("");
            let caller = self.ctx.caller(self.mode);
            let result = match tools::parse(action, &args) {
                Ok(call) => tools::run(self.ctx.host.as_ref(), &caller, call).await,
                Err(e) => Err(e),
            };
            match result {
                Ok(out) => ToolResult::ok(out),
                Err(e) => ToolResult::err(e),
            }
        })
    }
}
