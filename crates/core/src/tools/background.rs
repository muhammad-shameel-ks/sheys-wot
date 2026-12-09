//! Background shell tasks: `bash` with `background: true` starts a command that keeps running while
//! the wot and the user carry on talking; the `task` tool lists, reads and stops them. When a task
//! ends the daemon delivers its result to the conversation as a message.

use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Risk, Tool, ToolCtx, ToolResult};
use crate::llm::ToolSpec;

#[derive(Debug, Clone)]
pub struct TaskView {
    pub id: String,
    pub name: String,
    pub command: String,
    /// `running` | `exited 0` | `exited N` | `killed` | `timed out` | `failed to start`.
    pub status: String,
    pub started_ms: i64,
    pub finished_ms: Option<i64>,
}

/// What the daemon provides: running commands and reading what they printed.
pub trait Background: Send + Sync {
    /// Start `cmd` (already configured: cwd, env, process group; stdio is replaced by a log file).
    fn spawn(
        &self,
        bot: &str,
        session: &str,
        name: &str,
        command: &str,
        cmd: tokio::process::Command,
    ) -> Result<String, String>;
    fn list(&self, bot: &str) -> Vec<TaskView>;
    /// The task and the tail of its output (secret values scrubbed).
    fn output(&self, bot: &str, id: &str, max_bytes: usize) -> Option<(TaskView, String)>;
    /// Stop a running task; false if it does not exist or already ended.
    fn kill(&self, bot: &str, id: &str) -> bool;
}

#[derive(Clone)]
pub struct BgCtx {
    pub background: Arc<dyn Background>,
    pub bot: String,
    pub session: String,
}

impl std::fmt::Debug for BgCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BgCtx({})", self.bot)
    }
}

fn line(t: &TaskView) -> String {
    format!("[{}] {} — {}: $ {}", t.id, t.name, t.status, t.command)
}

pub struct TaskTool;

impl Tool for TaskTool {
    fn name(&self) -> &'static str {
        "task"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "task".into(),
            description: "Manage background commands started with bash `background: true`. \
                `list` shows them, `output` shows what a task has printed so far (and whether it \
                is still running), `kill` stops one. You do not need to poll: when a task ends, \
                its result arrives as a message."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "output", "kill"]},
                    "id": {"type": "string", "description": "output / kill: the task id"}
                },
                "required": ["action"]
            }),
        }
    }

    fn risk(&self, _: &Value, _: &Path) -> Risk {
        Risk::ReadOnly
    }

    fn is_parallel_safe(&self, args: &Value, _: &Path) -> bool {
        matches!(
            args.get("action").and_then(Value::as_str),
            Some("list" | "output")
        )
    }

    fn approval_summary(&self, _: &Value) -> Option<String> {
        None
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Some(c) = &ctx.background else {
                return ToolResult::err("background tasks are not available here");
            };
            let id = args.get("id").and_then(Value::as_str).unwrap_or("");
            match args.get("action").and_then(Value::as_str).unwrap_or("") {
                "list" => {
                    let all = c.background.list(&c.bot);
                    if all.is_empty() {
                        return ToolResult::ok("no background tasks");
                    }
                    ToolResult::ok(all.iter().map(line).collect::<Vec<_>>().join("\n"))
                }
                "output" => match c.background.output(&c.bot, id, 8 * 1024) {
                    Some((t, out)) => ToolResult::ok(format!(
                        "{}\n--- output (tail) ---\n{}",
                        line(&t),
                        if out.is_empty() {
                            "(nothing yet)"
                        } else {
                            &out
                        }
                    )),
                    None => ToolResult::err(format!("no background task `{id}`")),
                },
                "kill" => {
                    if c.background.kill(&c.bot, id) {
                        ToolResult::ok(format!("stopped task {id}"))
                    } else {
                        ToolResult::err(format!("no running background task `{id}`"))
                    }
                }
                other => ToolResult::err(format!("unknown action `{other}`")),
            }
        })
    }
}
