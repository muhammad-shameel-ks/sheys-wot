//! Sub-agents and jobs.
//!
//! A *sub-agent* is a fresh, unattended run of a wot in a session of its own (`sessions.kind`
//! `sub` / `job`). Its outcome is a `RunInfo` row: status, a report, a link to its transcript. A
//! *job* is a cron entry that starts either a sub-agent (`agent`) or a shell script (`script`);
//! neither reports back to the wot that owns the job. A delegated sub-agent may report back (the
//! parent asked for that when it started it).

use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use futures_util::future::BoxFuture;
use serde_json::json;
use wot_core::agent::{Agent, AutoApprover, TurnOutcome};
use wot_core::jobs::{AGENT, Job, KEEP_RUNS, MAX_LATE_MS, SCRIPT};
use wot_core::memory;
use wot_core::tools::delegate::Delegator;
use wot_core::tools::{Tool, ToolCtx};
use wot_protocol::{
    ApprovalDecision, BotId, ErrorCode, JobInfo, PauseReason, RunInfo, RunStatus, SessionId,
    TurnId, TurnOptions,
};

use crate::daemon::{Daemon, OpError, Reply};

/// At most this many sub-agents run at once (all wots) / per wot.
const MAX_RUNNING: usize = 4;
const MAX_RUNNING_PER_BOT: usize = 3;

pub(crate) struct SubRun {
    pub bot: String,
    pub name: String,
    pub task: String,
    /// `delegate` | `job`.
    pub kind: &'static str,
    pub job_id: Option<String>,
    pub parent_session: Option<String>,
    pub report_to_parent: bool,
    /// The message the sub-agent starts from.
    pub text: String,
    pub workspace: Option<String>,
    pub spec: wot_core::tools::delegate::SubSpec,
}

fn new_run_id() -> String {
    let id = SessionId::new().0;
    format!("run-{}", &id[id.len().saturating_sub(10)..])
}

fn status_word(s: RunStatus) -> String {
    serde_json::to_value(s)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn clip(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

impl Daemon {
    /// `(mtime, len)` of `jobs.json`, the cache key for [`Self::cached_jobs`].
    fn jobs_key(&self) -> Option<(SystemTime, u64)> {
        std::fs::metadata(&self.jobs_path)
            .ok()
            .and_then(|m| m.modified().ok().map(|t| (t, m.len())))
    }

    /// Drop the parsed-jobs cache. Called after every daemon-initiated job
    /// save; writes from outside the daemon (the CLI) are still picked up
    /// because the cache is keyed by the file's mtime + length.
    pub(crate) fn invalidate_jobs_cache(&self) {
        *self.jobs_cache.lock().expect("jobs cache poisoned") = None;
    }

    /// The parsed job list, re-read from disk only when `jobs.json`
    /// changes. (Core's `Jobs` caches the same way internally, so the
    /// 20s tick's `take_due` stats instead of re-parsing too.)
    pub(crate) fn cached_jobs(&self) -> Result<Vec<Job>, OpError> {
        let key = self.jobs_key();
        {
            let cache = self.jobs_cache.lock().expect("jobs cache poisoned");
            if let Some((k, all)) = cache.as_ref()
                && *k == key
            {
                return Ok((**all).clone());
            }
        }
        let all = self
            .jobs
            .list()
            .map_err(|e| OpError::new(ErrorCode::Internal, e.to_string()))?;
        if self.jobs_key() == key {
            let mut cache = self.jobs_cache.lock().expect("jobs cache poisoned");
            *cache = Some((key, Arc::new(all.clone())));
        }
        Ok(all)
    }

    pub(crate) fn job_reply(&self, bot: Option<&str>) -> Result<Reply, OpError> {
        let all = self.cached_jobs()?;
        Ok(Reply::Jobs(
            all.into_iter()
                .filter(|j| bot.is_none_or(|b| j.bot == b))
                .map(|j| JobInfo {
                    id: j.id,
                    bot: j.bot,
                    name: j.name,
                    kind: j.kind,
                    cron: j.cron,
                    task: j.task,
                    script: j.script,
                    secrets: j.secrets,
                    enabled: j.enabled,
                    next_run_ms: j.next_run_ms,
                    last_status: j.last_status,
                    last_run_ms: j.last_run_ms,
                    last_summary: j.last_summary,
                })
                .collect(),
        ))
    }

    fn running_runs(&self) -> Vec<RunInfo> {
        self.journal
            .store()
            .list_runs(None, None, 200)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.status == RunStatus::Running)
            .collect()
    }

    /// Live context usage (percent of the run model's window) for each
    /// running run in `runs`, computed the same honest way snapshots are
    /// enriched (`subscribe_snapshot` → `enrich_snapshot_usage`: estimate
    /// over the frozen system prompt + the sub-session's log, window from
    /// the settings override or the run model's built-in window). Best
    /// effort per run: any failure (no session, no events/usage yet, a
    /// snapshot that cannot load) leaves `context_pct` as `None` — the
    /// desktop strip renders `—`; the op never fails over this.
    pub(crate) fn enrich_runs_context(&self, runs: &mut [RunInfo]) {
        for run in runs.iter_mut() {
            if run.status != RunStatus::Running {
                continue;
            }
            run.context_pct = self.run_context_pct(run);
        }
    }

    /// Steer a running delegated sub-agent: validate the run belongs to
    /// `bot`, is a delegate run, and is still running with a live turn,
    /// then append the steering message to the sub session's log. The
    /// sub-agent's loop picks it up at its next step boundary (see
    /// `Agent::refresh_log`); nothing is aborted mid-step and no event
    /// is appended on any error path. Paused/blocked runs are rejected:
    /// their rows are already terminal with no automatic resume, so a
    /// recorded steer might never be consumed. This never routes
    /// through the attended message queue (`MessageQueued`/`drain_queue`),
    /// which for run sessions strands or spawns zombie turns.
    pub(crate) fn message_sub_run(
        &self,
        bot: &str,
        run_id: &str,
        text: &str,
    ) -> Result<RunInfo, String> {
        let text = clip(text, 8000);
        if text.trim().is_empty() {
            return Err("`message` is required".into());
        }
        let run = self
            .journal
            .store()
            .get_run(run_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no such sub-agent run {run_id}: not found"))?;
        if run.bot != bot {
            return Err(format!(
                "sub-agent run {run_id} belongs to another wot, not @{bot}"
            ));
        }
        if run.status != RunStatus::Running {
            return Err(format!(
                "sub-agent run {run_id} is not running (already {}) \u{2014} \
                 start a new sub-agent to continue the work",
                status_word(run.status)
            ));
        }
        if run.kind != "delegate" {
            return Err(format!(
                "sub-agent run {run_id} is a {} run, not a delegated sub-agent; \
                 only a running delegated sub-agent can be steered",
                run.kind
            ));
        }
        let Some(session) = run.session.clone() else {
            return Err(format!(
                "sub-agent run {run_id} has no sub-agent session to message"
            ));
        };
        let steer_id = format!("steer-{}", TurnId::new().0);
        let event = wot_protocol::SessionEvent::SteerReceived {
            turn: TurnId::new(),
            id: steer_id.clone(),
            from_bot: bot.to_owned(),
            text,
        };
        // Check + append under the running-map lock: a run whose turn has
        // ended (token removed) is rejected here even if its row still
        // reads Running in the finish window. The residue — a turn that
        // ends after the append but before its next step — is inherent:
        // the steer is durably in the log for any later resume/rebuild.
        {
            let running = self.running.lock().expect("running map poisoned");
            if !running.contains_key(&SessionId(session.clone())) {
                return Err(format!(
                    "sub-agent run {run_id} is not running (already {}); \
                     its turn has ended",
                    status_word(run.status)
                ));
            }
            self.journal
                .append(
                    &SessionId(session),
                    &event,
                    // The steer id is the append idempotency key: the
                    // same id can never land twice (tool-level retries
                    // generate a fresh id per call, so a repeated parent
                    // call is a new, deliberate steer).
                    Some(&steer_id),
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(run)
    }

    /// Stop a running sub-agent. `bot` limits it to that wot's own runs.
    pub(crate) fn cancel_run(&self, bot: Option<&str>, id: &str) -> bool {
        let Ok(Some(run)) = self.journal.store().get_run(id) else {
            return false;
        };
        if run.status != RunStatus::Running || bot.is_some_and(|b| b != run.bot) {
            return false;
        }
        let Some(session) = run.session.map(SessionId) else {
            return false;
        };
        match self
            .running
            .lock()
            .expect("running map poisoned")
            .get(&session)
        {
            Some(t) => {
                t.cancel();
                true
            }
            None => false,
        }
    }

    /// The sub-agent's system prompt: global prompts + bot persona + rules of unattended work.
    pub(crate) fn sub_agent_prompt(&self, bot: &BotId, session: &SessionId) -> String {
        let body = format!(
            "# Working as a sub-agent\n\n\
             - You run unattended: nobody can answer questions or approve anything. Do the task \
             completely on your own. Make reasonable choices and say what you assumed.\n\
             - You work in @{bot}'s workspace. You can recall memory and list/load skills \
             (feedback allowed), not change them.\n\
             - Reading and editing inside the workspace is free. Anything riskier (commands that \
             change things, network calls, credentials) is reviewed by a guardian. If it refuses, do \
             not look for another way around it: say so in your report.\n\
             - You cannot message other wots, schedule jobs or start sub-agents. The agent that \
             delegated to you may steer you mid-run: such a message arrives at your next step as a \
             user message starting `[Steering message from the parent agent` — follow it (it may \
             change or narrow the task) unless your original task forbids it.\n\
             - You cannot create wots or add MCP servers; those need a watching user.\n\
             - Never print or store credentials. For secrets the owner allowed, use \
             `{{{{secret:NAME}}}}` with `http`, or `secrets` with `bash` (see `secret` list).\n\
             - Finish with a short report: what you did, what you found, anything the owner should \
             know. Only this last message is delivered, nothing you wrote before it, so put every \
             result in it. The last line must be `STATUS: success` or `STATUS: failed - <reason>`."
        );
        self.compose_prompt(
            bot,
            session,
            &format!("# You are a sub-agent of @{bot}"),
            &body,
        )
    }

    /// Run a sub-agent in a new session. Returns at once with the (running) record.
    pub(crate) fn start_sub_agent(self: &Arc<Self>, r: SubRun) -> Result<RunInfo, OpError> {
        let running = self.running_runs();
        if running.len() >= MAX_RUNNING
            || running.iter().filter(|x| x.bot == r.bot).count() >= MAX_RUNNING_PER_BOT
        {
            return Err(OpError::new(
                ErrorCode::Busy,
                "too many sub-agents are running; try again when one has finished",
            ));
        }
        let backend = self
            .llm
            .backend()
            .map_err(|m| OpError::new(ErrorCode::Unauthorized, m))?;
        let bot = BotId(r.bot.clone());
        let store = self.journal.store();
        let workspace = match &r.workspace {
            Some(w) => w.clone(),
            None => {
                let dir = self.bots.dir(&bot.0);
                std::fs::create_dir_all(&dir).map_err(|e| {
                    OpError::new(
                        ErrorCode::Internal,
                        format!("creating {}: {e}", dir.display()),
                    )
                })?;
                dir.to_string_lossy().into_owned()
            }
        };
        let session = store.create_session(&bot, Some(&workspace))?;
        store.set_session_kind(&session, if r.kind == "job" { "job" } else { "sub" })?;
        let mut run = RunInfo {
            id: new_run_id(),
            bot: r.bot.clone(),
            kind: r.kind.to_owned(),
            job_id: r.job_id.clone(),
            name: r.name.clone(),
            task: clip(&r.task, 500),
            status: RunStatus::Running,
            report: String::new(),
            session: Some(session.0.clone()),
            parent_session: r.parent_session.clone(),
            started_ms: memory::now_ms(),
            finished_ms: None,
            // Provisional (the wot's ask); replaced with the resolved
            // model/effort `turn_config` actually settles on, below.
            model: r.spec.model.clone(),
            effort: Some(
                r.spec
                    .effort
                    .clone()
                    .unwrap_or_else(|| "auto".to_string())
                    .to_ascii_lowercase(),
            ),
            context_pct: None,
        };
        store.create_run(&run)?;

        let options = TurnOptions {
            models: r.spec.model.clone().into_iter().collect(),
            effort: match r.spec.effort.as_deref() {
                Some("none") => Some(wot_protocol::EffortChoice::None),
                Some("minimal") => Some(wot_protocol::EffortChoice::Minimal),
                Some("low") => Some(wot_protocol::EffortChoice::Low),
                Some("medium") => Some(wot_protocol::EffortChoice::Medium),
                Some("high") => Some(wot_protocol::EffortChoice::High),
                Some("xhigh") => Some(wot_protocol::EffortChoice::XHigh),
                Some("max") => Some(wot_protocol::EffortChoice::Max),
                Some("auto") => Some(wot_protocol::EffortChoice::Auto),
                _ => None,
            },
            ..TurnOptions::default()
        };
        let cfg = match self.turn_config(&session, &options) {
            Ok(c) => c,
            Err(e) => {
                let _ = store.finish_run(&run.id, RunStatus::Failed, &e.message, memory::now_ms());
                return Err(e);
            }
        };
        let mut cfg = cfg;
        // Record what this sub-agent will actually run with: the first
        // resolved model (the wot's pick, or the saved default) and the
        // resolved effort (`auto` when the model/settings settle on none),
        // so inherited sub-agents display truthfully too.
        run.model = cfg.models.first().cloned().or_else(|| r.spec.model.clone());
        run.effort = Some(
            cfg.effort
                .map(|e| e.to_string())
                .or_else(|| r.spec.effort.clone())
                .unwrap_or_else(|| "auto".to_string())
                .to_ascii_lowercase(),
        );
        let _ = store.set_run_resolution(&run.id, run.model.as_deref(), run.effort.as_deref());
        cfg.allowed_tools = r.spec.tools.clone();
        let agent = Agent::new(
            self.journal.clone(),
            backend,
            Arc::new(AutoApprover(ApprovalDecision::Deny)),
            cfg,
        );
        let token = self.shutdown.child_token();
        self.running
            .lock()
            .expect("running map poisoned")
            .insert(session.clone(), token.clone());

        let me = self.clone();
        let started = run.clone();
        let start_seq = store.last_seq(&session).unwrap_or(0);
        tokio::spawn(async move {
            let key = format!("start-{}", started.id);
            let result = agent.run_turn(&session, &r.text, &key, &token).await;
            let (status, report) = me.sub_outcome(&session, result);
            me.running
                .lock()
                .expect("running map poisoned")
                .remove(&session);
            me.finish_run(&started, status, &report);
            me.index_session(&session, start_seq);
            if r.report_to_parent
                && let Some(parent) = r.parent_session
            {
                let text = format!(
                    "[Sub-agent \"{}\" finished: {}]\n{}",
                    started.name,
                    status_word(status),
                    clip(&report, 6000)
                );
                let _ = me.send_message(
                    SessionId(parent),
                    text,
                    format!("sub-{}", started.id),
                    TurnOptions::default(),
                );
            }
        });
        Ok(run)
    }

    /// Record the end of a run (and on its job).
    fn finish_run(&self, run: &RunInfo, status: RunStatus, report: &str) {
        let now = memory::now_ms();
        let store = self.journal.store();
        let _ = store.finish_run(&run.id, status, report, now);
        if let Some(job) = &run.job_id {
            let _ = self.jobs.record_run(job, now, status, &clip(report, 200));
            self.invalidate_jobs_cache();
            let _ = store.prune_runs(job, KEEP_RUNS);
        }
        self.run_finished.notify_waiters();
    }

    /// Turn how a sub-agent's turn ended into a status and a report.
    fn sub_outcome(
        &self,
        session: &SessionId,
        result: Result<TurnOutcome, wot_core::agent::AgentError>,
    ) -> (RunStatus, String) {
        // Only the Failed/Paused arms ever read the log, and each needs
        // just its newest matching event — load those rows lazily
        // instead of parsing the whole log on every outcome (the
        // Completed arm reads only the final message).
        let store = self.journal.store();
        match result {
            Ok(TurnOutcome::Completed) => {
                let text = store
                    .final_assistant_message(session)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let failed = text
                    .lines()
                    .rev()
                    .find(|l| l.trim_start().to_ascii_uppercase().starts_with("STATUS:"))
                    .is_some_and(|l| l.to_ascii_lowercase().contains("fail"));
                (
                    if failed {
                        RunStatus::Failed
                    } else {
                        RunStatus::Succeeded
                    },
                    text,
                )
            }
            Ok(TurnOutcome::Failed) => {
                let why = store
                    .last_turn_failed_message(session)
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| "the run failed".into());
                (RunStatus::Failed, why)
            }
            Ok(TurnOutcome::Cancelled) => (RunStatus::Cancelled, "cancelled".into()),
            Ok(TurnOutcome::Paused) => {
                let reason = store.last_pause_reason(session).ok().flatten();
                match reason {
                    Some(PauseReason::NeedsApproval { detail }) => (
                        RunStatus::Blocked,
                        format!("blocked, needs the owner: {detail}"),
                    ),
                    Some(
                        PauseReason::Stuck { detail }
                        | PauseReason::SpendCap { detail }
                        | PauseReason::GuardianDenied { detail },
                    ) => (RunStatus::Incomplete, detail),
                    _ => (RunStatus::Incomplete, "paused".into()),
                }
            }
            Ok(TurnOutcome::Duplicate) => (RunStatus::Failed, "duplicate start".into()),
            Err(e) => (RunStatus::Failed, format!("internal error: {e}")),
        }
    }

    /// Start a job's run now. `late_ms` is how late it is (for the prompt).
    pub(crate) fn run_job(self: &Arc<Self>, job: &Job, late_ms: i64) -> Result<(), OpError> {
        if !self.bots.exists(&job.bot) {
            let _ = self.jobs.record_run(
                &job.id,
                memory::now_ms(),
                RunStatus::Failed,
                "the wot no longer exists",
            );
            self.invalidate_jobs_cache();
            return Err(OpError::new(
                ErrorCode::NotFound,
                "the wot no longer exists",
            ));
        }
        let still = self
            .journal
            .store()
            .list_runs(Some(&job.id), None, 1)?
            .first()
            .is_some_and(|r| r.status == RunStatus::Running);
        if still {
            return Err(OpError::new(
                ErrorCode::Busy,
                "the previous run of this job is still running",
            ));
        }
        let result = if job.kind == SCRIPT {
            self.start_script(job)
        } else {
            self.start_agent_job(job, late_ms).map(|_| ())
        };
        if let Err(e) = &result {
            let _ = self.jobs.record_run(
                &job.id,
                memory::now_ms(),
                RunStatus::Failed,
                &format!("could not start: {}", e.message),
            );
            self.invalidate_jobs_cache();
        }
        result
    }

    fn start_agent_job(self: &Arc<Self>, job: &Job, late_ms: i64) -> Result<RunInfo, OpError> {
        let slug: String = job
            .name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let notes = self
            .bots
            .dir(&job.bot)
            .join("jobs")
            .join(&slug)
            .join("notes.md");
        if let Some(dir) = notes.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let past = self
            .journal
            .store()
            .list_runs(Some(&job.id), None, 6)?
            .into_iter()
            .filter(|r| r.status != RunStatus::Running)
            .take(5)
            .map(|r| {
                format!(
                    "- {} {}: {}",
                    wot_core::jobs::fmt_local(r.started_ms),
                    status_word(r.status),
                    clip(&r.report, 400).replace('\n', " ")
                )
            })
            .collect::<Vec<_>>();
        let mut text = format!(
            "[Job \"{}\", run {}]\n\n{}\n",
            job.name,
            wot_core::jobs::fmt_local(memory::now_ms()),
            job.task
        );
        if !past.is_empty() {
            text.push_str(&format!(
                "\nWhat your previous runs reported (newest first):\n{}\n",
                past.join("\n")
            ));
        }
        text.push_str(&format!(
            "\nNotes file for this job: {} — read it first if it exists, and keep it short and \
             current with whatever a future run needs to know.\n",
            notes.display()
        ));
        if late_ms > 5 * 60_000 {
            text.push_str(&format!(
                "\n(This run is {} minutes late: the daemon was not running at the scheduled time.)\n",
                late_ms / 60_000
            ));
        }
        self.start_sub_agent(SubRun {
            bot: job.bot.clone(),
            name: job.name.clone(),
            task: job.task.clone(),
            kind: "job",
            job_id: Some(job.id.clone()),
            parent_session: None,
            report_to_parent: false,
            text,
            workspace: None,
            spec: Default::default(),
        })
    }

    /// A script job: run the shell script with no AI and record the exit status and output.
    fn start_script(self: &Arc<Self>, job: &Job) -> Result<(), OpError> {
        let dir = self.bots.dir(&job.bot);
        std::fs::create_dir_all(&dir).map_err(|e| {
            OpError::new(
                ErrorCode::Internal,
                format!("creating {}: {e}", dir.display()),
            )
        })?;
        let run = RunInfo {
            id: new_run_id(),
            bot: job.bot.clone(),
            kind: "job".into(),
            job_id: Some(job.id.clone()),
            name: job.name.clone(),
            task: format!(
                "script: {}",
                clip(job.script.lines().next().unwrap_or(""), 200)
            ),
            status: RunStatus::Running,
            report: String::new(),
            session: None,
            parent_session: None,
            started_ms: memory::now_ms(),
            finished_ms: None,
            // Script runs have no model or effort.
            model: None,
            effort: None,
            context_pct: None,
        };
        self.journal.store().create_run(&run)?;
        let me = self.clone();
        let job = job.clone();
        let script_token = me
            .script_cancel
            .lock()
            .expect("script cancel poisoned")
            .clone();
        tokio::spawn(async move {
            let ctx = ToolCtx {
                workspace: dir,
                global_access: false,
                memory: None,
                vault: Some(wot_core::vault::VaultCtx {
                    vault: me.vault.clone(),
                    bot: job.bot.clone(),
                }),
                jobs: None,
                delegator: None,
                background: None,
                wots: None,
                remote: None,
                sessions: None,
            };
            let result = tokio::select! {
                () = script_token.cancelled() => {
                    wot_core::tools::ToolResult::err("interrupted: the daemon is shutting down")
                }
                r = wot_core::tools::bash::BashTool.call(
                    &ctx,
                    json!({"command": job.script, "secrets": job.secrets, "timeout_secs": 900}),
                ) => r,
            };
            let output = me.vault.scrub(&job.bot, &result.output);
            let status = if result.ok {
                RunStatus::Succeeded
            } else {
                RunStatus::Failed
            };
            me.finish_run(&run, status, &clip(&output, 4000));
        });
        Ok(())
    }

    /// Run whatever is due. A run missed by more than 12 hours is skipped, not run late.
    pub fn job_tick(self: &Arc<Self>, now: i64) {
        let due = match self.jobs.take_due(now) {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!(error = %e, "reading jobs failed");
                return;
            }
        };
        // `take_due` may have advanced next_run times on disk.
        self.invalidate_jobs_cache();
        for (job, late) in due {
            if late > MAX_LATE_MS {
                let _ = self.jobs.record_run(
                    &job.id,
                    now,
                    RunStatus::Cancelled,
                    &format!("skipped: missed by {} hours", late / 3_600_000),
                );
                self.invalidate_jobs_cache();
                continue;
            }
            if let Err(e) = self.run_job(&job, late) {
                tracing::warn!(job = %job.name, bot = %job.bot, error = %e.message, "job run did not start");
            }
        }
    }
}

/// What the `delegate` and `job` tools use to reach the daemon.
pub(crate) struct Handle(pub Weak<Daemon>);

impl Delegator for Handle {
    fn start(
        &self,
        bot: &str,
        parent_session: &str,
        name: &str,
        task: &str,
        report_to_parent: bool,
        spec: wot_core::tools::delegate::SubSpec,
    ) -> Result<RunInfo, String> {
        let d = self.0.upgrade().ok_or("the daemon is shutting down")?;
        if task.trim().is_empty() {
            return Err("`task` is required".into());
        }
        let workspace = d
            .journal
            .store()
            .session_info(&SessionId(parent_session.to_owned()))
            .ok()
            .and_then(|(_, w)| w);
        d.start_sub_agent(SubRun {
            bot: bot.to_owned(),
            name: clip(name, 60),
            task: task.to_owned(),
            kind: "delegate",
            job_id: None,
            parent_session: Some(parent_session.to_owned()),
            report_to_parent,
            text: task.to_owned(),
            workspace,
            spec,
        })
        .map_err(|e| e.message)
    }

    fn wait<'a>(&'a self, run_id: &'a str) -> BoxFuture<'a, Option<RunInfo>> {
        Box::pin(async move {
            loop {
                let d = self.0.upgrade()?;
                let run = d.journal.store().get_run(run_id).ok().flatten()?;
                if run.status != RunStatus::Running {
                    return Some(run);
                }
                // Wake on the finish notification; the timeout is a
                // fallback for a finish that raced the registration
                // (and keeps latency bounded if a path ever finishes a
                // run without notifying).
                let notified = d.run_finished.notified();
                tokio::pin!(notified);
                if notified.as_mut().enable() {
                    // Already notified: loop and re-read the run.
                    continue;
                }
                tokio::select! {
                    _ = notified => {}
                    _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                }
            }
        })
    }

    fn get(&self, bot: &str, run_id: &str) -> Option<RunInfo> {
        let d = self.0.upgrade()?;
        let mut run = d
            .journal
            .store()
            .get_run(run_id)
            .ok()
            .flatten()
            .filter(|r| r.bot == bot)?;
        d.enrich_runs_context(std::slice::from_mut(&mut run));
        Some(run)
    }

    fn list(&self, bot: &str, job_id: Option<&str>, limit: u32) -> Vec<RunInfo> {
        let Some(d) = self.0.upgrade() else {
            return Vec::new();
        };
        let mut runs = d
            .journal
            .store()
            .list_runs(job_id, Some(bot), limit)
            .unwrap_or_default();
        d.enrich_runs_context(&mut runs);
        runs
    }

    fn message(&self, bot: &str, run_id: &str, text: &str) -> Result<RunInfo, String> {
        let d = self
            .0
            .upgrade()
            .ok_or_else(|| "the daemon is shutting down".to_string())?;
        d.message_sub_run(bot, run_id, text)
    }

    fn cancel(&self, bot: &str, run_id: &str) -> bool {
        self.0
            .upgrade()
            .is_some_and(|d| d.cancel_run(Some(bot), run_id))
    }
}

// Make `AGENT` used for documentation of the two kinds.
#[allow(dead_code)]
const _KINDS: [&str; 2] = [AGENT, SCRIPT];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::FixedProvider;
    use wot_core::journal::Journal;
    use wot_core::store::Store;
    use wot_core::testing::ScriptedLlm;
    use wot_protocol::Op;

    fn jobs_of(daemon: &Daemon) -> Vec<JobInfo> {
        match daemon.job_reply(None).unwrap() {
            Reply::Jobs(jobs) => jobs,
            _other => panic!("expected a jobs reply"),
        }
    }

    #[test]
    fn jobs_cache_invalidates_on_create_and_on_external_save() {
        let root =
            std::env::temp_dir().join(format!("wot-perf-jobs-{}", wot_protocol::TurnId::new()));
        std::fs::create_dir_all(&root).unwrap();
        let daemon = Daemon::new(
            Arc::new(Journal::new(Store::open_in_memory().unwrap())),
            Arc::new(FixedProvider(ScriptedLlm::new(vec![]))),
            wot_core::settings::Settings::default,
            root.join("bots"),
            Arc::new(wot_core::memory::MemoryStore::open_in_memory().unwrap()),
        );
        assert!(jobs_of(&daemon).is_empty());

        // Create through the daemon op (which invalidates explicitly).
        match daemon
            .handle(Op::CreateJob {
                bot: BotId("default".into()),
                name: "nightly".into(),
                kind: AGENT.into(),
                cron: "0 9 * * *".into(),
                task: "do the thing".into(),
                script: String::new(),
                secrets: vec![],
            })
            .unwrap()
        {
            Reply::Jobs(jobs) => assert_eq!(jobs.len(), 1),
            _other => panic!("expected a jobs reply"),
        }
        let jobs = jobs_of(&daemon);
        assert_eq!(jobs[0].name, "nightly");
        assert!(jobs[0].enabled);

        // A save that bypasses the daemon (the CLI writing jobs.json
        // directly) is picked up via the mtime+len key, no restart.
        daemon
            .jobs
            .set_enabled(&jobs[0].id, None, false, 1_700_000_000_000)
            .unwrap();
        let jobs = jobs_of(&daemon);
        assert!(!jobs[0].enabled, "external save must invalidate the cache");

        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn delegate_wait_wakes_when_the_run_finishes() {
        let root =
            std::env::temp_dir().join(format!("wot-perf-wait-{}", wot_protocol::TurnId::new()));
        std::fs::create_dir_all(&root).unwrap();
        let daemon = Daemon::new(
            Arc::new(Journal::new(Store::open_in_memory().unwrap())),
            Arc::new(FixedProvider(ScriptedLlm::new(vec![]))),
            wot_core::settings::Settings::default,
            root.join("bots"),
            Arc::new(wot_core::memory::MemoryStore::open_in_memory().unwrap()),
        );
        let run = RunInfo {
            id: "run-wait".into(),
            bot: "default".into(),
            kind: "delegate".into(),
            job_id: None,
            name: "sub".into(),
            task: "do it".into(),
            status: RunStatus::Running,
            report: String::new(),
            session: None,
            parent_session: None,
            started_ms: 1,
            finished_ms: None,
            model: None,
            effort: None,
            context_pct: None,
        };
        daemon.journal.store().create_run(&run).unwrap();
        let handle = Handle(Arc::downgrade(&daemon));
        let waiting = tokio::spawn(async move { handle.wait("run-wait").await });
        // Let the waiter reach its wait, then finish the run: the
        // notification (not a poll interval) must release it.
        tokio::time::sleep(Duration::from_millis(50)).await;
        daemon.finish_run(&run, RunStatus::Succeeded, "done");
        let got = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("waiter released promptly")
            .unwrap()
            .expect("waiter gets the run");
        assert_eq!(got.status, RunStatus::Succeeded);
        assert_eq!(got.report, "done");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A backend that delays every provider call, so tests can act while
    /// a sub-agent's step is still in flight (the probe's 3s-delay shape).
    struct DelayedLlm {
        inner: Arc<ScriptedLlm>,
    }

    impl wot_core::llm::LlmBackend for DelayedLlm {
        fn stream<'a>(
            &'a self,
            req: &'a wot_core::llm::ChatRequest,
            session_id: Option<&'a str>,
        ) -> BoxFuture<'a, Result<wot_core::llm::LlmStream, wot_core::llm::LlmError>> {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(2)).await;
                self.inner.stream(req, session_id).await
            })
        }
    }

    #[tokio::test]
    async fn parent_can_steer_a_running_sub_agent_and_run_sessions_reject_chat() {
        use wot_core::llm::{LlmEvent, TokenUsage};
        use wot_core::testing::say;

        let root = std::env::temp_dir().join(format!("wot-steer-{}", wot_protocol::TurnId::new()));
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("a.txt"), "hello\n").unwrap();
        let step1 = Ok(vec![
            LlmEvent::TextDelta("Reading the file first.".into()),
            LlmEvent::ToolCallDelta {
                index: 0,
                id: Some("c1".into()),
                name: Some("read".into()),
                arguments: Some(json!({"path": "a.txt"}).to_string()),
            },
            LlmEvent::Usage(TokenUsage {
                input_tokens: 42_000,
                output_tokens: 10,
                cached_tokens: 0,
            }),
            LlmEvent::Finish("tool_calls".into()),
        ]);
        let llm = ScriptedLlm::new(vec![
            step1,
            say("steered report\nSTATUS: success"),
            say("noted"),
        ]);
        let backend: Arc<dyn wot_core::llm::LlmBackend> =
            Arc::new(DelayedLlm { inner: llm.clone() });
        let daemon = Daemon::new(
            Arc::new(Journal::new(Store::open_in_memory().unwrap())),
            Arc::new(FixedProvider(backend)),
            wot_core::settings::Settings::default,
            root.join("bots"),
            Arc::new(wot_core::memory::MemoryStore::open_in_memory().unwrap()),
        );
        let store = daemon.journal.store();
        let parent = store
            .create_session(&BotId("default".into()), Some(&ws.to_string_lossy()))
            .unwrap();
        let handle = Handle(Arc::downgrade(&daemon));
        let run = handle
            .start(
                "default",
                &parent.0,
                "scout",
                "read a.txt then report",
                true,
                wot_core::tools::delegate::SubSpec {
                    model: Some("fake-sub".into()),
                    effort: Some("high".into()),
                    tools: None,
                },
            )
            .unwrap();
        // Resolved at spawn (not only after finish), on the running row.
        assert_eq!(run.model.as_deref(), Some("fake-sub"));
        assert_eq!(run.effort.as_deref(), Some("high"));
        let sub_session = SessionId(run.session.clone().unwrap());

        // Wait until the sub-agent's first step is in flight (its task
        // message is committed; the provider call is still delayed).
        for _ in 0..200 {
            let events = store.events_since(&sub_session, 0).unwrap();
            if events
                .iter()
                .any(|(_, e)| matches!(e, wot_protocol::SessionEvent::UserMessage { .. }))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }

        // Generic chat to a run session is rejected outright (running),
        // never queued: no MessageQueued, no zombie turn later.
        let err = match daemon.handle(Op::SendMessage {
            session: sub_session.clone(),
            text: "hello?".into(),
            idempotency_key: "zombie-1".into(),
            options: TurnOptions::default(),
            attachments: Vec::new(),
        }) {
            Ok(_) => panic!("chat to a running run session must be rejected"),
            Err(e) => e,
        };
        assert!(err.message.contains("does not accept"), "{err:?}");

        // Steer it mid-run through the delegate channel.
        let steered = handle
            .message("default", &run.id, "STEER_TOKEN focus tests")
            .unwrap();
        assert_eq!(steered.name, "scout");

        // While step 2 is in flight, list_runs reports the running row
        // with resolved model/effort and a context % from the last Usage.
        let mut running_snap = None;
        for _ in 0..200 {
            match daemon
                .handle(Op::ListRuns {
                    job: None,
                    bot: Some(BotId("default".into())),
                    limit: Some(10),
                })
                .unwrap()
            {
                Reply::Runs(mut runs) => {
                    let r = runs.drain(..).find(|r| r.id == run.id).unwrap();
                    if r.context_pct.is_some() {
                        running_snap = Some(r);
                        break;
                    }
                }
                _other => panic!("expected runs reply"),
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let running_snap = running_snap.expect("context_pct while running");
        assert_eq!(running_snap.status, RunStatus::Running);
        assert_eq!(running_snap.model.as_deref(), Some("fake-sub"));
        assert_eq!(running_snap.effort.as_deref(), Some("high"));
        let pct = running_snap.context_pct.unwrap();
        assert!((32.0..33.5).contains(&pct), "42k/128k window: {pct}");

        // The run completes normally; waiting returns its report.
        let done = tokio::time::timeout(Duration::from_secs(15), handle.wait(&run.id))
            .await
            .expect("run finishes")
            .expect("run present");
        assert_eq!(done.status, RunStatus::Succeeded);
        assert_eq!(
            done.report, "steered report\nSTATUS: success",
            "the final message only, not the notes before it"
        );

        // The sub-agent's second provider request carries the steer
        // exactly once; the first predates it.
        let reqs = llm.requests();
        assert!(reqs.len() >= 2);
        let second = &reqs[1];
        assert_eq!(
            second
                .messages
                .iter()
                .filter(|m| {
                    m.content
                        .as_deref()
                        .is_some_and(|c| c.contains("STEER_TOKEN"))
                })
                .count(),
            1
        );
        assert!(
            !serde_json::to_string(&reqs[0].messages)
                .unwrap()
                .contains("STEER_TOKEN")
        );
        // Rebuild over the prefix the second request was built from
        // (through the batch's ToolCallFinished) reproduces it exactly.
        let events = store.events_since(&sub_session, 0).unwrap();
        let finished_seq = events
            .iter()
            .find_map(|(seq, e)| match e {
                wot_protocol::SessionEvent::ToolCallFinished { .. } => Some(*seq),
                _ => None,
            })
            .unwrap();
        let system = second.messages[0].content.clone().unwrap_or_default();
        let prefix: Vec<_> = events
            .iter()
            .filter(|(seq, _)| *seq <= finished_seq)
            .cloned()
            .collect();
        let rebuilt = wot_core::history::build_messages(&system, &prefix);
        assert_eq!(
            serde_json::to_string(&second.messages).unwrap(),
            serde_json::to_string(&rebuilt).unwrap()
        );

        // Errors: unknown id, another bot's run, finished run — all tool
        // errors from the daemon's point of view, no event appended.
        let e = handle.message("default", "run-nope", "hi").unwrap_err();
        assert!(e.contains("not found"), "unknown: {e}");
        let e = handle.message("other-bot", &run.id, "hi").unwrap_err();
        assert!(e.contains("another wot"), "other bot: {e}");
        let e = handle.message("default", &run.id, "hi").unwrap_err();
        assert!(e.contains("not running"), "finished: {e}");
        assert!(e.contains("succeeded"), "finished names status: {e}");
        let steer_count = store
            .events_since(&sub_session, 0)
            .unwrap()
            .iter()
            .filter(|(_, e)| matches!(e, wot_protocol::SessionEvent::SteerReceived { .. }))
            .count();
        assert_eq!(steer_count, 1, "failed steers append nothing");

        // A second generic send after the finish is still rejected: no
        // queued message drains into a zombie turn with widened tools.
        let err = match daemon.handle(Op::SendMessage {
            session: sub_session.clone(),
            text: "anyone there?".into(),
            idempotency_key: "zombie-2".into(),
            options: TurnOptions::default(),
            attachments: Vec::new(),
        }) {
            Ok(_) => panic!("chat to a finished run session must be rejected"),
            Err(e) => e,
        };
        assert!(err.message.contains("does not accept"), "{err:?}");
        let events = store.events_since(&sub_session, 0).unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|(_, e)| matches!(e, wot_protocol::SessionEvent::UserMessage { .. }))
                .count(),
            1,
            "only the original task user message"
        );
        assert!(
            !events
                .iter()
                .any(|(_, e)| matches!(e, wot_protocol::SessionEvent::MessageQueued { .. })),
            "nothing was ever queued in the run session"
        );

        // The report still arrives in the parent session as before.
        let mut delivered = false;
        for _ in 0..200 {
            let parent_events = store.events_since(&parent, 0).unwrap();
            if parent_events.iter().any(|(_, e)| match e {
                wot_protocol::SessionEvent::UserMessage { text, .. } => {
                    text.contains("steered report")
                }
                _ => false,
            }) {
                delivered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(delivered, "report delivered to the parent session");

        let _ = std::fs::remove_dir_all(root);
    }
}
