//! Jobs & Runs page: scheduled jobs (cron, daemon local time) and their runs.
//!
//! Wire shapes mirror `crates/protocol/src/op.rs` (`ListJobs`/`CreateJob`/
//! `SetJob`/`DeleteJob`/`RunJob`/`ListRuns`/`CancelRun`) and
//! `crates/protocol/src/secret.rs` (`JobInfo`/`RunInfo`, where `RunStatus`
//! serialises snake_case: `running`/`succeeded`/`failed`/`blocked`/
//! `incomplete`/`cancelled`). Replies arrive as `ServerMessage::Jobs`
//! (`{jobs: [...]}`) and `ServerMessage::Runs` (`{runs: [...]}`).
//!
//! Two job kinds: `agent` (a sub-agent does `task` each run) and `script`
//! (the shell `script` runs with no AI, optionally with vault secrets as env
//! vars). Neither kind reports back to the owning wot; results are recorded
//! on the job/run and shown here. The daemon keeps the last 30 runs per job.
use crate::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// One scheduled job, as delivered in a `jobs` reply (`JobInfo`).
#[derive(Clone, Debug)]
pub struct JobRow {
    pub id: String,
    pub bot: String,
    pub name: String,
    /// `agent` | `script`.
    pub kind: String,
    /// 5-field cron, in the daemon's local time.
    pub cron: String,
    /// agent jobs: what the sub-agent should do.
    pub task: String,
    /// script jobs: the shell script that runs.
    pub script: String,
    /// Vault secrets the script gets as environment variables.
    pub secrets: Vec<String>,
    pub enabled: bool,
    pub next_run_ms: Option<i64>,
    /// Status of the most recent run (a `RunStatus` wire string), if any.
    pub last_status: Option<String>,
    pub last_run_ms: Option<i64>,
    pub last_summary: Option<String>,
}

/// One run of a job (or a delegated sub-agent), as delivered in a `runs`
/// reply (`RunInfo`). `status` is a `RunStatus` wire string.
#[derive(Clone, Debug)]
pub struct RunRow {
    pub id: String,
    pub bot: String,
    pub kind: String,
    pub job_id: Option<String>,
    pub name: String,
    pub task: String,
    pub status: String,
    pub report: String,
    pub session: Option<String>,
    /// Session that spawned this run (delegated runs only; cron job runs
    /// have none). The chat sub-agent strip matches on this.
    pub parent_session: Option<String>,
    pub started_ms: i64,
    pub finished_ms: Option<i64>,
    /// Resolved model/effort the sub-agent runs with (absent on older
    /// daemons; script runs have neither).
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Live context usage percent for running runs (daemon-computed on
    /// read); absent/`None` renders as `—` in the strip.
    pub context_pct: Option<f64>,
}

pub struct JobsState {
    /// Validation / action message shown in the create card (red when set).
    pub status: String,
    /// Create form: `"agent"` or `"script"`.
    pub form_kind: String,
    pub form_name: TextEdit,
    pub form_cron: TextEdit,
    /// Task (agent kind) or script (script kind), depending on `form_kind`.
    pub form_body: TextEdit,
    /// Comma-separated vault secret names (script kind only).
    pub form_secrets: TextEdit,
    pub jobs: Vec<JobRow>,
    pub runs: Vec<RunRow>,
    /// Run ids whose report is expanded.
    pub expanded: HashSet<String>,
    /// Job ids armed for delete confirmation (second tap deletes).
    pub armed_delete: HashSet<String>,
    /// Demo rows were seeded (or real data fetched): don't reseed over edits.
    /// V3 global rail: open state, drill level (1 routines / 2 runs / 3 detail), selections.
    pub rail_open: bool,
    pub rail_level: u32,
    pub selected_job: Option<String>,
    pub selected_run: Option<String>,
    /// `(run id, message)` when a `cancel_run` send failed, shown in that
    /// run's L3 detail instead of silently refreshing over the failure.
    pub cancel_error: Option<(String, String)>,
    /// Jobs table live search.
    pub query: TextEdit,
    /// Optional kind filter (`None` = all, or `"agent"`, `"script"`).
    pub filter_kind: Option<String>,
    /// Optional enabled filter (`None` = all, `Some(true)` = enabled, `Some(false)` = paused).
    pub filter_enabled: Option<bool>,
    /// Whether the create-job card is open.
    pub show_create: bool,
    /// Poll-clock (`State.clock_t`) of the last jobs/runs refresh, so the
    /// ~10s freshness poll in `main::poll` can pace itself.
    pub last_refresh_t: f64,
    pub seeded: bool,
    /// Fold-site generations (F7): bumped wherever `jobs`/`runs` are
    /// replaced or mutated in production (list replies, demo seed,
    /// offline create/enable/delete/run/cancel), keying the
    /// poll-cached derived indices below.
    pub jobs_gen: u64,
    pub runs_gen: u64,
    /// Jobs page selected wot override (empty = the displayed wot). The
    /// docked rail always stays scoped to the displayed wot.
    pub loaded_bot: String,
    /// Bot the open create-job card creates for (empty = the Jobs page bot).
    /// Captured when opening so create-from-rail targets the rail's wot.
    pub create_bot: String,
    /// Bot scope of in-flight bot-scoped `list_jobs`/`create_job`/`run_job`
    /// replies keyed by request id, so replies for the Jobs page bot merge
    /// without clobbering the docked rail's wot (and vice versa).
    pub jobs_reqs: HashMap<String, String>,
    /// Bot scope of in-flight `list_runs` replies keyed by request id.
    pub runs_reqs: HashMap<String, String>,
    /// Poll-cached table filter (indices into `jobs` matching
    /// `query`), computed by `ensure_jobs_cache` — the view no longer
    /// clones every job (task/script text included) or lowercases
    /// five fields per job per frame.
    pub filtered_idx: Vec<usize>,
    /// Poll-cached running set: job ids with a running run, built
    /// once per change instead of an O(runs) scan per job per view.
    pub running_jobs: HashSet<String>,
    /// Poll-cached rail indices: this wot's jobs (L1 routines) and
    /// its running job runs (L1 running section), into `jobs`/`runs`.
    pub rail_job_idx: Vec<usize>,
    pub rail_running_idx: Vec<usize>,
    /// True once `ensure_jobs_cache` validated the cache this poll.
    pub cache_fresh: bool,
    /// Cache-input snapshot the derived indices were computed from.
    pub cache_jobs_gen: u64,
    pub cache_runs_gen: u64,
    pub cache_jobs_len: usize,
    pub cache_runs_len: usize,
    pub cache_query: String,
    pub cache_filter_kind: Option<String>,
    pub cache_filter_enabled: Option<bool>,
    pub cache_owner: String,
    pub cache_page_bot: String,
    pub cache_armed: Vec<String>,
    pub cache_valid: bool,
    /// Bumped on every cache recompute; the table's virtual-rows
    /// version input (with `rail_open`).
    pub filtered_gen: u64,
}

impl Default for JobsState {
    fn default() -> Self {
        Self {
            status: String::new(),
            form_kind: "agent".to_string(),
            form_name: TextEdit::new(""),
            form_cron: TextEdit::new(""),
            form_body: TextEdit::new(""),
            form_secrets: TextEdit::new(""),
            jobs: Vec::new(),
            runs: Vec::new(),
            expanded: HashSet::new(),
            armed_delete: HashSet::new(),
            rail_open: false,
            rail_level: 1,
            selected_job: None,
            selected_run: None,
            cancel_error: None,
            query: TextEdit::new(""),
            filter_kind: None,
            filter_enabled: None,
            show_create: false,
            last_refresh_t: -100.0,
            seeded: false,
            jobs_gen: 0,
            runs_gen: 0,
            loaded_bot: String::new(),
            create_bot: String::new(),
            jobs_reqs: HashMap::new(),
            runs_reqs: HashMap::new(),
            filtered_idx: Vec::new(),
            running_jobs: HashSet::new(),
            rail_job_idx: Vec::new(),
            rail_running_idx: Vec::new(),
            cache_fresh: false,
            cache_jobs_gen: 0,
            cache_runs_gen: 0,
            cache_jobs_len: 0,
            cache_runs_len: 0,
            cache_query: String::new(),
            cache_filter_kind: None,
            cache_filter_enabled: None,
            cache_owner: String::new(),
            cache_page_bot: String::new(),
            cache_armed: Vec::new(),
            cache_valid: false,
            filtered_gen: 0,
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

/// The wot the docked rail and its preview belong to: the currently
/// displayed wot. Create-from-rail and rail refreshes use this.
fn owner_bot(s: &State) -> String {
    let b = s.display_bot();
    if b.trim().is_empty() {
        s.default_bot()
    } else {
        b
    }
}

/// The wot the Jobs settings section shows: a selected bot-chip override
/// (`loaded_bot`), else the displayed wot. Table/search/create-from-page
/// use this; the docked rail stays on `owner_bot`.
fn page_bot(s: &State) -> String {
    let b = if s.jobs.loaded_bot.trim().is_empty() {
        s.display_bot()
    } else {
        s.jobs.loaded_bot.trim().to_string()
    };
    if b.trim().is_empty() {
        s.default_bot()
    } else {
        b
    }
}

/// The wot the open create-job card creates for: captured bot (rail vs
/// page) when set, else the Jobs page bot.
fn create_owner_bot(s: &State) -> String {
    if s.jobs.create_bot.trim().is_empty() {
        page_bot(s)
    } else {
        s.jobs.create_bot.trim().to_string()
    }
}

/// `list_jobs` op, scoped to one wot. The winner's Jobs table has no
/// All-wots scope toggle (search only), so the table, the rail and the
/// create card are all current-wot surfaces and fetch one wot's jobs.
fn jobs_list_op(bot: &str) -> Value {
    serde_json::json!({ "type": "list_jobs", "bot": bot })
}

/// `list_runs` op, scoped to one wot: the global newest-30 window could
/// push this wot's running run out entirely, making the preview card and
/// the derived Running states falsely report not-running.
pub(crate) fn runs_list_op(bot: &str) -> Value {
    serde_json::json!({ "type": "list_runs", "job": null, "bot": bot, "limit": 30 })
}

fn refresh_with_bots(s: &mut State, extra: &[String]) {
    s.jobs.last_refresh_t = s.clock_t;
    if !s.connected {
        return;
    }
    let mut bots: Vec<String> = Vec::new();
    let push = |bots: &mut Vec<String>, bot: String| {
        if !bot.is_empty() && !bots.iter().any(|b| b == &bot) {
            bots.push(bot);
        }
    };
    push(&mut bots, owner_bot(s));
    if settings_page::on_page(s, settings_page::RailDest::Jobs) {
        push(&mut bots, page_bot(s));
    }
    for bot in extra {
        push(&mut bots, bot.clone());
    }
    for bot in bots {
        let jobs_req = s.next_req();
        if send_op_with_id(s, jobs_req.clone(), jobs_list_op(&bot)) {
            s.jobs.jobs_reqs.insert(jobs_req, bot.clone());
        }
        let runs_req = s.next_req();
        if send_op_with_id(s, runs_req.clone(), runs_list_op(&bot)) {
            s.jobs.runs_reqs.insert(runs_req, bot);
        }
    }
}

fn refresh(s: &mut State) {
    refresh_with_bots(s, &[]);
}

/// Clear the rail drill selection back to L1. Called on every display-bot
/// change (see `main::poll`): the previous wot's selected job/run must not
/// leak into the new wot's L2/L3, whose lookups are also bot-filtered.
pub fn reset_rail_selection(s: &mut State) {
    s.jobs.selected_job = None;
    s.jobs.selected_run = None;
    s.jobs.rail_level = 1;
}

/// Drop rail selections that a fresh jobs/runs reply no longer contains:
/// job gone -> clear job+run and return to L1; run gone (job present) ->
/// clear the run and step back from L3 to L2. The L2/L3 "select …" empty
/// texts remain as a last-resort fallback.
fn prune_selection(s: &mut State) {
    if let Some(jid) = s.jobs.selected_job.clone() {
        if !s.jobs.jobs.iter().any(|j| j.id == jid) {
            reset_rail_selection(s);
            return;
        }
    }
    if let Some(rid) = s.jobs.selected_run.clone() {
        if !s.jobs.runs.iter().any(|r| r.id == rid) {
            s.jobs.selected_run = None;
            if s.jobs.rail_level > 2 {
                s.jobs.rail_level = 2;
            }
        }
    }
}

fn seed_demo(j: &mut JobsState) {
    // Demo-only rows (offline): bot matches the demo state's display wot
    // (`launch-bot`) so the rail's current-bot filter is populated.
    j.seeded = true;
    let now = now_ms();
    let jobs_json = serde_json::json!([
        {
            "id": "j1", "bot": "launch-bot", "name": "Daily briefing", "kind": "agent",
            "cron": "0 9 * * *", "task": "Summarize overnight mail and post the briefing",
            "script": "", "secrets": [], "enabled": true,
            "next_run_ms": now + 86_400_000, "last_status": "succeeded",
            "last_run_ms": now - 86_400_000, "last_summary": "Posted to #daily"
        },
        {
            "id": "j3", "bot": "launch-bot", "name": "Overnight sourcing", "kind": "agent",
            "cron": "0 1 * * *", "task": "Collect overnight leads and draft outreach notes",
            "script": "", "secrets": [], "enabled": true,
            "next_run_ms": now + 18_000_000, "last_status": "succeeded",
            "last_run_ms": now - 18_000_000, "last_summary": "12 leads drafted"
        },
        {
            "id": "j2", "bot": "launch-bot", "name": "Disk cleanup", "kind": "script",
            "cron": "0 3 * * 0", "task": "",
            "script": "#!/bin/sh\nset -eu\ndf -h / /tmp\nfind /tmp -type f -mtime +30 -delete\ndu -sh /tmp",
            "secrets": [], "enabled": true,
            "next_run_ms": now + 259_200_000, "last_status": "succeeded",
            "last_run_ms": now - 172_800_000, "last_summary": "exit 0 · /tmp cleaned 1.2G"
        },
        {
            "id": "j4", "bot": "launch-bot", "name": "Inbox sweep", "kind": "agent",
            "cron": "30 8 * * 1-5", "task": "Triage unread mail and flag anything urgent",
            "script": "", "secrets": [], "enabled": false,
            "next_run_ms": null, "last_status": null,
            "last_run_ms": null, "last_summary": null
        }
    ]);
    j.jobs = jobs_json
        .as_array()
        .map(|a| a.iter().map(parse_job).collect())
        .unwrap_or_default();
    let runs_json = serde_json::json!([
        {
            "id": "r1", "bot": "launch-bot", "kind": "job", "job_id": "j1",
            "name": "Daily briefing", "task": "Summarize overnight mail and post the briefing",
            "status": "running", "report": "", "session": "run-session-1",
            "parent_session": null, "started_ms": now - 240_000, "finished_ms": null
        },
        {
            "id": "r4", "bot": "launch-bot", "kind": "job", "job_id": "j3",
            "name": "Overnight sourcing", "task": "Collect overnight leads and draft outreach notes",
            "status": "succeeded",
            "report": "STATUS: success - 12 leads collected and outreach notes drafted.",
            "session": "run-session-4",
            "parent_session": null,
            "started_ms": now - 18_000_000, "finished_ms": now - 17_820_000
        },
        {
            "id": "r3", "bot": "launch-bot", "kind": "job", "job_id": "j1",
            "name": "Daily briefing", "task": "Summarize overnight mail and post the briefing",
            "status": "succeeded",
            "report": "STATUS: success - Posted the morning briefing to #daily.\n\nOvernight mail summarized: 14 threads, 3 needing a reply (flagged in the transcript).",
            "session": "run-session-3",
            "parent_session": null,
            "started_ms": now - 86_400_000, "finished_ms": now - 86_220_000
        },
        {
            "id": "r2", "bot": "launch-bot", "kind": "job", "job_id": "j2",
            "name": "Disk cleanup", "task": "script: #!/bin/sh",
            "status": "succeeded",
            "report": "exit 0\n$ df -h / /tmp\nFilesystem  Size  Used Avail Use%\n/dev/disk3s1  460G  310G  130G  71% /\n/tmp cleaned 1.2G\nDone.",
            "session": null, "parent_session": null,
            "started_ms": now - 172_800_000, "finished_ms": now - 172_752_000
        },
        {
            "id": "r5", "bot": "launch-bot", "kind": "job", "job_id": "j2",
            "name": "Disk cleanup", "task": "script: #!/bin/sh",
            "status": "failed",
            "report": "exit 1\nfind: /tmp/private: permission denied",
            "session": null, "parent_session": null,
            "started_ms": now - 259_200_000, "finished_ms": now - 259_140_000
        }
    ]);
    j.runs = runs_json
        .as_array()
        .map(|a| a.iter().map(parse_run).collect())
        .unwrap_or_default();
    j.armed_delete.clear();
    j.expanded.clear();
    j.jobs_gen = j.jobs_gen.wrapping_add(1);
    j.runs_gen = j.runs_gen.wrapping_add(1);
}

/// Freshness entry for the shell poll (`main::poll`): re-list jobs/runs
/// when the rail is open or the Jobs page is visible. No-op offline (the
/// demo seed is local), so demo scenes never churn.
pub fn refresh_now(s: &mut State) {
    refresh(s);
}

pub fn on_open(s: &mut State) {
    s.jobs.loaded_bot = s.display_bot();
    if !s.connected {
        if !s.jobs.seeded {
            seed_demo(&mut s.jobs);
        }
        return;
    }
    s.jobs.seeded = true;
    refresh(s);
}

fn parse_job(v: &Value) -> JobRow {
    JobRow {
        id: id_str(get(v, "id")),
        bot: get_str(v, "bot"),
        name: get_str(v, "name"),
        kind: get_str(v, "kind"),
        cron: get_str(v, "cron"),
        task: get_str(v, "task"),
        script: get_str(v, "script"),
        secrets: get(v, "secrets")
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|x| x.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        enabled: get(v, "enabled").as_bool().unwrap_or(false),
        next_run_ms: get(v, "next_run_ms").as_i64(),
        last_status: get(v, "last_status")
            .as_str()
            .filter(|x| !x.is_empty())
            .map(|x| x.to_string()),
        last_run_ms: get(v, "last_run_ms").as_i64(),
        last_summary: get(v, "last_summary").as_str().map(|x| x.to_string()),
    }
}

fn parse_run(v: &Value) -> RunRow {
    RunRow {
        id: id_str(get(v, "id")),
        bot: get_str(v, "bot"),
        kind: get_str(v, "kind"),
        job_id: get(v, "job_id")
            .as_str()
            .filter(|x| !x.is_empty())
            .map(|x| x.to_string()),
        name: get_str(v, "name"),
        task: get_str(v, "task"),
        status: get_str(v, "status"),
        report: get_str(v, "report"),
        session: get(v, "session")
            .as_str()
            .filter(|x| !x.is_empty())
            .map(|x| x.to_string()),
        parent_session: get(v, "parent_session")
            .as_str()
            .filter(|x| !x.is_empty())
            .map(|x| x.to_string()),
        started_ms: get(v, "started_ms").as_i64().unwrap_or(0),
        finished_ms: get(v, "finished_ms").as_i64(),
        model: get(v, "model")
            .as_str()
            .filter(|x| !x.is_empty())
            .map(|x| x.to_string()),
        effort: get(v, "effort")
            .as_str()
            .filter(|x| !x.is_empty())
            .map(|x| x.to_string()),
        context_pct: get(v, "context_pct").as_f64().filter(|p| p.is_finite()),
    }
}

pub fn handle_jobs(s: &mut State, msg: &Value) -> bool {
    if get_str(msg, "type") != "jobs" {
        return false;
    }
    let req = get_str(msg, "req_id");
    let scoped = if req.is_empty() {
        None
    } else {
        s.jobs.jobs_reqs.remove(&req)
    };
    let rows: Vec<JobRow> = get(msg, "jobs")
        .as_array()
        .map(|a| a.iter().map(parse_job).collect())
        .unwrap_or_default();
    match scoped {
        Some(bot) if !bot.is_empty() => {
            s.jobs.jobs.retain(|j| j.bot != bot);
            s.jobs.jobs.extend(rows);
        }
        _ => s.jobs.jobs = rows,
    }
    s.jobs.jobs_gen = s.jobs.jobs_gen.wrapping_add(1);
    let ids: HashSet<String> = s.jobs.jobs.iter().map(|j| j.id.clone()).collect();
    s.jobs.armed_delete.retain(|id| ids.contains(id));
    prune_selection(s);
    true
}

pub fn handle_runs(s: &mut State, msg: &Value) -> bool {
    if get_str(msg, "type") != "runs" {
        return false;
    }
    let req = get_str(msg, "req_id");
    let scoped = if req.is_empty() {
        None
    } else {
        s.jobs.runs_reqs.remove(&req)
    };
    let rows: Vec<RunRow> = get(msg, "runs")
        .as_array()
        .map(|a| a.iter().map(parse_run).collect())
        .unwrap_or_default();
    match scoped {
        Some(bot) if !bot.is_empty() => {
            s.jobs.runs.retain(|r| r.bot != bot);
            s.jobs.runs.extend(rows);
        }
        _ => s.jobs.runs = rows,
    }
    s.jobs.runs_gen = s.jobs.runs_gen.wrapping_add(1);
    let ids: HashSet<String> = s.jobs.runs.iter().map(|r| r.id.clone()).collect();
    s.jobs.expanded.retain(|id| ids.contains(id));
    prune_selection(s);
    true
}

fn submit_create(s: &mut State) {
    let bot = create_owner_bot(s);
    let kind = if s.jobs.form_kind == "script" {
        "script".to_string()
    } else {
        "agent".to_string()
    };
    let name = s.jobs.form_name.text.trim().to_string();
    if name.is_empty() {
        s.jobs.status = "Give the job a name.".to_string();
        return;
    }
    let cron = s.jobs.form_cron.text.trim().to_string();
    if cron.is_empty() {
        s.jobs.status = "Give the job a schedule (cron).".to_string();
        return;
    }
    let body_text = s.jobs.form_body.text.trim().to_string();
    if body_text.is_empty() {
        s.jobs.status = if kind == "script" {
            "Give the job a script.".to_string()
        } else {
            "Give the job a task.".to_string()
        };
        return;
    }
    let secrets: Vec<String> = if kind == "script" {
        s.jobs
            .form_secrets
            .text
            .split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let (task, script) = if kind == "script" {
        (String::new(), body_text)
    } else {
        (body_text, String::new())
    };
    if s.connected {
        let req_id = s.next_req();
        if send_op_with_id(
            s,
            req_id.clone(),
            serde_json::json!({
                "type": "create_job", "bot": bot.clone(), "name": name, "kind": kind,
                "cron": cron, "task": task, "script": script, "secrets": secrets
            }),
        ) {
            s.jobs.jobs_reqs.insert(req_id, bot.clone());
        }
    } else {
        s.jobs.jobs.push(JobRow {
            id: format!("job-{}", now_ms()),
            bot: bot.clone(),
            name,
            kind,
            cron,
            task,
            script,
            secrets,
            enabled: true,
            next_run_ms: None,
            last_status: None,
            last_run_ms: None,
            last_summary: None,
        });
    }
    if !s.connected {
        s.jobs.jobs_gen = s.jobs.jobs_gen.wrapping_add(1);
    }
    s.jobs.show_create = false;
    s.jobs.create_bot.clear();
    reset_create_form(s);
    if s.connected {
        refresh_with_bots(s, &[bot]);
    }
}

/// Civil parts `(year, month, day, hour, minute)` (UTC) for epoch
/// milliseconds, via a civil-from-days conversion (Howard Hinnant's
/// algorithm) on the day count.
fn civil_ms(ms: i64) -> (i64, i64, i64, i64, i64) {
    let secs = ms.div_euclid(1_000);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    (year, month, day, hour, minute)
}

/// Epoch milliseconds -> `"YYYY-MM-DD HH:MM"` (UTC).
fn fmt_ms(ms: i64) -> String {
    let (year, month, day, hour, minute) = civil_ms(ms);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// Epoch milliseconds -> `"Dec 11"` (UTC): the short date for squeezed
/// table sublines, where the full `fmt_ms` stamp would ellipsis-truncate.
fn fmt_ms_short_date(ms: i64) -> String {
    let (_, month, day, _, _) = civil_ms(ms);
    let mon = match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    format!("{mon} {day}")
}

/// Epoch milliseconds -> `"Dec 11 \u{00b7} 9 AM"` (UTC; minutes shown only
/// when non-zero): fits the Name subline beside the docked rail.
fn fmt_ms_short(ms: i64) -> String {
    let (_, _, _, hour, minute) = civil_ms(ms);
    let (hh, ap) = if hour == 0 {
        (12, "AM")
    } else if hour < 12 {
        (hour, "AM")
    } else if hour == 12 {
        (12, "PM")
    } else {
        (hour - 12, "PM")
    };
    let time = if minute == 0 {
        format!("{hh} {ap}")
    } else {
        format!("{hh}:{minute:02} {ap}")
    };
    format!("{} \u{00b7} {time}", fmt_ms_short_date(ms))
}

fn field_label(label: &str, key: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .font(body(12.0, 500.0))
        .color(c(TEXT2))
}

/// A run-status pill. `RunStatus` wire strings: `running` (teal, pulsing),
/// `succeeded` (green), `failed` (red), `blocked` (amber),
/// `incomplete`/`cancelled` (muted).
fn status_pill(status: &str, prefix: &str) -> El {
    let (bg, fg) = match status {
        "running" => ("#14b8a633", TEXT),
        "succeeded" => ("#3ddc8426", GREEN_OK),
        "failed" => ("#ff5f5726", RED),
        "blocked" => ("#f5a62326", AMBER),
        _ => ("#6f6f7426", TEXT3),
    };
    let label = if status.is_empty() {
        "Unknown".to_string()
    } else {
        prettify(status)
    };
    let mut pill = row()
        .key(format!("{prefix}-status-pill"))
        .gap(6.0)
        .center_y()
        .px(9.0)
        .py(3.0)
        .radius(R_CHIP)
        .fill(c(bg));
    if status == "running" {
        pill = pill.child(status_dot("running"));
    }
    pill.child(text(label).font(body(11.0, 600.0)).color(c(fg)))
}

fn kind_pill(kind: &str, key: String) -> El {
    let label = if kind.trim().is_empty() {
        "Job".to_string()
    } else {
        prettify(kind)
    };
    el().key(key)
        .px(8.0)
        .py(3.0)
        .radius(R_CHIP)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .shrink()
        .min_w(0.0)
        .child(
            text(label)
                .font(body(11.0, 600.0))
                .color(c(TEXT2))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

// ---------------------------------------------------------------------------
// Winner (V3 iteration): global right rail DOCKED in the shell row after
// the main pane (300px third column; Chat transcript/composer narrow into
// the middle column and stay usable, the Jobs table squeezes beside it).
// Rail drill: L1 routines -> L2 runs -> L3 run detail.

/// Human schedule for the common cron shapes; anything else falls back to
/// the raw cron string (client-side only — the wire has no human form).
fn human_schedule(cron: &str) -> String {
    let f: Vec<&str> = cron.split_whitespace().collect();
    if f.len() != 5 {
        return cron.to_string();
    }
    let (minute, hour, dom, month, dow) = (f[0], f[1], f[2], f[3], f[4]);
    let Ok(hour_n) = hour.parse::<i64>() else {
        return cron.to_string();
    };
    let Ok(min_n) = minute.parse::<i64>() else {
        return cron.to_string();
    };
    let (hh, ap) = if hour_n == 0 {
        (12, "AM")
    } else if hour_n < 12 {
        (hour_n, "AM")
    } else if hour_n == 12 {
        (12, "PM")
    } else {
        (hour_n - 12, "PM")
    };
    let time = format!("{hh}:{min_n:02} {ap}");
    if dom == "*" && month == "*" && dow == "*" {
        if hour_n < 5 {
            return format!("Nightly {time}");
        }
        return format!("Daily {time}");
    }
    if dom == "*" && month == "*" {
        return match dow {
            "0" | "7" => format!("Weekly Sun {time}"),
            "1" => format!("Weekly Mon {time}"),
            "2" => format!("Weekly Tue {time}"),
            "3" => format!("Weekly Wed {time}"),
            "4" => format!("Weekly Thu {time}"),
            "5" => format!("Weekly Fri {time}"),
            "6" => format!("Weekly Sat {time}"),
            "1-5" | "1,2,3,4,5" => format!("Weekdays {time}"),
            "0,6" | "6,0" => format!("Weekends {time}"),
            _ => cron.to_string(),
        };
    }
    cron.to_string()
}

pub(crate) fn duration_str(started_ms: i64, finished_ms: Option<i64>) -> String {
    let end = finished_ms.unwrap_or_else(now_ms);
    let secs = ((end - started_ms) / 1000).max(0);
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h {:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

fn dot_for_status(status: &str) -> El {
    match status {
        "running" => status_dot("running"),
        "succeeded" => el().size(8.0, 8.0).radius(4.0).fill(c(GREEN_OK)).shrink(),
        "failed" => el().size(8.0, 8.0).radius(4.0).fill(c(RED)).shrink(),
        "blocked" => el().size(8.0, 8.0).radius(4.0).fill(c(AMBER)).shrink(),
        other => el()
            .key(format!("status-dot-{other}"))
            .size(8.0, 8.0)
            .radius(4.0)
            .fill(c("#3a3a3a"))
            .shrink(),
    }
}

/// Derived running state: `JobInfo.last_status` still describes the previous
/// finished run while one is in flight, so it comes from the runs list.
/// Poll-cached (F7): once `ensure_jobs_cache` has validated the cache
/// this poll, this is a set lookup; before any poll it falls back to
/// the scan (direct calls stay correct).
fn job_is_running(s: &State, job_id: &str) -> bool {
    if s.jobs.cache_fresh {
        return s.jobs.running_jobs.contains(job_id);
    }
    s.jobs
        .runs
        .iter()
        .any(|r| r.job_id.as_deref() == Some(job_id) && r.status == "running")
}

#[cfg(test)]
pub(crate) static JOBS_CACHE_RECOMPUTES: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Poll-cached derived indices for the Jobs table + rail (F7): the
/// query-filtered job indices, the running-job set, and the rail's
/// per-wot index lists, recomputed only when their inputs change
/// (fold generations, lengths, query text, owner wot, armed-delete
/// set). Called from `main::poll` only while the Jobs page or the
/// docked rail is visible; the views then read indices/sets instead
/// of cloning rows and rescanning runs per job per frame. The
/// query's per-field lowercasing now happens here, once per change,
/// not per view.
pub fn ensure_jobs_cache(s: &mut State) {
    let owner = owner_bot(s);
    let page = page_bot(s);
    let armed_hit = s.jobs.cache_armed.len() == s.jobs.armed_delete.len()
        && s.jobs
            .cache_armed
            .iter()
            .all(|id| s.jobs.armed_delete.contains(id));
    if s.jobs.cache_valid
        && s.jobs.cache_jobs_gen == s.jobs.jobs_gen
        && s.jobs.cache_runs_gen == s.jobs.runs_gen
        && s.jobs.cache_jobs_len == s.jobs.jobs.len()
        && s.jobs.cache_runs_len == s.jobs.runs.len()
        && s.jobs.cache_query == s.jobs.query.text
        && s.jobs.cache_filter_kind == s.jobs.filter_kind
        && s.jobs.cache_filter_enabled == s.jobs.filter_enabled
        && s.jobs.cache_owner == owner
        && s.jobs.cache_page_bot == page
        && armed_hit
    {
        s.jobs.cache_fresh = true;
        return;
    }
    #[cfg(test)]
    JOBS_CACHE_RECOMPUTES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let q = s.jobs.query.text.trim().to_lowercase();
    let fk = s.jobs.filter_kind.as_deref();
    let fe = s.jobs.filter_enabled;
    let filtered_idx: Vec<usize> = s
        .jobs
        .jobs
        .iter()
        .enumerate()
        .filter(|(_, j)| {
            let bot_ok = j.bot == page;
            let kind_ok = fk.is_none_or(|k| j.kind == k);
            let enabled_ok = fe.is_none_or(|e| j.enabled == e);
            let q_ok = q.is_empty()
                || j.name.to_lowercase().contains(&q)
                || j.task.to_lowercase().contains(&q)
                || j.script.to_lowercase().contains(&q)
                || j.bot.to_lowercase().contains(&q)
                || j.kind.to_lowercase().contains(&q);
            bot_ok && kind_ok && enabled_ok && q_ok
        })
        .map(|(i, _)| i)
        .collect();
    let running_jobs: HashSet<String> = s
        .jobs
        .runs
        .iter()
        .filter(|r| r.status == "running")
        .filter_map(|r| r.job_id.clone())
        .collect();
    let rail_job_idx: Vec<usize> = s
        .jobs
        .jobs
        .iter()
        .enumerate()
        .filter(|(_, j)| j.bot == owner)
        .map(|(i, _)| i)
        .collect();
    let rail_running_idx: Vec<usize> = s
        .jobs
        .runs
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            r.bot == owner && r.status == "running" && r.job_id.is_some() && r.kind == "job"
        })
        .map(|(i, _)| i)
        .collect();
    let mut armed: Vec<String> = s.jobs.armed_delete.iter().cloned().collect();
    armed.sort();
    let j = &mut s.jobs;
    j.filtered_idx = filtered_idx;
    j.running_jobs = running_jobs;
    j.rail_job_idx = rail_job_idx;
    j.rail_running_idx = rail_running_idx;
    j.cache_jobs_gen = j.jobs_gen;
    j.cache_runs_gen = j.runs_gen;
    j.cache_jobs_len = j.jobs.len();
    j.cache_runs_len = j.runs.len();
    j.cache_query = j.query.text.clone();
    j.cache_filter_kind = j.filter_kind.clone();
    j.cache_filter_enabled = j.filter_enabled;
    j.cache_owner = owner;
    j.cache_page_bot = page;
    j.cache_armed = armed;
    j.cache_valid = true;
    j.cache_fresh = true;
    j.filtered_gen = j.filtered_gen.wrapping_add(1);
}

fn set_job_enabled(s: &mut State, id: &str, next: bool) {
    if !s.connected {
        if let Some(j) = s.jobs.jobs.iter_mut().find(|x| x.id == id) {
            j.enabled = next;
        }
        s.jobs.jobs_gen = s.jobs.jobs_gen.wrapping_add(1);
    } else {
        let _ = send_op(
            s,
            serde_json::json!({ "type": "set_job", "id": id, "enabled": next }),
        );
        refresh(s);
    }
}

fn run_job_now(s: &mut State, job: &JobRow) {
    let (id, bot, name, kind) = (
        job.id.clone(),
        job.bot.clone(),
        job.name.clone(),
        job.kind.clone(),
    );
    let task = if kind == "script" {
        job.script.clone()
    } else {
        job.task.clone()
    };
    if !s.connected {
        s.jobs.runs.insert(
            0,
            RunRow {
                id: format!("run-{}", now_ms()),
                bot,
                kind: "job".to_string(),
                job_id: Some(id),
                name,
                task,
                status: "running".to_string(),
                report: String::new(),
                session: if kind == "agent" {
                    Some(format!("run-session-{}", now_ms()))
                } else {
                    None
                },
                parent_session: None,
                started_ms: now_ms(),
                finished_ms: None,
                model: None,
                effort: None,
                context_pct: None,
            },
        );
        s.jobs.runs_gen = s.jobs.runs_gen.wrapping_add(1);
    } else {
        let req_id = s.next_req();
        if send_op_with_id(
            s,
            req_id.clone(),
            serde_json::json!({ "type": "run_job", "id": id }),
        ) {
            s.jobs.jobs_reqs.insert(req_id, bot);
        }
        refresh(s);
    }
}

fn delete_job_armed(s: &mut State, id: &str) {
    if !s.jobs.armed_delete.contains(id) {
        s.jobs.armed_delete.insert(id.to_string());
        return;
    }
    s.jobs.armed_delete.remove(id);
    if s.jobs.selected_job.as_deref() == Some(id) {
        s.jobs.selected_job = None;
        s.jobs.selected_run = None;
        s.jobs.rail_level = 1;
    }
    if !s.connected {
        s.jobs.jobs.retain(|x| x.id != id);
        s.jobs.runs.retain(|x| x.job_id.as_deref() != Some(id));
        s.jobs.jobs_gen = s.jobs.jobs_gen.wrapping_add(1);
        s.jobs.runs_gen = s.jobs.runs_gen.wrapping_add(1);
    } else {
        let _ = send_op(s, serde_json::json!({ "type": "delete_job", "id": id }));
        refresh(s);
    }
}

pub(crate) fn cancel_run_now(s: &mut State, id: &str) {
    if !s.connected {
        if let Some(r) = s.jobs.runs.iter_mut().find(|x| x.id == id) {
            r.status = "cancelled".to_string();
            r.finished_ms = Some(now_ms());
        }
        s.jobs.runs_gen = s.jobs.runs_gen.wrapping_add(1);
        s.jobs.cancel_error = None;
    } else if send_op(s, serde_json::json!({ "type": "cancel_run", "id": id })) {
        s.jobs.cancel_error = None;
        refresh(s);
    } else {
        // The send itself failed (no writer / write error): say so in the
        // run's detail instead of silently refreshing over it.
        s.jobs.cancel_error = Some((id.to_string(), "Couldn't cancel that run.".to_string()));
    }
}

/// Open the V3 rail, fetching/seeding its data (the rail now lives outside
/// the Jobs page, so page-open seeding alone is not enough).
pub fn open_rail(s: &mut State) {
    s.jobs.rail_open = true;
    if !s.connected {
        if !s.jobs.seeded {
            seed_demo(&mut s.jobs);
        }
    } else {
        s.jobs.seeded = true;
        refresh(s);
    }
}

/// Close the docked rail and reset its drill selection so reopening starts
/// at L1 (no stale L2/L3 from the previous wot/inspection).
pub fn close_rail(s: &mut State) {
    s.jobs.rail_open = false;
    reset_rail_selection(s);
}

pub fn toggle_rail(s: &mut State) {
    if s.jobs.rail_open {
        close_rail(s);
    } else {
        open_rail(s);
    }
}

/// Demo-scene entry: seed (offline) and preset the rail drill state.
pub fn show_rail_scene(s: &mut State, level: u32, job: Option<&str>, run: Option<&str>) {
    if !s.connected && !s.jobs.seeded {
        seed_demo(&mut s.jobs);
    }
    s.jobs.rail_open = true;
    s.jobs.rail_level = level;
    s.jobs.selected_job = job.map(|x| x.to_string());
    s.jobs.selected_run = run.map(|x| x.to_string());
}

fn rail_close_btn(key: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label("Close routines".to_string())
        .size(32.0, 32.0)
        .center()
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .shrink()
        .on_press(|st: &mut State| close_rail(st))
        .child(delete_icon(&format!("{key}-x"), TEXT2))
}

/// Rail-header gear: opens the Jobs section of Settings (the management
/// surface for this wot's jobs/table/create). Unlike the X it never closes
/// the rail; pressing it again keeps Settings open on Jobs.
fn rail_gear_btn(key: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label("Open Jobs in Settings".to_string())
        .help("Open Jobs in Settings")
        .size(32.0, 32.0)
        .center()
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .shrink()
        .on_press(|st: &mut State| {
            settings_page::open_at(st, settings_page::RailDest::Jobs);
        })
        .child(settings_gear(&format!("{key}-icon"), TEXT2))
}

fn rail_back_row(key: &str, label: &str, target_level: u32) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .h(32.0)
        .px(8.0)
        .center_y()
        .radius(R_CHIP)
        .hover_fill(c(SURFACE2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| {
            st.jobs.rail_level = target_level;
            if target_level == 1 {
                st.jobs.selected_run = None;
            }
        })
        .child(icons::icon(
            &format!("{key}-chevron"),
            icons::Icon::ChevronLeft,
            14.0,
            c(TEXT3),
        ))
        .child(
            text(label.to_string())
                .font(body(13.5, 600.0))
                .color(c(TEXT2)),
        )
}

/// The run the L1 preview card shows: this wot's currently running job run
/// if any, else its latest finished job run. Delegate runs (`job_id` none)
/// never preview on the wot's computer.
fn preview_run(s: &State, owner: &str) -> Option<RunRow> {
    let mut job_runs = s
        .jobs
        .runs
        .iter()
        .filter(|r| r.bot == owner && r.kind == "job" && r.job_id.is_some());
    job_runs
        .clone()
        .find(|r| r.status == "running")
        .cloned()
        .or_else(|| job_runs.next().cloned())
}

/// L1 preview card (reference anatomy, honest translation — there is no
/// bot desktop screen to screenshot, so the card shows the run itself):
/// routine name + kind pill, status (pulsing dot + elapsed while running),
/// a 2–3 line excerpt (script output tail in mono; agent report), and a
/// right-aligned real action under the card. Never "Take control".
fn rail_preview(s: &State, owner: &str) -> Option<El> {
    let run = preview_run(s, owner)?;
    let job: Option<JobRow> = run
        .job_id
        .as_ref()
        .and_then(|id| s.jobs.jobs.iter().find(|j| &j.id == id))
        .cloned();
    let is_script = job.as_ref().is_some_and(|j| j.kind == "script");
    // No job row (stale run): `is_script` above is already false in that
    // case, so the fallback kind is agent-run-shaped by construction.
    let kind_label = job
        .as_ref()
        .map(|j| j.kind.clone())
        .unwrap_or_else(|| "agent".to_string());
    let running = run.status == "running";
    let status_text = if running {
        format!("Running \u{00b7} {}", duration_str(run.started_ms, None))
    } else {
        prettify(&run.status)
    };
    let excerpt: String = if is_script {
        if run.report.trim().is_empty() {
            "No output yet \u{2014} output lands when the run finishes.".to_string()
        } else {
            let lines: Vec<&str> = run.report.lines().collect();
            if lines.len() > 3 {
                lines[lines.len() - 3..].join("\n")
            } else {
                run.report.clone()
            }
        }
    } else if !run.report.trim().is_empty() {
        run.report.clone()
    } else if running {
        job.as_ref()
            .map(|j| j.task.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "No report yet \u{2014} the run is still going.".to_string())
    } else {
        "No report yet.".to_string()
    };
    let excerpt_el = if is_script {
        text(excerpt)
            .key("jobs-rail-preview-excerpt")
            .font(body(12.5, 400.0).mono())
            .color(c(TEXT2))
            .w_full()
            .max_lines(3)
    } else {
        text(excerpt)
            .key("jobs-rail-preview-excerpt")
            .font(body(13.0, 400.0))
            .color(c(TEXT2))
            .w_full()
            .max_lines(3)
    };
    let card = col()
        .key("jobs-rail-preview")
        .w_full()
        .px(12.0)
        .py(12.0)
        .gap(8.0)
        .radius(R_CARD)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .child(
            row()
                .key("jobs-rail-preview-head")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(run.name.clone())
                        .key("jobs-rail-preview-name")
                        .font(body(14.0, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(kind_pill(&kind_label, "jobs-rail-preview-kind".to_string())),
        )
        .child(
            row()
                .key("jobs-rail-preview-status")
                .gap(8.0)
                .center_y()
                .child(if running {
                    status_dot("running")
                } else {
                    dot_for_status(&run.status)
                })
                .child(
                    text(status_text)
                        .key("jobs-rail-preview-status-text")
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2)),
                ),
        )
        .child(excerpt_el);
    // Real action under the card, right-aligned: agent runs open their
    // transcript (the rail stays docked beside the chat column); script
    // runs drill this rail to the run detail (L3, with script + output).
    let session = run.session.clone().filter(|x| !x.is_empty());
    let action: El = if !is_script {
        if let Some(sess) = session {
            pill_button(
                "jobs-rail-preview-open".to_string(),
                "Open transcript".to_string(),
                true,
                move |st: &mut State| {
                    crate::open_session_by_id(st, &sess);
                },
            )
        } else {
            let (jid, rid) = preview_view_ids(&run);
            pill_button(
                "jobs-rail-preview-view".to_string(),
                "View run".to_string(),
                false,
                move |st: &mut State| {
                    st.jobs.selected_job = jid.clone();
                    st.jobs.selected_run = Some(rid.clone());
                    st.jobs.rail_level = 3;
                },
            )
        }
    } else {
        let (jid, rid) = preview_view_ids(&run);
        pill_button(
            "jobs-rail-preview-view".to_string(),
            "View run".to_string(),
            false,
            move |st: &mut State| {
                st.jobs.selected_job = jid.clone();
                st.jobs.selected_run = Some(rid.clone());
                st.jobs.rail_level = 3;
            },
        )
    };
    Some(
        col()
            .key("jobs-rail-preview-wrap")
            .w_full()
            .gap(8.0)
            .child(card)
            .child(
                row()
                    .key("jobs-rail-preview-action-row")
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .justify_end()
                    .child(action),
            ),
    )
}

fn preview_view_ids(run: &RunRow) -> (Option<String>, String) {
    (run.job_id.clone(), run.id.clone())
}

fn rail_section_label(key: &str, label: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .mt(8.0)
        .mb(4.0)
        .font(body(13.0, 600.0))
        .color(c(TEXT3))
}

fn rail_l1(s: &State) -> El {
    let owner = owner_bot(s);
    let mut panel_col = col().key("jobs-rail-l1").w_full().gap(4.0);
    if let Some(preview) = rail_preview(s, &owner) {
        panel_col = panel_col.child(preview);
    }
    // F7: poll-cached rail indices when fresh (no cloned rows);
    // reference-filtered indices otherwise.
    let running_fallback: Vec<usize> = if s.jobs.cache_fresh {
        Vec::new()
    } else {
        s.jobs
            .runs
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.bot == owner && r.status == "running" && r.job_id.is_some() && r.kind == "job"
            })
            .map(|(i, _)| i)
            .collect()
    };
    let running_idx: &[usize] = if s.jobs.cache_fresh {
        &s.jobs.rail_running_idx
    } else {
        &running_fallback
    };
    if !running_idx.is_empty() {
        panel_col = panel_col.child(rail_section_label("jobs-rail-running-label", "Running"));
        for &ri in running_idx {
            let run = &s.jobs.runs[ri];
            let jid = run.job_id.clone().unwrap_or_default();
            let rid = run.id.clone();
            let meta = format!("running {}", duration_str(run.started_ms, None));
            panel_col = panel_col.child(
                row()
                    .key(format!("jobs-rail-running/{}", run.id))
                    .role("button")
                    .label(run.name.clone())
                    .w_full()
                    .px(8.0)
                    .py(10.0)
                    .gap(10.0)
                    .center_y()
                    .radius(R_CONTROL)
                    .hover_fill(c(SURFACE2))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(move |st: &mut State| {
                        st.jobs.selected_job = Some(jid.clone());
                        st.jobs.selected_run = Some(rid.clone());
                        st.jobs.rail_level = 3;
                    })
                    .child(status_dot("running"))
                    .child(
                        col()
                            .key(format!("jobs-rail-running-text/{}", run.id))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(run.name.clone())
                                    .key(format!("jobs-rail-running-name/{}", run.id))
                                    .font(body(14.0, 600.0))
                                    .color(c(TEXT))
                                    .w_full()
                                    .truncate(),
                            )
                            .child(
                                text(meta)
                                    .key(format!("jobs-rail-running-meta/{}", run.id))
                                    .font(body(13.0, 400.0))
                                    .color(c(TEXT3))
                                    .w_full()
                                    .truncate(),
                            ),
                    )
                    .child(icons::icon(
                        &format!("jobs-rail-running-chevron/{}", run.id),
                        icons::Icon::ChevronRight,
                        16.0,
                        c(TEXT3),
                    )),
            );
        }
        panel_col = panel_col.child(hairline_el("jobs-rail-div-running", BORDER));
    }
    panel_col = panel_col.child(rail_section_label("jobs-rail-routines-label", "Routines"));
    let bot_jobs_fallback: Vec<usize> = if s.jobs.cache_fresh {
        Vec::new()
    } else {
        s.jobs
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| j.bot == owner)
            .map(|(i, _)| i)
            .collect()
    };
    let bot_job_idx: &[usize] = if s.jobs.cache_fresh {
        &s.jobs.rail_job_idx
    } else {
        &bot_jobs_fallback
    };
    if bot_job_idx.is_empty() {
        panel_col = panel_col.child(
            text("No routines yet for this wot.".to_string())
                .key("jobs-rail-empty")
                .mt(8.0)
                .font(body(13.5, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    } else {
        for &ji in bot_job_idx {
            let job = &s.jobs.jobs[ji];
            let running_job = job_is_running(s, &job.id);
            let jid = job.id.clone();
            let name_color = if job.enabled { TEXT } else { TEXT3 };
            let sched = human_schedule(&job.cron);
            let mut leading = el()
                .key(format!("jobs-rail-job-dot-slot/{}", job.id))
                .size(8.0, 8.0)
                .shrink();
            if running_job {
                leading = leading.child(status_dot("running")).help("Running");
            } else if job.last_status.as_deref() == Some("failed") {
                leading = leading
                    .child(dot_for_status("failed"))
                    .help("Last run failed");
            } else if job.last_status.as_deref() == Some("blocked") {
                leading = leading
                    .child(dot_for_status("blocked"))
                    .help("Last run blocked");
            }
            panel_col = panel_col.child(
                row()
                    .key(format!("jobs-rail-job/{}", job.id))
                    .role("button")
                    .label(job.name.clone())
                    .w_full()
                    .px(8.0)
                    .py(10.0)
                    .gap(10.0)
                    .center_y()
                    .radius(R_CONTROL)
                    .hover_fill(c(SURFACE2))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(move |st: &mut State| {
                        st.jobs.selected_job = Some(jid.clone());
                        st.jobs.selected_run = None;
                        st.jobs.rail_level = 2;
                    })
                    .child(leading)
                    .child(
                        text(job.name.clone())
                            .key(format!("jobs-rail-job-name/{}", job.id))
                            .font(body(14.0, 500.0))
                            .color(c(name_color))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        text(sched)
                            .key(format!("jobs-rail-job-sched/{}", job.id))
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .shrink()
                            .truncate(),
                    ),
            );
        }
    }
    panel_col
}

fn rail_l2(s: &State) -> El {
    let mut panel_col = col().key("jobs-rail-l2").w_full().gap(8.0);
    let owner = owner_bot(s);
    let Some(job) = s
        .jobs
        .selected_job
        .as_ref()
        .and_then(|id| s.jobs.jobs.iter().find(|j| &j.id == id && j.bot == owner))
        .cloned()
    else {
        return panel_col.child(
            text("Select a routine to see its runs.".to_string())
                .key("jobs-rail-l2-none")
                .font(body(13.5, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    };
    let armed = s.jobs.armed_delete.contains(&job.id);
    let jid = job.id.clone();
    let jid_run = job.id.clone();
    let jid_del = job.id.clone();
    let job_for_run = job.clone();
    panel_col = panel_col
        .child(
            text(job.name.clone())
                .key("jobs-rail-l2-title")
                .mt(4.0)
                .font(body(16.0, 600.0))
                .color(c(TEXT))
                .w_full()
                .truncate(),
        )
        .child(
            row()
                .key("jobs-rail-l2-meta-row")
                .gap(8.0)
                .center_y()
                .child(kind_pill(&job.kind, "jobs-rail-l2-kind".to_string()))
                .child(
                    text(if job.enabled { "On" } else { "Paused" }.to_string())
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3)),
                )
                .child(
                    text(human_schedule(&job.cron))
                        .font(body(13.0, 400.0))
                        .color(c(TEXT2))
                        .shrink()
                        .truncate(),
                ),
        );
    let mut times = match job.next_run_ms {
        Some(ms) => format!("Next {}", fmt_ms(ms)),
        None => "No next run scheduled".to_string(),
    };
    if let Some(ms) = job.last_run_ms {
        times.push_str(&format!(" \u{00b7} Last {}", fmt_ms(ms)));
    }
    panel_col = panel_col.child(
        text(times)
            .key("jobs-rail-l2-times")
            .font(body(12.5, 400.0).mono())
            .color(c(TEXT3))
            .w_full()
            .max_lines(2),
    );
    if let Some(summary) = &job.last_summary {
        if !summary.trim().is_empty() {
            panel_col = panel_col.child(
                text(summary.clone())
                    .key("jobs-rail-l2-summary")
                    .font(body(13.0, 400.0))
                    .color(c(TEXT2))
                    .w_full()
                    .max_lines(2),
            );
        }
    }
    panel_col = panel_col.child(
        row()
            .key("jobs-rail-l2-actions")
            .w_full()
            .gap(8.0)
            .center_y()
            .mt(4.0)
            .child(mini_pill(
                "jobs-rail-l2-run-now",
                "Run now",
                false,
                move |st: &mut State| {
                    let j = st
                        .jobs
                        .jobs
                        .iter()
                        .find(|x| x.id == jid_run)
                        .cloned()
                        .unwrap_or_else(|| job_for_run.clone());
                    run_job_now(st, &j);
                },
            ))
            .child(mini_pill(
                "jobs-rail-l2-toggle",
                if job.enabled { "Pause" } else { "Resume" },
                false,
                move |st: &mut State| set_job_enabled(st, &jid, !job.enabled),
            ))
            .child(mini_pill(
                "jobs-rail-l2-delete",
                if armed { "Confirm delete" } else { "Delete" },
                false,
                move |st: &mut State| delete_job_armed(st, &jid_del),
            )),
    );
    // F7: indices into `runs` (bounded by the daemon's per-wot
    // window), never cloned run rows.
    let runs: Vec<usize> = s
        .jobs
        .runs
        .iter()
        .enumerate()
        .filter(|(_, r)| r.job_id.as_deref() == Some(job.id.as_str()))
        .map(|(i, _)| i)
        .collect();
    panel_col = panel_col.child(rail_section_label(
        "jobs-rail-runs-label",
        &format!("Runs ({})", runs.len()),
    ));
    if runs.is_empty() {
        panel_col = panel_col.child(
            text("No runs yet for this routine.".to_string())
                .key("jobs-rail-runs-empty")
                .font(body(13.5, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    } else {
        for &ri in &runs {
            let run = &s.jobs.runs[ri];
            let rid = run.id.clone();
            let mut sub = col()
                .key(format!("jobs-rail-run-sub/{}", run.id))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(fmt_ms(run.started_ms))
                        .key(format!("jobs-rail-run-when/{}", run.id))
                        .font(body(13.5, 500.0))
                        .color(c(TEXT))
                        .w_full()
                        .truncate(),
                )
                .child(
                    text(format!(
                        "{} · {}",
                        duration_str(run.started_ms, run.finished_ms),
                        prettify(&run.status)
                    ))
                    .key(format!("jobs-rail-run-meta/{}", run.id))
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3))
                    .w_full()
                    .truncate(),
                );
            if run.status == "blocked" {
                sub = sub.child(
                    text("Needs approval — open the transcript".to_string())
                        .key(format!("jobs-rail-run-blocked/{}", run.id))
                        .font(body(13.0, 500.0))
                        .color(c(AMBER))
                        .w_full()
                        .truncate(),
                );
            }
            panel_col = panel_col.child(
                row()
                    .key(format!("jobs-rail-run/{}", run.id))
                    .role("button")
                    .label(run.name.clone())
                    .w_full()
                    .px(8.0)
                    .py(10.0)
                    .gap(10.0)
                    .center_y()
                    .radius(R_CONTROL)
                    .hover_fill(c(SURFACE2))
                    .press_scale(0.97)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(move |st: &mut State| {
                        st.jobs.selected_run = Some(rid.clone());
                        st.jobs.rail_level = 3;
                    })
                    .child(dot_for_status(&run.status))
                    .child(sub)
                    .child(icons::icon(
                        &format!("jobs-rail-running-chevron/{}", run.id),
                        icons::Icon::ChevronRight,
                        16.0,
                        c(TEXT3),
                    )),
            );
        }
    }
    panel_col
}

fn rail_mono_box(key: &str, text_s: &str, height: f32) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .h(height)
        .radius(R_CARD)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            col()
                .key(format!("{key}-inner"))
                .w_full()
                .px(12.0)
                .py(10.0)
                // Chunked word spans (main.rs `wrap_text`): long mono lines
                // wrap mid-token inside the box instead of clipping past it.
                .child(wrap_text(
                    &format!("{key}-wrapped"),
                    text_s,
                    c(TEXT2),
                    body(12.5, 400.0).mono(),
                    None,
                )),
        )
}

fn rail_l3(s: &State) -> El {
    let mut panel_col = col().key("jobs-rail-l3").w_full().gap(8.0);
    let owner = owner_bot(s);
    let Some(run) = s
        .jobs
        .selected_run
        .as_ref()
        .and_then(|id| s.jobs.runs.iter().find(|r| &r.id == id && r.bot == owner))
        .cloned()
    else {
        return panel_col.child(
            text("Select a run to see its detail.".to_string())
                .key("jobs-rail-l3-none")
                .font(body(13.5, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    };
    let job: Option<JobRow> = run
        .job_id
        .as_ref()
        .and_then(|id| s.jobs.jobs.iter().find(|j| &j.id == id))
        .cloned();
    let is_script = job.as_ref().is_some_and(|j| j.kind == "script");
    panel_col = panel_col
        .child(
            row()
                .key("jobs-rail-l3-head")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(run.name.clone())
                        .key("jobs-rail-l3-title")
                        .font(body(16.0, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(status_pill(&run.status, "rail-l3")),
        )
        .child(
            text(format!(
                "{} · {} · {}",
                fmt_ms(run.started_ms),
                duration_str(run.started_ms, run.finished_ms),
                s.bot_tag(&run.bot)
            ))
            .key("jobs-rail-l3-meta")
            .font(body(13.0, 400.0))
            .color(c(TEXT3))
            .w_full()
            .truncate(),
        );
    if run.status == "blocked" {
        panel_col = panel_col.child(
            text("Needs approval — open the transcript to look.".to_string())
                .key("jobs-rail-l3-blocked")
                .font(body(13.0, 500.0))
                .color(c(AMBER))
                .w_full(),
        );
    }
    if !run.task.trim().is_empty() {
        panel_col = panel_col.child(
            text(run.task.clone())
                .key("jobs-rail-l3-task")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .w_full()
                .max_lines(3),
        );
    }
    if is_script {
        let script_text = job.as_ref().map(|j| j.script.clone()).unwrap_or_default();
        panel_col = panel_col
            .child(rail_section_label("jobs-rail-script-label", "Script"))
            .child(
                el().key("jobs-rail-script-block")
                    .w_full()
                    .radius(R_CARD)
                    .fill(c("#101010"))
                    .border(1.0, c(BORDER2))
                    .px(12.0)
                    .py(10.0)
                    .child(wrap_text(
                        "jobs-rail-script-wrapped",
                        &script_text,
                        c(TEXT2),
                        body(12.5, 400.0).mono(),
                        None,
                    )),
            )
            .child(rail_section_label("jobs-rail-output-label", "Output"));
        if let Some(j) = &job {
            if !j.secrets.is_empty() {
                panel_col = panel_col.child(
                    text(format!("Vault secrets: {}", j.secrets.join(", ")))
                        .key("jobs-rail-script-secrets")
                        .font(body(13.0, 400.0).mono())
                        .color(c(TEXT3))
                        .w_full()
                        .truncate(),
                );
            }
        }
        let output = if run.report.trim().is_empty() {
            "No output yet — output lands when the run finishes.".to_string()
        } else {
            run.report.clone()
        };
        panel_col = panel_col.child(rail_mono_box("jobs-rail-output", &output, 168.0));
        if !run.report.trim().is_empty() {
            let copied_key = format!("jobs-rail-copied/{}", run.id);
            let copied = s.expanded.contains(&copied_key);
            let report_copy = run.report.clone();
            let ck = copied_key.clone();
            panel_col = panel_col.child(
                el().key(format!("jobs-rail-copy/{}", run.id))
                    .role("button")
                    .label("Copy output".to_string())
                    .h(30.0)
                    .px(11.0)
                    .center()
                    .radius(R_CONTROL)
                    .fill(c("#1a1a1a"))
                    .border(1.0, c(BORDER3))
                    .hover_fill(c("#2a2a2a"))
                    .press_scale(0.96)
                    .token_press_motion(motion::INSTANT, motion::SNAP)
                    .motion(motion::SNAP)
                    .on_press(move |_st: &mut State, tx: &mut Tx| {
                        let k = ck.clone();
                        tx.copy_then(report_copy.clone(), move |st2: &mut State, res, _tx| {
                            if res.is_ok() {
                                st2.expanded.insert(k);
                            }
                        });
                    })
                    .child(
                        text(if copied { "Copied" } else { "Copy output" }.to_string())
                            .font(body(13.0, 600.0))
                            .color(c(TEXT)),
                    ),
            );
        }
    } else {
        panel_col = panel_col.child(rail_section_label("jobs-rail-report-label", "Report"));
        let report = if run.report.trim().is_empty() {
            "No report yet — the run is still going.".to_string()
        } else {
            run.report.clone()
        };
        panel_col = panel_col.child(rail_mono_box("jobs-rail-report", &report, 168.0));
        if let Some(sess) = &run.session {
            if !sess.is_empty() {
                let sess2 = sess.clone();
                panel_col = panel_col.child(pill_button(
                    "jobs-rail-open-transcript".to_string(),
                    "Open transcript".to_string(),
                    true,
                    move |st: &mut State| {
                        // Docked rail stays open beside the transcript
                        // column, so the run context remains in view.
                        crate::open_session_by_id(st, &sess2);
                    },
                ));
            }
        }
        // Honest steer copy: chat messages to a run transcript are rejected
        // (they used to strand in the queue or spawn zombie turns);
        // steering a running sub-agent happens from its parent chat via
        // the delegate tool's `message` action, delivered at its next step.
        panel_col = panel_col.child(
            text(
                "Open transcript to follow along. Steering happens from the parent \
                 chat (delegate message), not here."
                    .to_string(),
            )
            .key("jobs-rail-follow-hint")
            .font(body(13.0, 400.0))
            .color(c(TEXT3))
            .w_full(),
        );
    }
    // Cancel only exists for runs with a transcript session (agent runs):
    // script runs have none and the backend's CancelRun always fails for
    // them, so no Cancel is offered anywhere for a script run (L3 here;
    // the preview card's actions are Open transcript/View run only).
    let has_session = run.session.as_deref().is_some_and(|x| !x.is_empty());
    if run.status == "running" && has_session {
        let cid = run.id.clone();
        panel_col = panel_col.child(
            row()
                .key("jobs-rail-l3-actions")
                .w_full()
                .gap(8.0)
                .center_y()
                .mt(4.0)
                .child(mini_pill(
                    &format!("jobs-rail-cancel/{}", run.id),
                    "Cancel run",
                    false,
                    move |st: &mut State| cancel_run_now(st, &cid),
                )),
        );
        if let Some((rid, msg)) = &s.jobs.cancel_error {
            if *rid == run.id {
                panel_col = panel_col.child(
                    text(msg.clone())
                        .key("jobs-rail-cancel-error")
                        .font(body(13.0, 500.0))
                        .color(c(RED))
                        .w_full(),
                );
            }
        }
    }
    panel_col
}

/// The docked rail panel (300px), on the shell's surface. Mounted by
/// `shell::frame` as an in-flow third column after the main pane (with a 1px
/// divider), so Chat transcript/composer narrow into the middle column
/// and stay usable, and the Jobs table squeezes instead of being covered.
pub fn rail_panel(s: &State) -> El {
    let owner = owner_bot(s);
    let level = s.jobs.rail_level;
    let header: El = match level {
        2 => row()
            .key("jobs-rail-header-l2")
            .w_full()
            .gap(8.0)
            .center_y()
            .child(rail_back_row("jobs-rail-back-routines", "Routines", 1))
            .child(el().key("jobs-rail-head-grow2").grow(1.0))
            .child(rail_close_btn("jobs-rail-close-l2")),
        3 => row()
            .key("jobs-rail-header-l3")
            .w_full()
            .gap(8.0)
            .center_y()
            .child(rail_back_row("jobs-rail-back-runs", "Runs", 2))
            .child(el().key("jobs-rail-head-grow3").grow(1.0))
            .child(rail_close_btn("jobs-rail-close-l3")),
        _ => row()
            .key("jobs-rail-header-l1")
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                col()
                    .key("jobs-rail-title-col")
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text(format!("{}'s computer", s.bot_label(&owner)))
                            .key("jobs-rail-title")
                            .font(body(16.0, 600.0))
                            .color(c(TEXT))
                            .w_full()
                            .truncate(),
                    )
                    .child(
                        text(format!(
                            "Routines ({})",
                            s.jobs.jobs.iter().filter(|j| j.bot == owner).count()
                        ))
                        .key("jobs-rail-subtitle")
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .w_full()
                        .truncate(),
                    ),
            )
            .child(rail_gear_btn("jobs-rail-gear"))
            .child(rail_close_btn("jobs-rail-close")),
    };
    let content = match level {
        2 => rail_l2(s),
        3 => rail_l3(s),
        _ => rail_l1(s),
    };
    let panel_body = col()
        .key(format!("jobs-rail-body-{level}"))
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            col()
                .key("jobs-rail-body-inner")
                .w_full()
                .pb(8.0)
                .child(content),
        );
    let footer = col()
        .key("jobs-rail-footer")
        .w_full()
        .shrink()
        .child(hairline_el("jobs-rail-footer-line", BORDER))
        .child(
            el().key("jobs-rail-new")
                .role("button")
                .label("New routine".to_string())
                .w_full()
                .h(PILL_BUTTON_HEIGHT)
                .px(PILL_BUTTON_PADDING_X)
                .mt(12.0)
                .center()
                .radius(PILL_BUTTON_RADIUS)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|st: &mut State| {
                    // Open the create-job modal for the rail's wot
                    // directly (Settings Jobs stays underneath so the
                    // created routine's table is there after submit).
                    let bot = owner_bot(st);
                    open_create_for(st, bot);
                    settings_page::open_at(st, settings_page::RailDest::Jobs);
                })
                .child(
                    row()
                        .key("jobs-rail-new-row")
                        .gap(8.0)
                        .center_y()
                        .child(nav_icon(NavIcon::Plus, "jobs-rail-new-plus", TEXT))
                        .child(
                            text("New routine".to_string())
                                .font(body(13.5, 600.0))
                                .color(c(TEXT)),
                        ),
                ),
        );
    // Fixed 300px, deliberately no `shrink`: at the 900px minimum window
    // the flex row must take the squeeze out of the grow main pane, not
    // crush the rail itself away.
    col()
        .key("jobs-rail")
        .w(300.0)
        .h_full()
        .px(16.0)
        .pt(16.0)
        .pb(12.0)
        .gap(12.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .child(header)
        .child(panel_body)
        .child(footer)
}

fn table_status_cell(s: &State, job: &JobRow, width: f32) -> El {
    let running = job_is_running(s, &job.id);
    let (word, dot): (&str, El) = if running {
        ("Running", status_dot("running"))
    } else if !job.enabled {
        ("Paused", dot_for_status("paused"))
    } else if job.last_status.as_deref() == Some("failed") {
        ("Failed", dot_for_status("failed"))
    } else if job.last_status.as_deref() == Some("blocked") {
        ("Blocked", dot_for_status("blocked"))
    } else {
        ("On", dot_for_status("succeeded"))
    };
    row()
        .key(format!("jobs-row-status/{}", job.id))
        .w(width)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .center_y()
        .child(dot)
        .child(
            text(word.to_string())
                .font(body(13.0, 500.0))
                .color(c(TEXT2))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
}

/// Table column widths `(gap, status, kind, schedule, actions)` for the
/// Settings pane width `pane_w` (not the window width). A zero width hides
/// that column; Name always grows in the remaining space. The Jobs page
/// carries a 24pt gutter and the table 16pt, so usable width is
/// `pane_w - 80`: at 900x600 the modal pane is ~390 (Name + Actions, hidden
/// sides stay readable) and at 1280x800 ~770 (all columns, tight).
fn jobs_columns(_s: &State, pane_w: f32) -> (f32, f32, f32, f32, f32) {
    // Text size and wider mono fonts need proportionally wider action pills and columns, so the
    // action labels never get squeezed into ellipses; layout breakpoints stay in view points.
    let k = theme::layout_factor();
    // Compare the effective (pre-width-cushion) width so wider mono text/larger text drops
    // columns first instead of squeezing the Name column to two characters.
    let effective = pane_w / k;
    if effective < 520.0 {
        // Minimal: Name + Actions only (e.g. 900px window modal pane ~390,
        // or 1280px with the docked rail narrowing the modal).
        (8.0, 0.0, 0.0, 0.0, 200.0 * k)
    } else if effective < 640.0 {
        // Compact: Status + Name + Actions.
        (8.0, 68.0 * k, 0.0, 0.0, 200.0 * k)
    } else if effective < 860.0 {
        // Medium (~770 at 1280x800): all columns with tight budgets.
        (8.0, 76.0 * k, 60.0 * k, 112.0 * k, 200.0 * k)
    } else {
        // Wide (large windows): all columns with room to breathe.
        (12.0, 88.0 * k, 76.0 * k, 160.0 * k, 220.0 * k)
    }
}

fn jobs_table(s: &State, pane_w: f32) -> El {
    let (gap_w, status_w, kind_w, sched_w, actions_w) = jobs_columns(s, pane_w);
    let page = page_bot(s);
    // F7: poll-cached filtered indices when fresh; otherwise the
    // same filter over references (indices only, never cloned rows)
    // for a view rendered before any poll.
    let fallback_idx: Vec<usize> = if s.jobs.cache_fresh {
        Vec::new()
    } else {
        let q = s.jobs.query.text.trim().to_lowercase();
        let fk = s.jobs.filter_kind.as_deref();
        let fe = s.jobs.filter_enabled;
        s.jobs
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| {
                let bot_ok = j.bot == page;
                let kind_ok = fk.is_none_or(|k| j.kind == k);
                let enabled_ok = fe.is_none_or(|e| j.enabled == e);
                let q_ok = q.is_empty()
                    || j.name.to_lowercase().contains(&q)
                    || j.task.to_lowercase().contains(&q)
                    || j.script.to_lowercase().contains(&q)
                    || j.bot.to_lowercase().contains(&q)
                    || j.kind.to_lowercase().contains(&q);
                bot_ok && kind_ok && enabled_ok && q_ok
            })
            .map(|(i, _)| i)
            .collect()
    };
    let filtered_idx: &[usize] = if s.jobs.cache_fresh {
        &s.jobs.filtered_idx
    } else {
        &fallback_idx
    };
    let filtered_len = filtered_idx.len();
    let mut table = col()
        .key("jobs-table")
        .w_full()
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(16.0);
    let mut head = row()
        .key("jobs-table-head")
        .w_full()
        .h(36.0)
        .gap(gap_w)
        .center_y();
    if status_w > 0.0 {
        head = head.child(
            text("Status".to_string())
                .key("jobs-th-status")
                .w(status_w)
                .shrink()
                .min_w(0.0)
                .truncate()
                .font(body(13.0, 600.0))
                .color(c(TEXT3)),
        );
    }
    head = head.child(
        text("Name".to_string())
            .key("jobs-th-name")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate()
            .font(body(13.0, 600.0))
            .color(c(TEXT3)),
    );
    if kind_w > 0.0 {
        head = head.child(
            el().key("jobs-th-kind-slot")
                .w(kind_w)
                .shrink()
                .min_w(0.0)
                .child(
                    text("Kind".to_string())
                        .key("jobs-th-kind")
                        .font(body(13.0, 600.0))
                        .color(c(TEXT3))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
        );
    }
    if sched_w > 0.0 {
        head = head.child(
            text("Schedule".to_string())
                .key("jobs-th-schedule")
                .w(sched_w)
                .shrink()
                .min_w(0.0)
                .truncate()
                .font(body(13.0, 600.0))
                .color(c(TEXT3)),
        );
    }
    head = head.child(
        row()
            .key("jobs-th-actions")
            .w(actions_w)
            .shrink()
            .min_w(0.0)
            .justify_end()
            .child(
                text("Actions".to_string())
                    .key("jobs-th-actions-label")
                    .font(body(13.0, 600.0))
                    .color(c(TEXT3)),
            ),
    );
    table = table
        .child(head)
        .child(hairline_el("jobs-table-div-head", BORDER));
    if filtered_len == 0 {
        let page_has_jobs = s.jobs.jobs.iter().any(|j| j.bot == page);
        if !page_has_jobs {
            table = table.child(
                row().key("jobs-table-empty").w_full().py(16.0).child(
                    text("No jobs yet. Click + Add job above to schedule one.".to_string())
                        .key("jobs-table-empty-text")
                        .font(body(13.5, 400.0))
                        .color(c(TEXT3))
                        .w_full(),
                ),
            );
        } else {
            let msg = if s.jobs.query.text.trim().is_empty() {
                "No jobs match the active filters.".to_string()
            } else {
                format!(
                    "No jobs match \u{201c}{}\u{201d}.",
                    s.jobs.query.text.trim()
                )
            };
            table = table.child(
                row()
                    .key("jobs-table-empty")
                    .w_full()
                    .py(14.0)
                    .gap(10.0)
                    .center_y()
                    .child(
                        text(msg)
                            .key("jobs-table-empty-text")
                            .font(body(13.5, 400.0))
                            .color(c(TEXT3))
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(mini_pill(
                        "jobs-clear-filters",
                        "Clear filters",
                        false,
                        |st: &mut State| {
                            st.jobs.query.clear();
                            st.jobs.filter_kind = None;
                            st.jobs.filter_enabled = None;
                        },
                    )),
            );
        }
        return table;
    }
    if s.jobs.cache_fresh {
        // F7: virtualized table rows (library pattern) — only the
        // mounted window is built; the header stays a sibling above
        // the list and each row carries its top hairline. The row
        // height estimate covers the two-line name column + py-12.
        // Pane width is part of the version: resizing swaps the
        // responsive column set, invalidating cached row elements.
        let version = (
            s.jobs.filtered_gen,
            s.jobs.rail_open as u64,
            pane_w.to_bits() as u64,
            s.appearance_gen,
        );
        let row_h = 70.0 * theme::text_scale();
        let rows = col()
            .key("jobs-table-rows")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                filtered_len,
                row_h,
                |s: &State, i| {
                    s.jobs
                        .filtered_idx
                        .get(i)
                        .and_then(|&ji| s.jobs.jobs.get(ji))
                        .map(|j| std::borrow::Cow::Owned(format!("jobs-row/{}", j.id)))
                        .unwrap_or_else(|| std::borrow::Cow::Borrowed("jobs-row-missing"))
                },
                move |s: &State, i| match s
                    .jobs
                    .filtered_idx
                    .get(i)
                    .and_then(|&ji| s.jobs.jobs.get(ji))
                {
                    Some(job) => {
                        let mut wrap = col().key(format!("jobs-row-wrap/{}", job.id)).w_full();
                        if i > 0 {
                            wrap = wrap.child(hairline_el(&format!("jobs-table-div-{i}"), BORDER));
                        }
                        wrap.child(job_table_row(s, job, i, pane_w))
                    }
                    None => el().key(format!("jobs-row-missing/{i}")).h(row_h),
                },
            )
            .virtual_rows_version(version);
        return table.child(rows);
    }
    // Fallback (view before any poll): materialized rows over the
    // reference-filtered indices.
    for (i, &ji) in filtered_idx.iter().enumerate() {
        if i > 0 {
            table = table.child(hairline_el(&format!("jobs-table-div-{i}"), BORDER));
        }
        let job = &s.jobs.jobs[ji];
        table = table.child(job_table_row(s, job, i, pane_w));
    }
    table
}

fn job_table_row(s: &State, job: &JobRow, i: usize, pane_w: f32) -> El {
    let (gap_w, status_w, kind_w, sched_w, actions_w) = jobs_columns(s, pane_w);
    let owner = owner_bot(s);
    let armed = s.jobs.armed_delete.contains(&job.id);
    let jid_name = job.id.clone();
    let job_bot = job.bot.clone();
    let jid_run = job.id.clone();
    let job_run = job.clone();
    let jid_toggle = job.id.clone();
    let enabled_now = job.enabled;
    let jid_del = job.id.clone();
    // Short subline so it fits the squeezed Name column beside the
    // docked rail instead of ellipsis-truncating mid-stamp; when the
    // rail is docked the Last date drops (Next is the actionable one).
    // The full stamps stay available on the row's a11y label.
    let nextlast_full = match (job.next_run_ms, job.last_run_ms) {
        (Some(n), Some(l)) => format!("Next {} \u{00b7} Last {}", fmt_ms(n), fmt_ms(l)),
        (Some(n), None) => format!("Next {}", fmt_ms(n)),
        (None, Some(l)) => format!("Last {}", fmt_ms(l)),
        (None, None) => "No next run scheduled".to_string(),
    };
    // Beside the docked rail the Name column fits only a date, and the
    // Schedule column beside it already carries the time of day.
    let nextlast = if s.jobs.rail_open {
        match (job.next_run_ms, job.last_run_ms) {
            (Some(n), _) => format!("Next {}", fmt_ms_short_date(n)),
            (None, Some(l)) => format!("Last {}", fmt_ms_short_date(l)),
            (None, None) => "No next run".to_string(),
        }
    } else {
        match (job.next_run_ms, job.last_run_ms) {
            (Some(n), Some(l)) => {
                format!(
                    "Next {} \u{00b7} Last {}",
                    fmt_ms_short(n),
                    fmt_ms_short_date(l)
                )
            }
            (Some(n), None) => format!("Next {}", fmt_ms_short(n)),
            (None, Some(l)) => format!("Last {}", fmt_ms_short(l)),
            (None, None) => "No next run".to_string(),
        }
    };
    let row_label = format!("{} \u{2014} {}", job.name, nextlast_full);
    let mut row_el = row()
        .key(format!("jobs-row/{}", job.id))
        .w_full()
        .gap(gap_w)
        .center_y()
        .py(12.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(((i.min(8)) as f32) * 0.04);
    if status_w > 0.0 {
        row_el = row_el.child(table_status_cell(s, job, status_w));
    }
    row_el = row_el.child(
        el().key(format!("jobs-row-name/{}", job.id))
            .role("button")
            .label(row_label)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .center_y()
            .radius(R_CHIP)
            .hover_fill(c(SURFACE2))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(move |st: &mut State| {
                // The docked drill belongs to the displayed wot only; a
                // row for another wot shown via the Jobs bot-chip filter
                // must not mount a stale empty L2 for the rail's owner.
                if job_bot != owner {
                    return;
                }
                st.jobs.selected_job = Some(jid_name.clone());
                st.jobs.selected_run = None;
                st.jobs.rail_level = 2;
                st.jobs.rail_open = true;
                if !st.connected && !st.jobs.seeded {
                    seed_demo(&mut st.jobs);
                }
            })
            .child(
                col()
                    .key(format!("jobs-row-name-col/{}", job.id))
                    .w_full()
                    .gap(2.0)
                    .child(
                        text(job.name.clone())
                            .key(format!("jobs-row-name-text/{}", job.id))
                            .font(body(14.5, 600.0))
                            .color(c(TEXT))
                            .w_full()
                            .truncate(),
                    )
                    .child(
                        text(nextlast)
                            .key(format!("jobs-row-nextlast/{}", job.id))
                            .font(body(12.5, 400.0).mono())
                            .color(c(TEXT3))
                            .w_full()
                            .truncate(),
                    ),
            ),
    );
    if kind_w > 0.0 {
        row_el = row_el.child(
            el().key(format!("jobs-row-kind-slot/{}", job.id))
                .w(kind_w)
                .shrink()
                .min_w(0.0)
                .child(kind_pill(&job.kind, format!("jobs-row-kind/{}", job.id))),
        );
    }
    if sched_w > 0.0 {
        row_el = row_el.child(
            col()
                .key(format!("jobs-row-schedule/{}", job.id))
                .w(sched_w)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(human_schedule(&job.cron))
                        .key(format!("jobs-row-sched-human/{}", job.id))
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2))
                        .w_full()
                        .truncate(),
                )
                .child(
                    text(job.cron.clone())
                        .key(format!("jobs-row-sched-cron/{}", job.id))
                        .font(body(12.5, 400.0).mono())
                        .color(c(TEXT3))
                        .w_full()
                        .truncate(),
                ),
        );
    }
    row_el = row_el.child(
        row()
            .key(format!("jobs-row-actions/{}", job.id))
            .w(actions_w)
            .shrink()
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .justify_end()
            .child(mini_pill(
                &format!("jobs-row-run/{}", job.id),
                "Run",
                false,
                move |st: &mut State| run_job_now(st, &job_run),
            ))
            .child(mini_pill(
                &format!("jobs-row-toggle/{}", job.id),
                if enabled_now { "Pause" } else { "Resume" },
                false,
                move |st: &mut State| set_job_enabled(st, &jid_toggle, !enabled_now),
            ))
            .child(mini_pill(
                &format!("jobs-row-delete/{}", job.id),
                if armed { "Confirm?" } else { "Delete" },
                false,
                move |st: &mut State| delete_job_armed(st, &jid_del),
            )),
    );
    let _ = jid_run;
    row_el
}

/// Discard the create-job draft and its inline validation/status.
fn reset_create_form(s: &mut State) {
    s.jobs.status.clear();
    s.jobs.form_kind = "agent".to_string();
    s.jobs.form_name.clear();
    s.jobs.form_cron.clear();
    s.jobs.form_body.clear();
    s.jobs.form_secrets.clear();
}

/// Open a clean create-job card for `bot` (page bot or rail wot).
fn open_create_for(s: &mut State, bot: String) {
    reset_create_form(s);
    s.jobs.create_bot = bot;
    s.jobs.show_create = true;
}

/// Close the create-job form modal (shared by Cancel, the top-right X,
/// Escape and backdrop dismissal): discards the draft so reopening starts
/// clean.
fn close_create(s: &mut State) {
    s.jobs.show_create = false;
    s.jobs.create_bot.clear();
    reset_create_form(s);
}

pub fn modal_view(s: &State) -> El {
    let j = &s.jobs;
    let bot = create_owner_bot(s);
    let is_script = j.form_kind == "script";
    let body_label = if is_script { "Script" } else { "Task" };
    let body_placeholder = if is_script {
        "df -h; find /tmp -mtime +30 -delete"
    } else {
        "What should the sub-agent do each run?"
    };
    let mut card = col()
        .key("job-create-card")
        .w(560.0)
        .max_w(560.0)
        .radius(R_MODAL)
        .fill(c("#171717"))
        .border(1.0, c(BORDER2))
        .px(22.0)
        .py(20.0)
        .shadow(12.0, 40.0, c("#00000088"))
        .motion(motion::MORPH)
        .transition(enter_card())
        .enter_in_instant()
        .modal(true, close_create)
        .child(
            row()
                .key("job-create-head")
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text("Create job".to_string())
                        .key("job-create-title")
                        .font(body(16.0, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(pill_button(
                    "job-create-cancel".to_string(),
                    "Cancel".to_string(),
                    false,
                    |st: &mut State| close_create(st),
                ))
                .child(
                    el().key("job-create-close")
                        .role("button")
                        .label("Close job form".to_string())
                        .size(30.0, 30.0)
                        .center()
                        .radius(R_CONTROL)
                        .fill(c("#1a1a1a"))
                        .border(1.0, c(BORDER3))
                        .hover_fill(c("#2a2a2a"))
                        .press_scale(0.96)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|st: &mut State| close_create(st))
                        .shrink()
                        .child(icons::icon(
                            "job-create-close-icon",
                            icons::Icon::X,
                            14.0,
                            c(TEXT2),
                        )),
                ),
        )
        .child(
            text(format!("for {}", s.bot_tag(&bot)))
                .key("job-create-owner")
                .mt(3.0)
                .font(body(12.5, 500.0))
                .color(c(TEXT2)),
        )
        .child(
            col()
                .key("job-kind-field")
                .w_full()
                .mt(14.0)
                .child(field_label("Kind", "job-kind-label"))
                .child(
                    row()
                        .key("job-kind-row")
                        .gap(8.0)
                        .center_y()
                        .mt(6.0)
                        .child(mini_pill(
                            "job-kind-agent",
                            "Agent",
                            !is_script,
                            |st: &mut State| {
                                st.jobs.form_kind = "agent".to_string();
                                st.jobs.status.clear();
                            },
                        ))
                        .child(mini_pill(
                            "job-kind-script",
                            "Script",
                            is_script,
                            |st: &mut State| {
                                st.jobs.form_kind = "script".to_string();
                                st.jobs.status.clear();
                            },
                        )),
                ),
        )
        .child(
            col()
                .key("job-name-field")
                .w_full()
                .mt(14.0)
                .child(field_label("Name", "job-name-label"))
                .child(
                    text_input(&j.form_name, body(13.5, 400.0))
                        .key("job-name-input")
                        .label("Name")
                        .placeholder("Daily briefing", c(TEXT3))
                        .color(c(TEXT))
                        .align_y(Align::Center)
                        .on_edit(|st: &mut State| &mut st.jobs.form_name)
                        .on_input_change(|st: &mut State, _tx: &mut Tx| st.jobs.status.clear())
                        .mt(6.0)
                        .w_full()
                        .h(40.0)
                        .px(12.0)
                        .radius(R_CONTROL)
                        .fill(c("#101010"))
                        .border(1.0, c(BORDER2))
                        .motion(motion::SNAP),
                ),
        )
        .child(
            col()
                .key("job-cron-field")
                .w_full()
                .mt(14.0)
                .child(field_label(
                    "When (daemon local time): minute hour day-of-month month weekday — e.g. 0 9 * * *",
                    "job-cron-label",
                ))
                .child(
                    text_input(&j.form_cron, body(13.5, 400.0).mono())
                        .key("job-cron-input")
                        .label("Cron schedule")
                        .placeholder("0 9 * * *", c(TEXT3))
                        .color(c(TEXT))
                        .align_y(Align::Center)
                        .on_edit(|st: &mut State| &mut st.jobs.form_cron)
                        .on_input_change(|st: &mut State, _tx: &mut Tx| st.jobs.status.clear())
                        .mt(6.0)
                        .w_full()
                        .h(40.0)
                        .px(12.0)
                        .radius(R_CONTROL)
                        .fill(c("#101010"))
                        .border(1.0, c(BORDER2))
                        .motion(motion::SNAP),
                ),
        )
        .child(
            col()
                .key("job-body-field")
                .w_full()
                .mt(14.0)
                .child(field_label(body_label, "job-body-label"))
                .child(
                    text_input(&j.form_body, body(13.5, 400.0))
                        .key("job-body-input")
                        .label(body_label)
                        .placeholder(body_placeholder, c(TEXT3))
                        .color(c(TEXT))
                        .align_y(Align::Center)
                        .on_edit(|st: &mut State| &mut st.jobs.form_body)
                        .on_input_change(|st: &mut State, _tx: &mut Tx| st.jobs.status.clear())
                        .mt(6.0)
                        .w_full()
                        .h(90.0)
                        .px(12.0)
                        .py(10.0)
                        .radius(R_CONTROL)
                        .fill(c("#101010"))
                        .border(1.0, c(BORDER2))
                        .motion(motion::SNAP),
                ),
        );

    if is_script {
        card = card.child(
            col()
                .key("job-secrets-field")
                .w_full()
                .mt(14.0)
                .child(field_label(
                    "Vault secrets as env vars (script jobs) — comma-separated names",
                    "job-secrets-label",
                ))
                .child(
                    text_input(&j.form_secrets, body(13.5, 400.0))
                        .key("job-secrets-input")
                        .label("Vault secrets")
                        .placeholder("GITHUB_TOKEN, SLACK_TOKEN", c(TEXT3))
                        .color(c(TEXT))
                        .align_y(Align::Center)
                        .on_edit(|st: &mut State| &mut st.jobs.form_secrets)
                        .on_input_change(|st: &mut State, _tx: &mut Tx| st.jobs.status.clear())
                        .mt(6.0)
                        .w_full()
                        .h(40.0)
                        .px(12.0)
                        .radius(R_CONTROL)
                        .fill(c("#101010"))
                        .border(1.0, c(BORDER2))
                        .motion(motion::SNAP),
                ),
        );
    }

    if !j.status.is_empty() {
        card = card.child(
            text(j.status.clone())
                .key("job-create-status")
                .mt(10.0)
                .font(body(12.5, 500.0))
                .color(c(RED))
                .w_full(),
        );
    }

    card.child(
        row()
            .key("job-create-actions")
            .w_full()
            .mt(16.0)
            .gap(8.0)
            .justify_end()
            .child(pill_button(
                "job-create-btn".to_string(),
                "Create job".to_string(),
                true,
                |st: &mut State| submit_create(st),
            )),
    )
}

fn jobs_bot_chips(s: &State, active: &str) -> El {
    let mut r = row()
        .key("jobs-bots")
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y();
    for b in &s.bots {
        let id = b.id.clone();
        r = r.child(mini_pill(
            &format!("jobs-bot/{}", b.id),
            &b.label(),
            active == b.id,
            move |st: &mut State| select_page_bot(st, &id),
        ));
    }
    if s.bots.is_empty() && !active.is_empty() {
        r = r.child(mini_pill(
            "jobs-bot/current",
            &s.bot_label(active),
            true,
            |_st: &mut State| {},
        ));
    }
    r
}

/// Switch the Jobs page bot-chip override; refresh that bot (plus the
/// rail's displayed wot). Never touches the docked rail's drill/purpose.
fn select_page_bot(s: &mut State, id: &str) {
    if page_bot(s) == id {
        return;
    }
    s.jobs.loaded_bot = id.to_string();
    s.jobs.query.clear();
    s.jobs.query.focused = false;
    s.jobs.create_bot.clear();
    refresh_with_bots(s, &[id.to_string()]);
}

pub fn view(s: &State, pane_w: f32) -> El {
    let j = &s.jobs;
    let bot = page_bot(s);

    let mut page = col()
        .key("jobs-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(14.0);
    page = page.child(jobs_bot_chips(s, &bot));
    page = page.child(
        text(
            "Scheduled jobs and the runs they produce. Agent jobs hand each run to a \
             sub-agent;\nscript jobs run shell commands with no AI. Results are recorded \
             here, not sent to the wot (newest runs first, up to 30)."
                .to_string(),
        )
        .key("jobs-intro")
        .font(body(12.5, 400.0))
        .color(c(TEXT3))
        .w_full()
        .wrap()
        .shrink()
        .min_w(0.0),
    );

    // ---- toolbar: live search + Add job
    let search_field = text_input(&j.query, body(13.5, 400.0))
        .key("jobs-search")
        .label("Search jobs")
        .placeholder("Search jobs…", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(36.0)
        .px(12.0)
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.jobs.query);
    page = page.child(
        row()
            .key("jobs-toolbar")
            .w_full()
            .gap(8.0)
            .center_y()
            .child(search_field)
            .child(pill_button(
                "jobs-open-add".to_string(),
                (if j.show_create { "Close" } else { "+ Add job" }).to_string(),
                !j.show_create,
                |st: &mut State| {
                    if st.jobs.show_create {
                        close_create(st);
                    } else {
                        let bot = page_bot(st);
                        open_create_for(st, bot);
                    }
                },
            )),
    );

    // ---- filters
    page = page.child(
        row()
            .key("jobs-filters")
            .w_full()
            .flex_wrap()
            .gap(6.0)
            .center_y()
            .child(mini_pill(
                "jobs-filter-all",
                "All",
                j.filter_kind.is_none() && j.filter_enabled.is_none(),
                |st: &mut State| {
                    st.jobs.filter_kind = None;
                    st.jobs.filter_enabled = None;
                },
            ))
            .child(mini_pill(
                "jobs-filter-kind-agent",
                "Agent",
                j.filter_kind.as_deref() == Some("agent"),
                |st: &mut State| {
                    st.jobs.filter_kind = if st.jobs.filter_kind.as_deref() == Some("agent") {
                        None
                    } else {
                        Some("agent".to_string())
                    };
                },
            ))
            .child(mini_pill(
                "jobs-filter-kind-script",
                "Script",
                j.filter_kind.as_deref() == Some("script"),
                |st: &mut State| {
                    st.jobs.filter_kind = if st.jobs.filter_kind.as_deref() == Some("script") {
                        None
                    } else {
                        Some("script".to_string())
                    };
                },
            ))
            .child(
                el().key("jobs-filter-sep")
                    .w(1.0)
                    .h(16.0)
                    .mx(4.0)
                    .fill(c(BORDER2)),
            )
            .child(mini_pill(
                "jobs-filter-enabled-on",
                "Enabled",
                j.filter_enabled == Some(true),
                |st: &mut State| {
                    st.jobs.filter_enabled = if st.jobs.filter_enabled == Some(true) {
                        None
                    } else {
                        Some(true)
                    };
                },
            ))
            .child(mini_pill(
                "jobs-filter-enabled-off",
                "Paused",
                j.filter_enabled == Some(false),
                |st: &mut State| {
                    st.jobs.filter_enabled = if st.jobs.filter_enabled == Some(false) {
                        None
                    } else {
                        Some(false)
                    };
                },
            )),
    );

    // ---- jobs table (management surface; runs live in the rail drill)
    page.child(jobs_table(s, pane_w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_schedule_common_shapes() {
        assert_eq!(human_schedule("0 1 * * *"), "Nightly 1:00 AM");
        assert_eq!(human_schedule("0 9 * * *"), "Daily 9:00 AM");
        assert_eq!(human_schedule("30 13 * * *"), "Daily 1:30 PM");
        assert_eq!(human_schedule("30 8 * * 1-5"), "Weekdays 8:30 AM");
        assert_eq!(human_schedule("0 3 * * 0"), "Weekly Sun 3:00 AM");
        assert_eq!(human_schedule("* * * * *"), "* * * * *");
        assert_eq!(human_schedule("bogus"), "bogus");
    }

    #[test]
    fn rail_scene_state_and_derived_running() {
        let mut s = crate::demo_state();
        super::show_rail_scene(&mut s, 1, None, None);
        assert!(s.jobs.rail_open);
        assert_eq!(s.jobs.rail_level, 1);
        assert!(!s.jobs.jobs.is_empty(), "demo jobs seeded for the rail bot");
        assert!(
            s.jobs.jobs.iter().all(|j| j.bot == "launch-bot"),
            "seeded jobs belong to the demo display wot"
        );
        assert!(
            super::job_is_running(&s, "j1"),
            "j1 derives Running from its running run, not last_status"
        );
        super::show_rail_scene(&mut s, 3, Some("j2"), Some("r2"));
        assert_eq!(s.jobs.selected_run.as_deref(), Some("r2"));
    }

    #[test]
    fn preview_run_prefers_running_then_latest() {
        let mut s = crate::demo_state();
        super::show_rail_scene(&mut s, 1, None, None);
        let p = super::preview_run(&s, "launch-bot").expect("a preview run");
        assert_eq!(p.id, "r1", "running run previews first");
        assert_eq!(p.status, "running");
        // Finish it: the preview falls back to the latest job run (r4,
        // newest by delivery order after r1 in the seed list order).
        for r in s.jobs.runs.iter_mut() {
            if r.id == "r1" {
                r.status = "succeeded".to_string();
            }
        }
        let p2 = super::preview_run(&s, "launch-bot").expect("a preview run");
        assert_ne!(p2.status, "running");
        assert!(super::preview_run(&s, "no-such-bot").is_none());
    }

    #[test]
    fn list_requests_are_scoped_to_the_display_bot() {
        let jobs = super::jobs_list_op("launch-bot");
        assert_eq!(jobs["type"], "list_jobs");
        assert_eq!(
            jobs["bot"], "launch-bot",
            "jobs fetch is per-bot, not global"
        );
        let runs = super::runs_list_op("launch-bot");
        assert_eq!(runs["type"], "list_runs");
        assert_eq!(runs["bot"], "launch-bot", "runs fetch is per-bot");
        assert_eq!(runs["job"], serde_json::Value::Null);
        assert_eq!(runs["limit"], 30);
    }

    #[test]
    fn selection_pruned_when_lists_replace() {
        let mut s = crate::demo_state();
        super::show_rail_scene(&mut s, 3, Some("j1"), Some("r3"));
        // Runs reply without r3 (job still present in the jobs list):
        // run selection clears and the drill steps back to L2.
        let runs_msg = serde_json::json!({
            "type": "runs", "req_id": "x",
            "runs": [{
                "id": "r1", "bot": "launch-bot", "kind": "job", "job_id": "j1",
                "name": "Daily briefing", "task": "t", "status": "running",
                "report": "", "session": "run-session-1", "parent_session": null,
                "started_ms": 1_700_000_000_000_i64, "finished_ms": null
            }]
        });
        assert!(handle_runs(&mut s, &runs_msg));
        assert_eq!(s.jobs.selected_job.as_deref(), Some("j1"));
        assert_eq!(s.jobs.selected_run, None, "absent run pruned");
        assert_eq!(s.jobs.rail_level, 2, "L3 steps back to L2");
        // Jobs reply without j1: whole drill resets to L1.
        let jobs_msg = serde_json::json!({
            "type": "jobs", "req_id": "y",
            "jobs": [{
                "id": "j2", "bot": "launch-bot", "name": "Disk cleanup", "kind": "script",
                "cron": "0 3 * * 0", "task": "", "script": "df -h", "secrets": [],
                "enabled": true, "next_run_ms": null,
                "last_status": null, "last_run_ms": null, "last_summary": null
            }]
        });
        assert!(handle_jobs(&mut s, &jobs_msg));
        assert_eq!(s.jobs.selected_job, None, "absent job pruned");
        assert_eq!(s.jobs.selected_run, None);
        assert_eq!(s.jobs.rail_level, 1, "back to routines");
        // Negative control: a reply that still contains the selection
        // keeps it (and the level) untouched.
        super::show_rail_scene(&mut s, 3, Some("j2"), Some("r2"));
        // show_rail_scene reseeds only when unseeded; jobs list currently
        // holds just j2 and runs just r1, so re-prune via empty replies is
        // covered above — here assert reset helper directly.
        super::reset_rail_selection(&mut s);
        assert_eq!(s.jobs.selected_job, None);
        assert_eq!(s.jobs.selected_run, None);
        assert_eq!(s.jobs.rail_level, 1);
    }

    #[test]
    fn cancel_run_now_reports_send_failure_and_clears_on_success() {
        let mut s = crate::demo_state();
        super::show_rail_scene(&mut s, 3, Some("j1"), Some("r1"));
        assert_eq!(s.jobs.runs[0].id, "r1");
        assert_eq!(s.jobs.runs[0].status, "running");
        // Connected but no writer: send_op returns false.
        s.connected = true;
        super::cancel_run_now(&mut s, "r1");
        assert_eq!(
            s.jobs.cancel_error,
            Some(("r1".to_string(), "Couldn't cancel that run.".to_string())),
            "failed send surfaces an honest status for that run"
        );
        assert_eq!(s.jobs.runs[0].status, "running", "run untouched on failure");
        // Offline (demo) path cancels locally and clears the error.
        s.connected = false;
        super::cancel_run_now(&mut s, "r1");
        assert_eq!(s.jobs.runs[0].status, "cancelled");
        assert_eq!(s.jobs.cancel_error, None);
    }

    #[test]
    fn fmt_ms_known_values() {
        assert_eq!(fmt_ms(0), "1970-01-01 00:00");
        assert_eq!(fmt_ms(1_700_000_000_000), "2023-11-14 22:13");
        assert_eq!(fmt_ms(86_400_000), "1970-01-02 00:00");
        assert_eq!(fmt_ms(1_700_000_000_000 + 60_000), "2023-11-14 22:14");
        // Short forms for the squeezed table subline.
        assert_eq!(fmt_ms_short_date(0), "Jan 1");
        assert_eq!(fmt_ms_short(0), "Jan 1 \u{00b7} 12 AM");
        assert_eq!(fmt_ms_short(1_700_000_000_000), "Nov 14 \u{00b7} 10:13 PM");
        assert_eq!(fmt_ms_short(86_400_000), "Jan 2 \u{00b7} 12 AM");
    }

    #[test]
    fn handle_jobs_parses_minimal_json() {
        let mut s = crate::demo_state();
        let msg = serde_json::json!({
            "type": "jobs", "req_id": "r1",
            "jobs": [{
                "id": "j9", "bot": "default", "name": "Nightly", "kind": "agent",
                "cron": "0 2 * * *", "task": "tidy", "script": "", "secrets": [],
                "enabled": true, "next_run_ms": 1_700_086_400_000_i64,
                "last_status": "succeeded", "last_run_ms": 1_699_913_600_000_i64,
                "last_summary": "ok"
            }]
        });
        assert!(handle_jobs(&mut s, &msg));
        assert_eq!(s.jobs.jobs.len(), 1);
        let job = &s.jobs.jobs[0];
        assert_eq!(job.id, "j9");
        assert_eq!(job.name, "Nightly");
        assert_eq!(job.kind, "agent");
        assert_eq!(job.cron, "0 2 * * *");
        assert!(job.enabled);
        assert_eq!(job.next_run_ms, Some(1_700_086_400_000));
        assert_eq!(job.last_status.as_deref(), Some("succeeded"));
        assert_eq!(job.last_summary.as_deref(), Some("ok"));
        // A `runs` message is not a `jobs` reply.
        assert!(!handle_jobs(
            &mut s,
            &serde_json::json!({ "type": "runs", "runs": [] })
        ));
    }

    #[test]
    fn handle_runs_parses_minimal_json() {
        let mut s = crate::demo_state();
        let msg = serde_json::json!({
            "type": "runs", "req_id": "r2",
            "runs": [{
                "id": "r9", "bot": "default", "kind": "job", "job_id": "j9",
                "name": "Nightly", "task": "tidy", "status": "failed",
                "report": "exit 1\nboom", "session": null, "parent_session": "sess-1",
                "started_ms": 1_700_000_000_000_i64, "finished_ms": null,
                "model": "fake-sub", "effort": "high", "context_pct": 42.5
            }]
        });
        assert!(handle_runs(&mut s, &msg));
        assert_eq!(s.jobs.runs.len(), 1);
        let run = &s.jobs.runs[0];
        assert_eq!(run.parent_session.as_deref(), Some("sess-1"));
        assert_eq!(run.model.as_deref(), Some("fake-sub"));
        assert_eq!(run.effort.as_deref(), Some("high"));
        assert_eq!(run.context_pct, Some(42.5));
        assert_eq!(run.id, "r9");
        assert_eq!(run.status, "failed");
        assert_eq!(run.report, "exit 1\nboom");
        assert_eq!(run.session, None);
        assert_eq!(run.started_ms, 1_700_000_000_000);
        assert!(!handle_runs(
            &mut s,
            &serde_json::json!({ "type": "jobs", "jobs": [] })
        ));
    }

    /// Render only the Jobs page at the full 900px width for the
    /// page-internal narrow-layout test (the Settings modal shell has its
    /// own 200px rail plus the sidebar; shell integration has runtime
    /// tests in main.rs).
    fn jobs_table_view_900(s: &crate::State, _cx: &mut rune::Cx<crate::State>) -> El {
        view(s, 900.0)
    }

    #[test]
    fn jobs_table_name_column_visible_at_900() {
        // UI-wave-B item 2: at 900x600 the fixed columns sum past the
        // pane and the growing Name column vanished; the narrow column
        // set keeps Name + header + first cell inside the table, and
        // the intro wraps inside its box.
        let mut s = crate::demo_state();
        s.settings_open = true;
        s.last_settings_open = true;
        crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Jobs);
        let bot = s.display_bot();
        s.last_display_bot = bot.clone();
        s.last_settings_rail = Some(crate::settings_page::RailDest::Jobs);
        seed_demo(&mut s.jobs);
        let mut r = rune::Runtime::new(
            s,
            jobs_table_view_900,
            (900.0, 600.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        let rect_of = |r: &rune::Runtime<crate::State>, key: &str| {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
        };
        let table = rect_of(&r, "jobs-table").expect("jobs table");
        let name_th = rect_of(&r, "jobs-th-name").expect("Name header mounted");
        assert!(
            name_th[2] >= 24.0,
            "Name header has real width at 900: {name_th:?}"
        );
        assert!(
            name_th[0] >= table[0] - 1.0 && name_th[0] + name_th[2] <= table[0] + table[2] + 1.0,
            "Name header inside table: {name_th:?} vs {table:?}"
        );
        let first_cell = r
            .elements()
            .into_iter()
            .find(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("jobs-row-name-text/"))
            })
            .expect("first row name cell");
        assert!(
            first_cell.rect[2] >= 24.0,
            "first Name cell has real width: {:?}",
            first_cell.rect
        );
        assert!(
            first_cell.rect[0] + first_cell.rect[2] <= 900.0 + 1.0,
            "name cell inside window: {:?}",
            first_cell.rect
        );
        // No table header/cell paints past the window's right edge.
        for e in r.elements() {
            if e.exiting
                || !e
                    .key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("jobs-") || k.starts_with("job-"))
            {
                continue;
            }
            let past = e.rect[0] + e.rect[2] > 901.0;
            assert!(
                !past,
                "element past window right edge: key={:?} rect={:?}",
                e.key, e.rect
            );
        }
        let intro = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("jobs-intro") && !e.exiting)
            .expect("jobs intro");
        if let Some(ts) = intro.text_size {
            assert!(
                ts[0] <= intro.rect[2] + 2.0,
                "intro wraps inside its box: text {ts:?} vs rect {:?}",
                intro.rect
            );
        }
    }

    #[test]
    fn jobs_table_virtual_rows_mount_bounded_window_at_2000_jobs() {
        // F7: with 2000 jobs the mounted table rows stay a small
        // window (not 2000 elements), the poll cache holds every
        // filtered index, and the running set is queryable.
        let mut s = crate::demo_state();
        s.settings_open = true;
        s.last_settings_open = true;
        crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Jobs);
        let bot = s.display_bot();
        s.last_display_bot = bot.clone();
        s.last_settings_rail = Some(crate::settings_page::RailDest::Jobs);
        s.jobs.seeded = true;
        s.jobs.jobs = (0..2000)
            .map(|i| JobRow {
                id: format!("job-{i}"),
                bot: bot.clone(),
                name: format!("Job number {i}"),
                kind: "agent".into(),
                cron: "0 9 * * *".into(),
                task: format!("Task body for job {i} with enough text."),
                script: String::new(),
                secrets: Vec::new(),
                enabled: true,
                next_run_ms: Some(1_700_086_400_000),
                last_status: Some("succeeded".into()),
                last_run_ms: Some(1_699_913_600_000),
                last_summary: None,
            })
            .collect();
        s.jobs.runs = vec![RunRow {
            id: "run-x".into(),
            bot: bot.clone(),
            kind: "job".into(),
            job_id: Some("job-7".into()),
            name: "Job number 7".into(),
            task: String::new(),
            status: "running".into(),
            report: String::new(),
            session: None,
            parent_session: None,
            started_ms: 1_700_000_000_000,
            finished_ms: None,
            model: None,
            effort: None,
            context_pct: None,
        }];
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(
            r.state.jobs.filtered_idx.len(),
            2000,
            "poll cache holds every job index"
        );
        assert!(
            r.state.jobs.cache_fresh,
            "jobs cache validated by poll on the Jobs page"
        );
        assert!(
            super::job_is_running(&r.state, "job-7"),
            "running set built once per change, not scanned per row"
        );
        assert!(!super::job_is_running(&r.state, "job-8"));
        let mounted = r
            .elements()
            .iter()
            .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("jobs-row/")))
            .count();
        assert!(
            (1..100).contains(&mounted),
            "virtual table mounts a bounded window, got {mounted} of 2000"
        );
        assert!(r.find("jobs-row/job-0").is_some(), "first row mounted");
        // Steady polls do not recompute the cache.
        let g = r.state.jobs.filtered_gen;
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(
            r.state.jobs.filtered_gen, g,
            "unchanged Jobs polls skip the cache recompute"
        );
    }

    fn jobs_runtime_at(s: crate::State, w: f32, h: f32) -> rune::Runtime<crate::State> {
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (w, h),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        r
    }

    fn jobs_press(r: &mut rune::Runtime<crate::State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("press {key} present"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
    }

    fn jobs_settle(r: &mut rune::Runtime<crate::State>) {
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
    }

    fn jobs_type_text(r: &mut rune::Runtime<crate::State>, text: &str) {
        for ch in text.chars() {
            r.key(rune::KeyEvent {
                key: rune::Key::Text(ch.to_string()),
                mods: rune::Mods::default(),
            });
            r.frame(1.0 / 60.0);
        }
    }

    fn jobs_text_of(r: &rune::Runtime<crate::State>, key: &str) -> Option<String> {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .and_then(|e| e.text)
    }

    fn jobs_rect_of(r: &rune::Runtime<crate::State>, key: &str) -> Option<[f32; 4]> {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .map(|e| e.rect)
    }

    /// Jobs page bot-chip inside Settings > Jobs: table + search + create
    /// modal follow the selected wot; the docked Chat rail stays on the
    /// display bot. Also covers on_open resetting the chip override.
    #[test]
    fn jobs_page_bot_switcher_scopes_page_and_keeps_rail_on_display_bot() {
        let mut s = crate::demo_state();
        seed_demo(&mut s.jobs);
        s.jobs.jobs.push(JobRow {
            id: "d1".into(),
            bot: "data-bot".into(),
            name: "Weekly numbers".into(),
            kind: "agent".into(),
            cron: "0 7 * * *".into(),
            task: "Refresh the weekly numbers".into(),
            script: String::new(),
            secrets: Vec::new(),
            enabled: true,
            next_run_ms: Some(1_700_086_400_000),
            last_status: Some("succeeded".into()),
            last_run_ms: Some(1_699_913_600_000),
            last_summary: Some("Numbers refreshed".into()),
        });
        s.jobs.jobs_gen = s.jobs.jobs_gen.wrapping_add(1);
        crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Jobs);
        show_rail_scene(&mut s, 1, None, None);
        let mut r = jobs_runtime_at(s, 1280.0, 800.0);
        assert!(r.find("jobs-page").is_some(), "Jobs settings page mounted");
        assert!(r.find("jobs-bots").is_some(), "bot chips row rendered");
        assert!(r.find("jobs-bot/launch-bot").is_some());
        assert!(r.find("jobs-bot/data-bot").is_some());
        assert_eq!(
            r.state.jobs.loaded_bot, "launch-bot",
            "on_open selects the displayed wot"
        );
        assert!(
            r.state
                .jobs
                .filtered_idx
                .iter()
                .all(|&i| r.state.jobs.jobs[i].bot == "launch-bot"),
            "initial page table is scoped to the displayed wot"
        );
        assert!(r.find("jobs-row/j1").is_some(), "launch-bot row rendered");
        assert!(
            r.find("jobs-row/d1").is_none(),
            "other wot job filtered out"
        );
        assert!(
            r.find("jobs-rail-job/j1").is_some(),
            "rail shows display wot job"
        );
        assert!(r.find("jobs-rail-job/d1").is_none());
        assert_eq!(
            jobs_text_of(&r, "jobs-rail-preview-name").as_deref(),
            Some("Daily briefing"),
            "rail preview stays on the display bot"
        );
        // Switch the Jobs page to data-bot via its chip.
        jobs_press(&mut r, "jobs-bot/data-bot");
        assert_eq!(r.state.jobs.loaded_bot, "data-bot");
        assert_eq!(r.state.jobs.filtered_idx.len(), 1);
        assert_eq!(
            r.state.jobs.jobs[r.state.jobs.filtered_idx[0]].bot,
            "data-bot"
        );
        assert!(r.find("jobs-row/d1").is_some(), "data-bot row rendered");
        assert!(
            r.find("jobs-row/j1").is_none(),
            "launch-bot row gone from table"
        );
        // Search is scoped to the selected bot: a launch-bot-only query
        // finds nothing in data-bot's jobs.
        r.update(|st, _| st.jobs.query = TextEdit::new("Daily briefing"));
        jobs_settle(&mut r);
        assert!(r.state.jobs.filtered_idx.is_empty());
        assert!(r.find("jobs-row/d1").is_none());
        r.update(|st, _| st.jobs.query.clear());
        jobs_settle(&mut r);
        assert!(r.find("jobs-row/d1").is_some());
        // Rail still shows the display bot's data, untouched by the chip.
        assert!(
            r.find("jobs-rail-job/j1").is_some(),
            "rail keeps display wot"
        );
        assert!(
            r.find("jobs-rail-job/d1").is_none(),
            "rail never shows page wot"
        );
        assert_eq!(
            jobs_text_of(&r, "jobs-rail-preview-name").as_deref(),
            Some("Daily briefing")
        );
        // Create modal follows the selected page bot.
        jobs_press(&mut r, "jobs-open-add");
        assert!(r.find("job-create-card").is_some());
        assert_eq!(r.state.jobs.create_bot, "data-bot");
        assert_eq!(
            jobs_text_of(&r, "job-create-owner").as_deref(),
            Some("for @data-bot")
        );
        r.update(|st, _| {
            st.jobs.form_name = TextEdit::new("Data check");
            st.jobs.form_cron = TextEdit::new("0 6 * * *");
            st.jobs.form_body = TextEdit::new("check numbers");
        });
        jobs_settle(&mut r);
        jobs_press(&mut r, "job-create-btn");
        assert!(r.find("job-create-card").is_none(), "submit closes modal");
        let created = r
            .state
            .jobs
            .jobs
            .iter()
            .find(|j| j.name == "Data check")
            .expect("offline create added row");
        assert_eq!(created.bot, "data-bot", "created for the selected page wot");
        // Create-from-rail still targets the rail's display wot (from
        // the chat, beside which it stays docked).
        jobs_press(&mut r, "settings-back");
        assert!(!r.state.settings_open);
        jobs_press(&mut r, "jobs-rail-new");
        assert!(r.find("job-create-card").is_some());
        assert_eq!(r.state.jobs.create_bot, "launch-bot");
        assert_eq!(
            jobs_text_of(&r, "job-create-owner").as_deref(),
            Some("for @launch-bot")
        );
    }

    #[test]
    fn jobs_on_open_resets_page_bot_to_display_bot() {
        let mut s = crate::demo_state();
        s.jobs.loaded_bot = "data-bot".into();
        on_open(&mut s);
        assert_eq!(s.jobs.loaded_bot, s.display_bot());
    }

    /// Issue 8: docked rail footer + New routine opens the create-job modal
    /// directly (no dead-end Settings navigation only).
    #[test]
    fn jobs_rail_new_opens_create_card() {
        let s = crate::demo_state();
        let mut r = jobs_runtime_at(s, 1280.0, 800.0);
        jobs_press(&mut r, "jobs-rail-toggle");
        assert!(r.state.jobs.rail_open, "rail opened");
        r.state.jobs.status = "stale validation".into();
        jobs_press(&mut r, "jobs-rail-new");
        assert!(r.state.jobs.show_create, "rail new opens create modal");
        assert!(r.find("job-create-card").is_some(), "create card mounted");
        assert_eq!(r.state.jobs.status, "", "stale status cleared");
        assert_eq!(r.state.jobs.create_bot, "launch-bot");
        assert_eq!(
            jobs_text_of(&r, "job-create-owner").as_deref(),
            Some("for @launch-bot")
        );
    }

    /// Issue 19: closing the rail via X or the Chat header toggle resets
    /// the drill so reopening starts at L1.
    #[test]
    fn rail_close_resets_drill_and_reopen_lands_at_l1() {
        let mut s = crate::demo_state();
        show_rail_scene(&mut s, 3, Some("j1"), Some("r3"));
        let mut r = jobs_runtime_at(s, 1280.0, 800.0);
        assert_eq!(r.state.jobs.rail_level, 3);
        assert!(r.find("jobs-rail-l3").is_some());
        jobs_press(&mut r, "jobs-rail-close-l3");
        assert!(!r.state.jobs.rail_open, "X closes the rail");
        assert_eq!(r.state.jobs.rail_level, 1, "X reset drill to L1");
        assert_eq!(r.state.jobs.selected_job, None);
        assert_eq!(r.state.jobs.selected_run, None);
        jobs_press(&mut r, "jobs-rail-toggle");
        assert!(r.state.jobs.rail_open, "header toggle reopens");
        assert_eq!(r.state.jobs.rail_level, 1, "reopen lands at L1");
        assert!(r.find("jobs-rail-l1").is_some());
        assert!(r.find("jobs-rail-l3").is_none());
        // Drill back to L3, then close via the Chat header toggle.
        jobs_press(&mut r, "jobs-rail-job/j1");
        jobs_press(&mut r, "jobs-rail-run/r3");
        assert_eq!(r.state.jobs.rail_level, 3);
        jobs_press(&mut r, "jobs-rail-toggle");
        assert!(!r.state.jobs.rail_open, "header toggle closes the rail");
        assert_eq!(r.state.jobs.rail_level, 1, "header close resets drill");
        assert_eq!(r.state.jobs.selected_job, None);
        assert_eq!(r.state.jobs.selected_run, None);
        jobs_press(&mut r, "jobs-rail-toggle");
        assert_eq!(r.state.jobs.rail_level, 1);
        assert!(r.find("jobs-rail-l1").is_some(), "reopened at L1");
    }

    /// Issue 17: Cancel/X/Esc/backdrop discard the create draft and editing
    /// fields or kind clears the inline validation status.
    #[test]
    fn jobs_create_close_discards_draft_and_edit_clears_status() {
        let mut s = crate::demo_state();
        seed_demo(&mut s.jobs);
        crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Jobs);
        let mut r = jobs_runtime_at(s, 1280.0, 800.0);
        jobs_press(&mut r, "jobs-open-add");
        jobs_settle(&mut r);
        assert!(r.find("job-create-card").is_some());
        // Empty submit reports inside the modal.
        jobs_press(&mut r, "job-create-btn");
        jobs_settle(&mut r);
        assert!(r.find("job-create-card").is_some());
        assert_eq!(r.state.jobs.status, "Give the job a name.");
        assert!(r.find("job-create-status").is_some());
        // Typing a name clears the status.
        jobs_press(&mut r, "job-name-input");
        r.update(|st, _| st.jobs.form_name.focused = true);
        r.frame(1.0 / 60.0);
        jobs_type_text(&mut r, "Nightly");
        assert_eq!(r.state.jobs.form_name.text, "Nightly");
        assert_eq!(r.state.jobs.status, "");
        assert!(r.find("job-create-status").is_none());
        // Missing cron errors again; switching kind clears it.
        jobs_press(&mut r, "job-create-btn");
        assert!(r.state.jobs.status.contains("schedule"));
        jobs_press(&mut r, "job-kind-script");
        assert_eq!(r.state.jobs.form_kind, "script");
        assert_eq!(r.state.jobs.status, "");
        assert!(r.find("job-create-status").is_none());
        // Fill fields then Cancel: everything discarded.
        r.update(|st, _| {
            st.jobs.form_cron = TextEdit::new("0 9 * * *");
            st.jobs.form_body = TextEdit::new("echo hi");
            st.jobs.form_secrets = TextEdit::new("TOKEN");
        });
        jobs_settle(&mut r);
        jobs_press(&mut r, "job-create-cancel");
        assert!(!r.state.jobs.show_create);
        assert!(r.state.jobs.status.is_empty());
        assert_eq!(r.state.jobs.form_kind, "agent");
        assert!(r.state.jobs.form_name.text.is_empty());
        assert!(r.state.jobs.form_cron.text.is_empty());
        assert!(r.state.jobs.form_body.text.is_empty());
        assert!(r.state.jobs.form_secrets.text.is_empty());
        assert!(r.state.jobs.create_bot.is_empty());
        // Reopening starts clean.
        jobs_press(&mut r, "jobs-open-add");
        jobs_settle(&mut r);
        assert!(r.find("job-create-card").is_some());
        assert_eq!(r.state.jobs.form_kind, "agent");
        assert!(r.state.jobs.form_name.text.is_empty());
        assert!(r.state.jobs.form_cron.text.is_empty());
        assert!(r.state.jobs.form_body.text.is_empty());
        assert!(r.state.jobs.form_secrets.text.is_empty());
        assert!(r.state.jobs.status.is_empty());
        // Escape also discards a draft.
        r.update(|st, _| {
            st.jobs.form_name = TextEdit::new("Draft");
            st.jobs.form_cron = TextEdit::new("0 1 * * *");
            st.jobs.form_body = TextEdit::new("task");
        });
        jobs_settle(&mut r);
        r.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        jobs_settle(&mut r);
        assert!(!r.state.jobs.show_create, "Escape closes the modal");
        assert!(
            r.state.jobs.form_name.text.is_empty(),
            "Escape discards draft"
        );
        assert!(r.state.jobs.form_cron.text.is_empty());
        // X close discards too.
        jobs_press(&mut r, "jobs-open-add");
        r.update(|st, _| {
            st.jobs.form_name = TextEdit::new("Draft 2");
            st.jobs.form_body = TextEdit::new("task");
        });
        jobs_settle(&mut r);
        jobs_press(&mut r, "job-create-close");
        assert!(!r.state.jobs.show_create, "X closes the modal");
        assert!(r.state.jobs.form_name.text.is_empty(), "X discards draft");
        // Backdrop click discards too.
        jobs_press(&mut r, "jobs-open-add");
        r.update(|st, _| {
            st.jobs.form_name = TextEdit::new("Draft 3");
            st.jobs.form_body = TextEdit::new("task");
        });
        jobs_settle(&mut r);
        r.pointer_down(4.0, 4.0);
        r.pointer_up(4.0, 4.0);
        jobs_settle(&mut r);
        assert!(!r.state.jobs.show_create, "backdrop closes the modal");
        assert!(
            r.state.jobs.form_name.text.is_empty(),
            "backdrop discards draft"
        );
    }

    #[test]
    fn jobs_columns_fit_at_modal_pane_widths() {
        let s = crate::demo_state();
        for pane_w in [390.0_f32, 469.0, 640.0, 770.0, 919.0] {
            let (gap, status, kind, sched, actions) = jobs_columns(&s, pane_w);
            let mut fixed = actions;
            let mut gaps = 1.0;
            for w in [status, kind, sched] {
                if w > 0.0 {
                    fixed += w;
                    gaps += 1.0;
                }
            }
            let name_w = (pane_w - 80.0) - fixed - gaps * gap;
            assert!(
                name_w >= 40.0,
                "pane {pane_w}: Name has real width {name_w} (cols {status}/{kind}/{sched}/{actions})"
            );
        }
        let (_, status, kind, sched, actions) = jobs_columns(&s, 390.0);
        assert_eq!(
            (status, kind, sched),
            (0.0, 0.0, 0.0),
            "compact drops sides"
        );
        assert!(
            actions >= 190.0,
            "actions keep room for three pills: {actions}"
        );
        let (_, status, kind, sched, _) = jobs_columns(&s, 770.0);
        assert!(
            status > 0.0 && kind > 0.0 && sched > 0.0,
            "1280 modal pane keeps all columns"
        );
    }

    /// Issue 11: at the 900x600 minimum window the Settings > Jobs table
    /// still shows Name + Actions and nothing overflows the window.
    #[test]
    fn jobs_table_fits_settings_modal_at_900x600() {
        // In the Settings modal, and as a page inside the shell surface.
        for (modal, container) in [(true, "settings-modal-card"), (false, "surface")] {
            let mut s = crate::demo_state();
            s.settings_open = modal;
            seed_demo(&mut s.jobs);
            crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Jobs);
            let r = jobs_runtime_at(s, 900.0, 600.0);
            assert!(r.find("jobs-page").is_some(), "Jobs settings pane mounted");
            assert!(r.find("jobs-bots").is_some(), "bot chips row present");
            let inside_window = |rect: [f32; 4], label: &str| {
                assert!(
                    rect[0] >= -1.0
                        && rect[1] >= -1.0
                        && rect[0] + rect[2] <= 901.0
                        && rect[1] + rect[3] <= 601.0,
                    "{label} inside 900x600 window: {rect:?}"
                );
            };
            let card = jobs_rect_of(&r, container).expect("modal card");
            inside_window(card, "settings modal card");
            // Toolbar at the 900x600 modal pane: search + Add job fit without
            // the removed in-page Routines pill.
            assert!(
                r.find("jobs-rail-toggle-btn").is_none(),
                "Jobs toolbar has no rail toggle"
            );
            let toolbar = jobs_rect_of(&r, "jobs-toolbar").expect("jobs toolbar");
            assert!(
                toolbar[0] >= 0.0 && toolbar[0] + toolbar[2] <= 901.0,
                "toolbar inside window: {toolbar:?}"
            );
            let search = jobs_rect_of(&r, "jobs-search").expect("jobs search");
            assert!(search[2] >= 80.0, "search keeps usable width: {search:?}");
            inside_window(search, "jobs search");
            let add = jobs_rect_of(&r, "jobs-open-add").expect("Add job pill");
            assert!(add[2] >= 60.0, "Add job pill visible: {add:?}");
            inside_window(add, "Add job pill");
            let table = jobs_rect_of(&r, "jobs-table").expect("jobs table");
            assert!(
                table[0] >= 0.0 && table[0] + table[2] <= 901.0,
                "table width inside window: {table:?}"
            );
            let name_th = jobs_rect_of(&r, "jobs-th-name").expect("Name header");
            assert!(
                name_th[2] >= 24.0,
                "Name header has real width at 900: {name_th:?}"
            );
            inside_window(name_th, "Name header");
            let actions_th = jobs_rect_of(&r, "jobs-th-actions").expect("Actions header");
            assert!(
                actions_th[2] >= 24.0,
                "Actions header visible: {actions_th:?}"
            );
            inside_window(actions_th, "Actions header");
            let name_cell = jobs_rect_of(&r, "jobs-row-name-text/j1").expect("first row name cell");
            assert!(
                name_cell[2] >= 24.0,
                "first row Name cell real width: {name_cell:?}"
            );
            inside_window(name_cell, "first row Name cell");
            for key in [
                "jobs-row/j1",
                "jobs-row-actions/j1",
                "jobs-row-run/j1",
                "jobs-row-toggle/j1",
                "jobs-row-delete/j1",
            ] {
                let rect = jobs_rect_of(&r, key).unwrap_or_else(|| panic!("{key} mounted"));
                inside_window(rect, key);
            }
            // Nothing on the Jobs page paints past the window's horizontal edges.
            for e in r.elements() {
                if e.exiting
                    || !e
                        .key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("jobs-") || k.starts_with("job-"))
                {
                    continue;
                }
                assert!(
                    e.rect[0] >= -1.0 && e.rect[0] + e.rect[2] <= 901.0,
                    "element past horizontal window edge: key={:?} rect={:?}",
                    e.key,
                    e.rect
                );
            }
        }
    }

    /// Multi-bot replies merge by requested bot so fetching the Jobs page
    /// bot never wipes the docked rail's wot (or vice versa).
    #[test]
    fn bot_scoped_jobs_replies_merge_without_clobbering_other_bot() {
        let mut s = crate::demo_state();
        seed_demo(&mut s.jobs);
        let before_launch = s.jobs.jobs.iter().filter(|j| j.bot == "launch-bot").count();
        s.jobs
            .jobs_reqs
            .insert("req-data".into(), "data-bot".into());
        let msg = serde_json::json!({
            "type": "jobs", "req_id": "req-data",
            "jobs": [{
                "id": "d9", "bot": "data-bot", "name": "Data refresh", "kind": "agent",
                "cron": "0 7 * * *", "task": "refresh", "script": "", "secrets": [],
                "enabled": true, "next_run_ms": null, "last_status": null,
                "last_run_ms": null, "last_summary": null
            }]
        });
        assert!(handle_jobs(&mut s, &msg));
        assert_eq!(
            s.jobs.jobs.iter().filter(|j| j.bot == "launch-bot").count(),
            before_launch,
            "display wot rows survive a page-wot reply"
        );
        assert!(s.jobs.jobs.iter().any(|j| j.id == "d9"));
        // A second scoped reply for data-bot replaces only data-bot rows.
        s.jobs
            .jobs_reqs
            .insert("req-data2".into(), "data-bot".into());
        let empty = serde_json::json!({ "type": "jobs", "req_id": "req-data2", "jobs": [] });
        assert!(handle_jobs(&mut s, &empty));
        assert!(!s.jobs.jobs.iter().any(|j| j.bot == "data-bot"));
        assert_eq!(
            s.jobs.jobs.iter().filter(|j| j.bot == "launch-bot").count(),
            before_launch
        );
    }
}
