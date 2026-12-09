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
use std::collections::HashSet;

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
    pub started_ms: i64,
    pub finished_ms: Option<i64>,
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
    pub seeded: bool,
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
            seeded: false,
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

/// The wot new jobs are created for: the currently displayed wot.
fn owner_bot(s: &State) -> String {
    let b = s.display_bot();
    if b.trim().is_empty() {
        s.default_bot()
    } else {
        b
    }
}

fn refresh(s: &mut State) {
    if !s.connected {
        return;
    }
    let _ = send_op(s, serde_json::json!({ "type": "list_jobs", "bot": null }));
    let _ = send_op(
        s,
        serde_json::json!({ "type": "list_runs", "job": null, "bot": null, "limit": 30 }),
    );
}

fn seed_demo(j: &mut JobsState) {
    j.seeded = true;
    let now = now_ms();
    let jobs_json = serde_json::json!([
        {
            "id": "j1", "bot": "default", "name": "Daily briefing", "kind": "agent",
            "cron": "0 9 * * *", "task": "Summarize overnight mail and post the briefing",
            "script": "", "secrets": [], "enabled": true,
            "next_run_ms": now + 86_400_000, "last_status": "succeeded",
            "last_run_ms": now - 86_400_000, "last_summary": "Posted to #daily"
        },
        {
            "id": "j2", "bot": "default", "name": "Disk cleanup", "kind": "script",
            "cron": "0 3 * * 0", "task": "",
            "script": "df -h; find /tmp -mtime +30 -delete", "secrets": [],
            "enabled": false, "next_run_ms": null, "last_status": null,
            "last_run_ms": null, "last_summary": null
        }
    ]);
    j.jobs = jobs_json
        .as_array()
        .map(|a| a.iter().map(parse_job).collect())
        .unwrap_or_default();
    let runs_json = serde_json::json!([
        {
            "id": "r1", "bot": "default", "kind": "job", "job_id": "j1",
            "name": "Daily briefing", "task": "Summarize overnight mail…",
            "status": "running", "report": "", "session": "run-session-1",
            "parent_session": null, "started_ms": now, "finished_ms": null
        },
        {
            "id": "r2", "bot": "default", "kind": "job", "job_id": "j2",
            "name": "Disk cleanup", "task": "df -h; find /tmp -mtime +30 -delete",
            "status": "succeeded", "report": "exit 0\n/tmp cleaned 1.2G",
            "session": null, "parent_session": null,
            "started_ms": now - 86_400_000, "finished_ms": now - 86_400_000 + 60_000
        }
    ]);
    j.runs = runs_json
        .as_array()
        .map(|a| a.iter().map(parse_run).collect())
        .unwrap_or_default();
    j.armed_delete.clear();
    j.expanded.clear();
}

pub fn on_open(s: &mut State) {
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
        started_ms: get(v, "started_ms").as_i64().unwrap_or(0),
        finished_ms: get(v, "finished_ms").as_i64(),
    }
}

pub fn handle_jobs(s: &mut State, msg: &Value) -> bool {
    if get_str(msg, "type") != "jobs" {
        return false;
    }
    s.jobs.jobs = get(msg, "jobs")
        .as_array()
        .map(|a| a.iter().map(parse_job).collect())
        .unwrap_or_default();
    let ids: HashSet<String> = s.jobs.jobs.iter().map(|j| j.id.clone()).collect();
    s.jobs.armed_delete.retain(|id| ids.contains(id));
    true
}

pub fn handle_runs(s: &mut State, msg: &Value) -> bool {
    if get_str(msg, "type") != "runs" {
        return false;
    }
    s.jobs.runs = get(msg, "runs")
        .as_array()
        .map(|a| a.iter().map(parse_run).collect())
        .unwrap_or_default();
    let ids: HashSet<String> = s.jobs.runs.iter().map(|r| r.id.clone()).collect();
    s.jobs.expanded.retain(|id| ids.contains(id));
    true
}

fn submit_create(s: &mut State) {
    let bot = owner_bot(s);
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
        let _ = send_op(
            s,
            serde_json::json!({
                "type": "create_job", "bot": bot, "name": name, "kind": kind,
                "cron": cron, "task": task, "script": script, "secrets": secrets
            }),
        );
    } else {
        s.jobs.jobs.push(JobRow {
            id: format!("job-{}", now_ms()),
            bot,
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
    s.jobs.form_name.clear();
    s.jobs.form_cron.clear();
    s.jobs.form_body.clear();
    s.jobs.form_secrets.clear();
    s.jobs.status.clear();
    if s.connected {
        refresh(s);
    }
}

/// Epoch milliseconds -> `"YYYY-MM-DD HH:MM"` (UTC), via a civil-from-days
/// conversion (Howard Hinnant's algorithm) on the day count.
fn fmt_ms(ms: i64) -> String {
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
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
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
        "running" => ("#14b8a633", "#3ee6d2"),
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
        .radius(10.0)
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
        .radius(9.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .child(text(label).font(body(11.0, 600.0)).color(c(TEXT2)))
}

fn job_card(s: &State, job: &JobRow, idx: usize) -> El {
    let armed = s.jobs.armed_delete.contains(&job.id);
    let mut card = col()
        .key(format!("job/{}", job.id))
        .w_full()
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(16.0)
        .py(14.0)
        .gap(8.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay((idx.min(8) as f32) * 0.04);

    card = card.child(
        row()
            .key(format!("job-head/{}", job.id))
            .w_full()
            .gap(10.0)
            .center_y()
            .child(
                text(job.name.clone())
                    .key(format!("job-name/{}", job.id))
                    .font(body(15.0, 600.0))
                    .color(c(TEXT))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(kind_pill(&job.kind, format!("job-kind-pill/{}", job.id)))
            .child(
                el().key(format!("job-enabled-dot/{}", job.id))
                    .label(if job.enabled { "Enabled" } else { "Paused" })
                    .size(8.0, 8.0)
                    .radius(4.0)
                    .fill(if job.enabled {
                        c(GREEN_OK)
                    } else {
                        c("#3a3a3a")
                    }),
            )
            .child(
                text(if job.enabled { "On" } else { "Paused" }.to_string())
                    .font(body(11.5, 400.0))
                    .color(c(TEXT3)),
            ),
    );

    card = card.child(
        row()
            .key(format!("job-meta/{}", job.id))
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(format!("@{}", job.bot))
                    .font(body(12.5, 500.0))
                    .color(c(MENTION))
                    .shrink(),
            )
            .child(
                text(job.cron.clone())
                    .font(body(12.5, 400.0).mono())
                    .color(c(TEXT2))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            ),
    );

    let snippet = if job.kind == "script" && !job.script.trim().is_empty() {
        job.script.clone()
    } else {
        job.task.clone()
    };
    if !snippet.trim().is_empty() {
        let snippet_font = if job.kind == "script" {
            body(12.5, 400.0).mono()
        } else {
            body(13.0, 400.0)
        };
        card = card.child(
            text(snippet)
                .key(format!("job-snippet/{}", job.id))
                .font(snippet_font)
                .color(c(TEXT2))
                .w_full()
                .max_lines(2),
        );
    }

    if !job.secrets.is_empty() {
        card = card.child(
            text(format!("Secrets: {}", job.secrets.join(", ")))
                .key(format!("job-secrets/{}", job.id))
                .font(body(11.5, 400.0).mono())
                .color(c(MUTED))
                .w_full()
                .max_lines(1),
        );
    }

    if let Some(status) = &job.last_status {
        let mut srow = row()
            .key(format!("job-last/{}", job.id))
            .w_full()
            .gap(8.0)
            .center_y()
            .child(status_pill(status, &format!("job/{}", job.id)));
        if let Some(summary) = &job.last_summary {
            if !summary.trim().is_empty() {
                srow = srow.child(
                    text(summary.clone())
                        .key(format!("job-last-summary/{}", job.id))
                        .font(body(12.5, 400.0))
                        .color(c(TEXT2))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .max_lines(2),
                );
            }
        }
        card = card.child(srow);
    } else if let Some(summary) = &job.last_summary {
        if !summary.trim().is_empty() {
            card = card.child(
                text(summary.clone())
                    .key(format!("job-last-summary/{}", job.id))
                    .font(body(12.5, 400.0))
                    .color(c(TEXT2))
                    .w_full()
                    .max_lines(2),
            );
        }
    }

    let mut times = match job.next_run_ms {
        Some(ms) => format!("Next run {}", fmt_ms(ms)),
        None => "No next run scheduled".to_string(),
    };
    if let Some(ms) = job.last_run_ms {
        times.push_str(&format!(" · Last run {}", fmt_ms(ms)));
    }
    card = card.child(
        text(times)
            .key(format!("job-times/{}", job.id))
            .font(body(11.5, 400.0).mono())
            .color(c(TEXT3))
            .w_full()
            .truncate(),
    );

    let pid = job.id.clone();
    let pnext = !job.enabled;
    let rid = job.id.clone();
    let rname = job.name.clone();
    let rbot = job.bot.clone();
    let rtask = if job.kind == "script" {
        job.script.clone()
    } else {
        job.task.clone()
    };
    let did = job.id.clone();
    let toggle_label = if job.enabled { "Pause" } else { "Resume" };
    let delete_label = if armed { "Confirm delete" } else { "Delete" };
    card = card.child(
        row()
            .key(format!("job-actions/{}", job.id))
            .w_full()
            .gap(8.0)
            .center_y()
            .mt(2.0)
            .child(mini_pill(
                &format!("job-toggle/{}", job.id),
                toggle_label,
                false,
                move |st: &mut State| {
                    if !st.connected {
                        if let Some(j) = st.jobs.jobs.iter_mut().find(|x| x.id == pid) {
                            j.enabled = pnext;
                        }
                    } else {
                        let _ = send_op(
                            st,
                            serde_json::json!({ "type": "set_job", "id": pid, "enabled": pnext }),
                        );
                        refresh(st);
                    }
                },
            ))
            .child(mini_pill(
                &format!("job-run-now/{}", job.id),
                "Run now",
                false,
                move |st: &mut State| {
                    if !st.connected {
                        st.jobs.runs.insert(
                            0,
                            RunRow {
                                id: format!("run-{}", now_ms()),
                                bot: rbot.clone(),
                                kind: "job".to_string(),
                                job_id: Some(rid.clone()),
                                name: rname.clone(),
                                task: rtask.clone(),
                                status: "running".to_string(),
                                report: String::new(),
                                session: None,
                                started_ms: now_ms(),
                                finished_ms: None,
                            },
                        );
                        if let Some(j) = st.jobs.jobs.iter_mut().find(|x| x.id == rid) {
                            j.last_status = Some("running".to_string());
                        }
                    } else {
                        let _ = send_op(st, serde_json::json!({ "type": "run_job", "id": rid }));
                        refresh(st);
                    }
                },
            ))
            .child(mini_pill(
                &format!("job-delete/{}", job.id),
                delete_label,
                false,
                move |st: &mut State| {
                    if !st.jobs.armed_delete.contains(&did) {
                        st.jobs.armed_delete.insert(did.clone());
                        return;
                    }
                    st.jobs.armed_delete.remove(&did);
                    if !st.connected {
                        st.jobs.jobs.retain(|x| x.id != did.as_str());
                    } else {
                        let _ = send_op(
                            st,
                            serde_json::json!({ "type": "delete_job", "id": did.clone() }),
                        );
                        refresh(st);
                    }
                },
            )),
    );
    card
}

fn run_row(s: &State, run: &RunRow, idx: usize) -> El {
    let expanded = s.jobs.expanded.contains(&run.id);
    let mut card = col()
        .key(format!("run/{}", run.id))
        .w_full()
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(16.0)
        .py(14.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay((idx.min(8) as f32) * 0.04);

    let kind_label = if run.kind.trim().is_empty() {
        "Run".to_string()
    } else {
        prettify(&run.kind)
    };
    let toggle_id = run.id.clone();
    let header = row()
        .key(format!("run-toggle/{}", run.id))
        .role("button")
        .label(if expanded {
            "Collapse report"
        } else {
            "Expand report"
        })
        .w_full()
        .gap(10.0)
        .center_y()
        .on_press(move |st: &mut State| {
            if !st.jobs.expanded.remove(&toggle_id) {
                st.jobs.expanded.insert(toggle_id.clone());
            }
        })
        .child(status_pill(&run.status, &format!("run/{}", run.id)))
        .child(
            col()
                .key(format!("run-head-text/{}", run.id))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(run.name.clone())
                        .key(format!("run-name/{}", run.id))
                        .font(body(14.5, 600.0))
                        .color(c(TEXT))
                        .w_full()
                        .truncate(),
                )
                .child(
                    text(format!(
                        "@{} · {} · {}",
                        run.bot,
                        kind_label,
                        fmt_ms(run.started_ms)
                    ))
                    .key(format!("run-meta/{}", run.id))
                    .font(body(11.5, 400.0))
                    .color(c(TEXT3))
                    .w_full()
                    .truncate(),
                ),
        )
        .child(
            text(if expanded { "\u{2304}" } else { "\u{2303}" }.to_string())
                .font(body(13.0, 400.0))
                .color(c(MUTED)),
        );
    card = card.child(header);

    if expanded {
        if let Some(job_id) = &run.job_id {
            card = card.child(
                text(format!("Job {job_id}"))
                    .key(format!("run-job/{}", run.id))
                    .mt(10.0)
                    .font(body(11.5, 400.0))
                    .color(c(MUTED)),
            );
        }
        if !run.task.trim().is_empty() {
            card = card.child(
                text(format!("Task: {}", run.task))
                    .key(format!("run-task/{}", run.id))
                    .mt(10.0)
                    .font(body(12.5, 400.0))
                    .color(c(TEXT3))
                    .w_full(),
            );
        }
        let report = if run.report.trim().is_empty() {
            "No report yet".to_string()
        } else {
            run.report.clone()
        };
        card = card.child(
            text(report)
                .key(format!("run-report/{}", run.id))
                .mt(6.0)
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .w_full(),
        );
        if let Some(ms) = run.finished_ms {
            card = card.child(
                text(format!("Finished {}", fmt_ms(ms)))
                    .key(format!("run-finished/{}", run.id))
                    .mt(6.0)
                    .font(body(11.5, 400.0))
                    .color(c(MUTED)),
            );
        }
    }

    let has_session = run.session.as_ref().is_some_and(|x| !x.is_empty());
    if has_session || run.status == "running" {
        let mut brow = row()
            .key(format!("run-actions/{}", run.id))
            .w_full()
            .gap(8.0)
            .center_y()
            .mt(12.0);
        if let Some(session) = &run.session {
            if !session.is_empty() {
                let sess = session.clone();
                brow = brow.child(mini_pill(
                    &format!("run-open/{}", run.id),
                    "Open transcript",
                    false,
                    move |st: &mut State| {
                        crate::open_session_by_id(st, &sess);
                    },
                ));
            }
        }
        if run.status == "running" {
            let cid = run.id.clone();
            brow = brow.child(mini_pill(
                &format!("run-cancel/{}", run.id),
                "Cancel",
                false,
                move |st: &mut State| {
                    if !st.connected {
                        if let Some(r) = st.jobs.runs.iter_mut().find(|x| x.id == cid) {
                            r.status = "cancelled".to_string();
                            r.finished_ms = Some(now_ms());
                        }
                    } else {
                        let _ = send_op(st, serde_json::json!({ "type": "cancel_run", "id": cid }));
                        refresh(st);
                    }
                },
            ));
        }
        card = card.child(brow);
    }
    card
}

pub fn view(s: &State) -> El {
    let j = &s.jobs;
    let bot = owner_bot(s);
    let is_script = j.form_kind == "script";
    let body_label = if is_script { "Script" } else { "Task" };
    let body_placeholder = if is_script {
        "df -h; find /tmp -mtime +30 -delete"
    } else {
        "What should the sub-agent do each run?"
    };

    let mut page = col()
        .key("jobs-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(14.0)
        .child(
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
            .shrink()
            .min_w(0.0),
        );

    // ---- create-job card
    let mut card = col()
        .key("job-create-card")
        .w_full()
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(18.0)
        .py(16.0)
        .motion(motion::MORPH)
        .transition(enter_card())
        .enter_in_instant()
        .child(
            text("Create job".to_string())
                .key("job-create-title")
                .font(body(16.0, 600.0))
                .color(c(TEXT)),
        )
        .child(
            text(format!("for @{bot}"))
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
                            },
                        ))
                        .child(mini_pill(
                            "job-kind-script",
                            "Script",
                            is_script,
                            |st: &mut State| {
                                st.jobs.form_kind = "script".to_string();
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
                        .mt(6.0)
                        .w_full()
                        .h(40.0)
                        .px(12.0)
                        .radius(10.0)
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
                        .mt(6.0)
                        .w_full()
                        .h(40.0)
                        .px(12.0)
                        .radius(10.0)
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
                        .mt(6.0)
                        .w_full()
                        .h(90.0)
                        .px(12.0)
                        .py(10.0)
                        .radius(10.0)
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
                        .mt(6.0)
                        .w_full()
                        .h(40.0)
                        .px(12.0)
                        .radius(10.0)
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

    card = card.child(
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
    );
    page = page.child(card);

    // ---- jobs list
    page = page.child(
        text(format!("Jobs ({})", j.jobs.len()))
            .key("jobs-head")
            .font(body(16.0, 600.0))
            .color(c(TEXT)),
    );
    if j.jobs.is_empty() {
        page = page.child(
            text("No jobs yet. Create one above and it will run on its cron schedule.".to_string())
                .key("jobs-empty")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    } else {
        for (i, job) in j.jobs.iter().enumerate() {
            page = page.child(job_card(s, job, i));
        }
    }

    // ---- runs list (newest first, as delivered)
    page = page.child(
        text(format!("Runs ({})", j.runs.len()))
            .key("runs-head")
            .font(body(16.0, 600.0))
            .color(c(TEXT)),
    );
    if j.runs.is_empty() {
        page = page.child(
            text("No runs yet. When a job runs, its report will appear here.".to_string())
                .key("runs-empty")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    } else {
        for (i, run) in j.runs.iter().enumerate() {
            page = page.child(run_row(s, run, i));
        }
    }

    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_ms_known_values() {
        assert_eq!(fmt_ms(0), "1970-01-01 00:00");
        assert_eq!(fmt_ms(1_700_000_000_000), "2023-11-14 22:13");
        assert_eq!(fmt_ms(86_400_000), "1970-01-02 00:00");
        assert_eq!(fmt_ms(1_700_000_000_000 + 60_000), "2023-11-14 22:14");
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
                "report": "exit 1\nboom", "session": null, "parent_session": null,
                "started_ms": 1_700_000_000_000_i64, "finished_ms": null
            }]
        });
        assert!(handle_runs(&mut s, &msg));
        assert_eq!(s.jobs.runs.len(), 1);
        let run = &s.jobs.runs[0];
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
}
