//! The `delegate` tool: hand a task to a sub-agent and carry on.
//!
//! A sub-agent is a fresh, unattended run of the same wot (its workspace, read-only access to its
//! memory and skills, its autonomous secrets) with no way to message anyone or start more
//! sub-agents. By default the wot waits for the report. With `wait: false` the wot continues and
//! the report arrives later as a message in the conversation.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use wot_protocol::{RunInfo, RunStatus};

use super::{Risk, Tool, ToolCtx, ToolResult};
use crate::llm::ToolSpec;

/// How a sub-agent is set up, chosen by the wot that spawns it. Unset = the wot's own defaults.
#[derive(Debug, Clone, Default)]
pub struct SubSpec {
    /// Model id (e.g. a cheaper one for exploration).
    pub model: Option<String>,
    /// `none` | `minimal` | `low` | `medium` | `high` | `xhigh` | `max` | `auto`.
    pub effort: Option<String>,
    /// Tool names the sub-agent may use (already expanded from presets); `None` = all it can have.
    pub tools: Option<Vec<String>>,
}

/// Expand tool presets (`read_only`) and validate names against what a sub-agent can ever have.
pub fn expand_tools(requested: &[String]) -> Result<Vec<String>, String> {
    const KNOWN: [&str; 12] = [
        "read",
        "write",
        "edit",
        "bash",
        "memory",
        "skill",
        "http",
        "websearch",
        "sessions",
        "mcp_tools",
        "react",
        "wots",
    ];
    let mut out: Vec<String> = Vec::new();
    for t in requested {
        let t = t.trim().to_lowercase();
        let names: Vec<&str> = match t.as_str() {
            "read_only" | "readonly" => vec!["read", "memory", "skill", "sessions"],
            "all" => KNOWN.to_vec(),
            n if KNOWN.contains(&n) => vec![KNOWN[KNOWN.iter().position(|k| *k == n).unwrap()]],
            // One MCP server (`mcp__github`) or one MCP tool (`mcp__github__create_issue`).
            n if n.starts_with("mcp__") => {
                if !out.iter().any(|o| o == n) {
                    out.push(n.to_owned());
                }
                continue;
            }
            other => {
                return Err(format!(
                    "unknown tool `{other}`. Use read_only, all, or any of: {}",
                    KNOWN.join(", ")
                ));
            }
        };
        for n in names {
            if !out.iter().any(|o| o == n) {
                out.push(n.to_owned());
            }
        }
    }
    if out.is_empty() {
        return Err("`tools` is empty".into());
    }
    Ok(out)
}

/// What the daemon provides: running sub-agents and looking at their runs.
pub trait Delegator: Send + Sync {
    /// Start a sub-agent for `bot`. `report_to_parent`: deliver the report to `parent_session`
    /// as a message when it finishes (otherwise it is only recorded).
    fn start(
        &self,
        bot: &str,
        parent_session: &str,
        name: &str,
        task: &str,
        report_to_parent: bool,
        spec: SubSpec,
    ) -> Result<RunInfo, String>;
    /// Wait until the run is no longer running.
    fn wait<'a>(&'a self, run_id: &'a str) -> BoxFuture<'a, Option<RunInfo>>;
    fn get(&self, bot: &str, run_id: &str) -> Option<RunInfo>;
    fn list(&self, bot: &str, job_id: Option<&str>, limit: u32) -> Vec<RunInfo>;
    fn cancel(&self, bot: &str, run_id: &str) -> bool;
    /// Steer a still-running sub-agent: the daemon appends `text` to its
    /// log and the sub-agent sees it at its next step (never by aborting
    /// the step in flight). Errors carry the reason (unknown run, another
    /// wot's run, already finished) and append no event.
    fn message(&self, bot: &str, run_id: &str, text: &str) -> Result<RunInfo, String>;
}

#[derive(Clone)]
pub struct DelegateCtx {
    pub delegator: Arc<dyn Delegator>,
    pub bot: String,
    pub session: String,
}

impl std::fmt::Debug for DelegateCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DelegateCtx({})", self.bot)
    }
}

pub fn render_run(r: &RunInfo, full: bool) -> String {
    let status = serde_json::to_value(r.status)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let report = if full {
        r.report.clone()
    } else {
        r.report.chars().take(300).collect()
    };
    format!("[{}] {} — {}: {}", r.id, r.name, status, report.trim())
}

pub struct DelegateTool;

impl Tool for DelegateTool {
    fn name(&self) -> &str {
        "delegate"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "delegate".into(),
            description: "Give a task to a sub-agent: a separate, unattended run of you with a \
                fresh context. Use it for work that can be done on its own (research, a long \
                search, a self-contained change) so your own context stays small. Write `task` \
                completely: the sub-agent knows nothing of this conversation. It works in your \
                workspace, can read your memory and skills but not change them, and cannot message \
                anyone. `start` waits for its report (default) or, with wait=false, returns at \
                once and the report arrives later as a message. Size the sub-agent to the job: for \
                exploration or lookups pass a cheaper `model`, `effort` low and `tools` \
                [\"read_only\"] (read, memory, skill and sessions; no writes, no shell); add \
                \"bash\", \"write\", \"edit\" or \"http\" only when the task needs them. \
                Omit them to inherit your own model, effort and tools. `list` / `get` show \
                recent runs; `cancel` stops one. While a sub-agent is still running you can \
                steer it with `message` (id + message text): it sees the text at its next step, \
                not instantly, and can change course without restarting. Note a parent that is \
                blocked in a waiting `start` cannot message until it returns — use wait=false \
                (or another session of yours) to steer mid-run. If the sub-agent is already on \
                its final step it may finish without seeing the message. A finished, paused or \
                blocked run cannot be messaged — start a new sub-agent to continue the work. \
                Starting a sub-agent never asks the user for approval. Inside it, risky or \
                credentialed actions are safety-checked because nobody is watching."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["start", "list", "get", "cancel", "message"]},
                    "name": {"type": "string", "description": "start: a short label"},
                    "task": {"type": "string", "description": "start: the complete task"},
                    "wait": {"type": "boolean", "description": "start: wait for the report (default true)"},
                    "model": {"type": "string", "description": "start: model id for the sub-agent (default: yours)"},
                    "effort": {"type": "string", "enum": ["auto", "none", "minimal", "low", "medium", "high", "xhigh", "max"], "description": "start: thinking effort (default: yours; availability depends on the model)"},
                    "tools": {"type": "array", "items": {"type": "string"}, "description": "start: tools it may use: read_only (preset) or any of read, write, edit, bash, memory, skill, http, websearch, sessions, react, wots, mcp_tools (all your MCP tools), mcp__<server> (one server's tools). Default: all"},
                    "id": {"type": "string", "description": "get / cancel / message: the run id"},
                    "message": {"type": "string", "description": "message: steering text for a running sub-agent (it sees it at its next step)"}
                },
                "required": ["action"]
            }),
        }
    }

    fn risk(&self, _: &Value, _: &Path) -> Risk {
        Risk::ReadOnly
    }

    fn is_parallel_safe(&self, _: &Value, _: &Path) -> bool {
        true
    }

    fn approval_summary(&self, _: &Value) -> Option<String> {
        None
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Some(c) = &ctx.delegator else {
                return ToolResult::err("sub-agents are not available here");
            };
            let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
            match s("action").as_str() {
                "start" => {
                    let wait = args.get("wait").and_then(Value::as_bool).unwrap_or(true);
                    let (name, task) = (s("name"), s("task"));
                    let name = if name.trim().is_empty() {
                        "sub-agent".to_owned()
                    } else {
                        name
                    };
                    let tools = match args.get("tools").and_then(Value::as_array) {
                        None => None,
                        Some(a) => {
                            let names: Vec<String> = a
                                .iter()
                                .filter_map(|v| v.as_str().map(str::to_owned))
                                .collect();
                            match expand_tools(&names) {
                                Ok(t) => Some(t),
                                Err(e) => return ToolResult::err(e),
                            }
                        }
                    };
                    let opt = |k: &str| Some(s(k)).filter(|v| !v.trim().is_empty());
                    let spec = SubSpec {
                        model: opt("model"),
                        effort: opt("effort"),
                        tools,
                    };
                    let run = match c
                        .delegator
                        .start(&c.bot, &c.session, &name, &task, !wait, spec)
                    {
                        Ok(r) => r,
                        Err(e) => return ToolResult::err(e),
                    };
                    if !wait {
                        return ToolResult::ok(format!(
                            "started sub-agent run {} in the background. Tell the user it is running and that you will report when it is done, then carry on; its report arrives as a message.",
                            run.id
                        ));
                    }
                    // If this call is abandoned (the turn was cancelled), stop the sub-agent too.
                    struct Guard<'a>(&'a DelegateCtx, String, bool);
                    impl Drop for Guard<'_> {
                        fn drop(&mut self) {
                            if self.2 {
                                self.0.delegator.cancel(&self.0.bot, &self.1);
                            }
                        }
                    }
                    let mut guard = Guard(c, run.id.clone(), true);
                    let done = c.delegator.wait(&run.id).await;
                    guard.2 = false;
                    match done {
                        Some(r) => ToolResult {
                            ok: r.status == RunStatus::Succeeded,
                            output: render_run(&r, true),
                            diff: String::new(),
                        },
                        None => ToolResult::err("the sub-agent run disappeared"),
                    }
                }
                "list" => {
                    let runs = c.delegator.list(&c.bot, None, 10);
                    if runs.is_empty() {
                        return ToolResult::ok("no sub-agent runs");
                    }
                    ToolResult::ok(
                        runs.iter()
                            .filter(|r| r.kind == "delegate")
                            .map(|r| render_run(r, false))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                }
                "get" => match c.delegator.get(&c.bot, &s("id")) {
                    Some(r) => ToolResult::ok(render_run(&r, true)),
                    None => ToolResult::err("no such run"),
                },
                "message" => {
                    let id = s("id");
                    // Canonical key is `message`; `text` is tolerated as an
                    // alias (extra keys never error the tool).
                    let mut text = s("message");
                    if text.trim().is_empty() {
                        text = s("text");
                    }
                    if id.trim().is_empty() {
                        return ToolResult::err("`id` is required");
                    }
                    if text.trim().is_empty() {
                        return ToolResult::err("`message` is required");
                    }
                    match c.delegator.message(&c.bot, &id, &text) {
                        Ok(run) => ToolResult::ok(format!(
                            "Message queued for {} ({}); it will see it at its next step.",
                            run.name, run.id
                        )),
                        Err(e) => ToolResult::err(e),
                    }
                }
                "cancel" => {
                    if c.delegator.cancel(&c.bot, &s("id")) {
                        ToolResult::ok("cancelled")
                    } else {
                        ToolResult::err("no such running sub-agent")
                    }
                }
                _ => ToolResult::err("action must be start, list, get, cancel or message"),
            }
        })
    }
}

/// How often waiters poll (used by daemon implementations).
pub const POLL: Duration = Duration::from_millis(250);

#[cfg(test)]
mod mcp_tool_tests {
    use super::expand_tools;

    #[test]
    fn mcp_tools_are_opt_in_when_narrowing() {
        let ro = expand_tools(&["read_only".into()]).unwrap();
        assert!(!ro.iter().any(|t| t.starts_with("mcp")));
        assert!(!ro.contains(&"react".to_owned()));
        // websearch is listable explicitly but NOT in the read_only preset
        // (its secret-backed form is not read-only).
        assert!(
            expand_tools(&["websearch".into()])
                .unwrap()
                .contains(&"websearch".to_owned())
        );
        assert!(!ro.contains(&"websearch".to_owned()));
        let all = expand_tools(&["all".into()]).unwrap();
        assert!(all.contains(&"websearch".to_owned()));
        assert!(all.contains(&"mcp_tools".to_owned()));
        assert!(all.contains(&"react".to_owned()));
        assert!(all.contains(&"wots".to_owned()));
        assert_eq!(expand_tools(&["wots".into()]).unwrap(), ["wots"]);
        let one = expand_tools(&["read".into(), "mcp__github".into()]).unwrap();
        assert_eq!(one, ["read", "mcp__github"]);
        assert!(expand_tools(&["nonsense".into()]).is_err());
    }
}
