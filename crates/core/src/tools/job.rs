//! The `job` tool: a wot sets up recurring work that runs on its own.
//!
//! Two kinds: `agent` (a sub-agent does a task at each run) and `script` (a shell script with no
//! AI). Creating or deleting shows the user ONE approval card with everything the job will do; after
//! that it runs unattended and reports to the job's run history, not to the wot.

use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::delegate::render_run;
use super::{Risk, Tool, ToolCtx, ToolResult, bound};
use crate::jobs::{AGENT, Jobs, NewJob, SCRIPT};
use crate::llm::ToolSpec;
use crate::memory::now_ms;

/// What the tool needs: the shared store and whose jobs these are.
#[derive(Clone)]
pub struct JobCtx {
    pub store: Arc<Jobs>,
    pub bot: String,
}

impl std::fmt::Debug for JobCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JobCtx({})", self.bot)
    }
}

/// The fastest a wot may schedule itself (people can go faster with `wot job`).
const MIN_MINUTES: i64 = 15;

pub struct JobTool;

impl Tool for JobTool {
    fn name(&self) -> &str {
        "job"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "job".into(),
            description: "Recurring jobs that belong to you and run on their own on a cron \
                schedule (5 fields: minute hour day-of-month month day-of-week, the machine's local \
                time, e.g. `0 9 * * 1-5` = weekdays 09:00; at most every 15 minutes). Two kinds: \
                `agent` — a sub-agent does `task` at each run (write the complete instruction; it \
                gets a fresh context plus summaries of its last runs, works unattended and can use \
                the secrets the user marked autonomous); `script` — runs `script` (shell) with no \
                AI, with optional `secrets` as environment variables. A run never messages you: its \
                result is recorded. When the user asks how a job is doing, use `list` and `runs`. \
                The user approves creation once, seeing exactly what will run \
                (in yolo mode it runs without asking)."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "create", "delete", "pause", "resume", "runs"]},
                    "name": {"type": "string"},
                    "kind": {"type": "string", "enum": ["agent", "script"]},
                    "cron": {"type": "string"},
                    "task": {"type": "string", "description": "agent job: the complete instruction"},
                    "script": {"type": "string", "description": "script job: shell script"},
                    "secrets": {"type": "array", "items": {"type": "string"}, "description": "script job: secret names exposed as env vars"}
                },
                "required": ["action"]
            }),
        }
    }

    fn risk(&self, args: &Value, _: &Path) -> Risk {
        match args.get("action").and_then(Value::as_str) {
            Some("list" | "runs") => Risk::ReadOnly,
            _ => Risk::Other,
        }
    }

    fn is_parallel_safe(&self, args: &Value, _: &Path) -> bool {
        matches!(
            args.get("action").and_then(Value::as_str),
            Some("list" | "runs")
        )
    }

    fn approval_summary(&self, args: &Value) -> Option<String> {
        let g = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("?");
        Some(match g("action") {
            "create" if g("kind") == SCRIPT => {
                let secrets = args
                    .get("secrets")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                bound(
                    &format!(
                        "New SCRIPT job \"{}\" ({}). It will run this with no AI and no further \
                         approval{}:\n{}",
                        g("name"),
                        g("cron"),
                        if secrets.is_empty() {
                            String::new()
                        } else {
                            format!(", with secrets {secrets}")
                        },
                        g("script")
                    ),
                    1500,
                )
            }
            "create" => bound(
                &format!(
                    "New AGENT job \"{}\" ({}). A sub-agent will do this unattended each time \
                     (reads and workspace edits run freely; credentialed or risky actions are \
                     reviewed by the guardian; it stops if unsure):\n{}",
                    g("name"),
                    g("cron"),
                    g("task")
                ),
                1500,
            ),
            "delete" => format!("Delete the job \"{}\"", g("name")),
            "pause" | "resume" => format!("{} the job \"{}\"", g("action"), g("name")),
            _ => "Look at jobs".into(),
        })
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Some(c) = &ctx.jobs else {
                return ToolResult::err("jobs are not available");
            };
            let g = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("");
            let fmt = |ms: i64| crate::jobs::fmt_local(ms);
            match g("action") {
                "list" => match c.store.list() {
                    Ok(all) => {
                        let mine: Vec<_> = all.iter().filter(|s| s.bot == c.bot).collect();
                        if mine.is_empty() {
                            return ToolResult::ok("no jobs");
                        }
                        ToolResult::ok(
                            mine.iter()
                                .map(|s| {
                                    format!(
                                        "{} ({}) [{}] {} next: {} last: {}",
                                        s.name,
                                        s.kind,
                                        s.cron,
                                        if s.enabled { "on" } else { "paused" },
                                        s.next_run_ms.map_or("-".into(), fmt),
                                        match (&s.last_status, s.last_run_ms) {
                                            (Some(st), Some(t)) => format!(
                                                "{} {} {}",
                                                serde_json::to_value(st)
                                                    .ok()
                                                    .and_then(|v| v.as_str().map(str::to_owned))
                                                    .unwrap_or_default(),
                                                fmt(t),
                                                s.last_summary.clone().unwrap_or_default()
                                            ),
                                            _ => "never run".into(),
                                        }
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n"),
                        )
                    }
                    Err(e) => ToolResult::err(e.to_string()),
                },
                "runs" => {
                    let (Some(d), Ok(Some(job))) =
                        (&ctx.delegator, c.store.get(g("name"), Some(&c.bot)))
                    else {
                        return ToolResult::err("no job with that name");
                    };
                    let runs = d.delegator.list(&c.bot, Some(&job.id), 8);
                    if runs.is_empty() {
                        return ToolResult::ok("this job has not run yet");
                    }
                    ToolResult::ok(
                        runs.iter()
                            .map(|r| format!("{} {}", fmt(r.started_ms), render_run(r, false)))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                }
                "create" => {
                    let secrets: Vec<String> = args
                        .get("secrets")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    let kind = if g("kind") == SCRIPT { SCRIPT } else { AGENT };
                    match c.store.add(
                        &NewJob {
                            bot: &c.bot,
                            name: g("name"),
                            kind,
                            cron: g("cron"),
                            task: g("task"),
                            script: g("script"),
                            secrets: &secrets,
                        },
                        MIN_MINUTES,
                        now_ms(),
                    ) {
                        Ok(s) => ToolResult::ok(format!(
                            "job \"{}\" created; first run {}. Its results are recorded, not sent to you.",
                            s.name,
                            s.next_run_ms.map_or("-".into(), fmt)
                        )),
                        Err(e) => ToolResult::err(e.to_string()),
                    }
                }
                "delete" => match c.store.remove(g("name"), Some(&c.bot)) {
                    Ok(true) => ToolResult::ok("deleted"),
                    Ok(false) => ToolResult::err("no job with that name"),
                    Err(e) => ToolResult::err(e.to_string()),
                },
                a @ ("pause" | "resume") => {
                    match c
                        .store
                        .set_enabled(g("name"), Some(&c.bot), a == "resume", now_ms())
                    {
                        Ok(true) => ToolResult::ok("done"),
                        Ok(false) => ToolResult::err("no job with that name"),
                        Err(e) => ToolResult::err(e.to_string()),
                    }
                }
                _ => ToolResult::err("action must be list, create, delete, pause, resume or runs"),
            }
        })
    }
}
