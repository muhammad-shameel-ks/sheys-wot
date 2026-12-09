//! `wot job`: recurring work a wot owns. Two kinds: `agent` (a sub-agent does a task) and `script`
//! (a shell script, no AI). Results are recorded on the job; they are not sent to the wot.

use std::io::IsTerminal;

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use wot_core::jobs::fmt_local;
use wot_protocol::{BotId, JobInfo, Op, RunInfo, RunStatus, ServerMessage};

use crate::{daemon_ctl, ui};

#[derive(Args)]
pub struct JobArgs {
    #[command(subcommand)]
    cmd: JobCmd,
}

#[derive(Subcommand)]
enum JobCmd {
    /// List jobs
    List {
        /// Only this wot's
        #[arg(short, long)]
        bot: Option<String>,
    },
    /// Add a job. With a task it is an agent job; with --script / --script-file it is a script job.
    Add {
        /// A short name, e.g. linkedin-post
        name: String,
        /// 5 fields: minute hour day-of-month month day-of-week, e.g. "0 9 * * 1-5"
        #[arg(long)]
        cron: String,
        /// The wot that owns the job
        #[arg(short, long, default_value = "default")]
        bot: String,
        /// Script job: the shell script to run (no AI)
        #[arg(long, conflicts_with = "script_file")]
        script: Option<String>,
        /// Script job: read the script from a file
        #[arg(long)]
        script_file: Option<std::path::PathBuf>,
        /// Script job: a vault secret to expose as an environment variable (repeatable)
        #[arg(long = "secret")]
        secrets: Vec<String>,
        /// Skip the confirmation for script jobs
        #[arg(short, long)]
        yes: bool,
        /// Agent job: what the sub-agent should do each time
        task: Vec<String>,
    },
    /// The recent runs of a job (what happened, what failed)
    Runs {
        /// Job id or name
        job: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
        /// Show full reports
        #[arg(short, long)]
        full: bool,
    },
    /// Pause a job
    Pause { id: String },
    /// Resume a paused job
    Resume { id: String },
    /// Run a job now (its timetable is unchanged)
    Run { id: String },
    /// Stop a running sub-agent
    Cancel { run: String },
    /// Delete a job
    Rm { id: String },
}

fn status(s: Option<RunStatus>) -> String {
    match s {
        None => "never run".into(),
        Some(s) => serde_json::to_value(s)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default(),
    }
}

fn show_jobs(list: &[JobInfo]) {
    if list.is_empty() {
        outln!("No jobs.");
    }
    for j in list {
        outln!(
            "{}  @{} {}  ({})  [{}]  {}",
            j.id,
            j.bot,
            ui::bold(&j.name),
            j.kind,
            j.cron,
            if j.enabled { "on" } else { "paused" }
        );
        outln!(
            "    next: {}   last: {}{}",
            j.next_run_ms.map_or("-".into(), fmt_local),
            status(j.last_status),
            match (&j.last_run_ms, &j.last_summary) {
                (Some(t), Some(r)) if !r.is_empty() => format!(" {} — {}", fmt_local(*t), r),
                (Some(t), _) => format!(" {}", fmt_local(*t)),
                _ => String::new(),
            }
        );
    }
}

fn show_runs(runs: &[RunInfo], full: bool) {
    if runs.is_empty() {
        outln!("No runs yet.");
    }
    for r in runs {
        outln!(
            "{}  {}  {}  {}",
            r.id,
            fmt_local(r.started_ms),
            status(Some(r.status)),
            r.session
                .as_ref()
                .map_or(String::new(), |s| format!("(session {s})"))
        );
        let text = r.report.trim();
        let text = if full {
            text.to_owned()
        } else {
            text.chars().take(240).collect()
        };
        if !text.is_empty() {
            for line in text.lines() {
                outln!("    {line}");
            }
        }
    }
}

pub async fn job(args: JobArgs) -> Result<()> {
    let mut client = daemon_ctl::connect_or_start().await?;
    let op = match args.cmd {
        JobCmd::List { bot } => Op::ListJobs {
            bot: bot.map(BotId),
        },
        JobCmd::Add {
            name,
            cron,
            bot,
            script,
            script_file,
            secrets,
            yes,
            task,
        } => {
            let script = match (script, script_file) {
                (Some(s), _) => Some(s),
                (None, Some(f)) => Some(std::fs::read_to_string(f)?),
                _ => None,
            };
            let (kind, task, script) = match script {
                Some(s) => {
                    if !yes && std::io::stdin().is_terminal() {
                        let _ = cliclack::log::warning(format!(
                            "This script runs on its own, with no AI and no further approval, \
                             every time \"{cron}\" matches:\n\n{s}"
                        ));
                        if !cliclack::confirm("Deploy this job?").interact()? {
                            bail!("not added");
                        }
                    }
                    ("script", String::new(), s)
                }
                None => {
                    if task.is_empty() {
                        bail!("give the task for the sub-agent, or --script / --script-file");
                    }
                    ("agent", task.join(" "), String::new())
                }
            };
            Op::CreateJob {
                bot: BotId(bot),
                name,
                kind: kind.into(),
                cron,
                task,
                script,
                secrets,
            }
        }
        JobCmd::Runs { job, bot, full } => {
            // Accept a name as well as an id.
            let ServerMessage::Jobs { jobs, .. } =
                client.request(Op::ListJobs { bot: None }).await?
            else {
                bail!("unexpected reply from the daemon");
            };
            let Some(found) = jobs
                .iter()
                .find(|j| j.id == job || (j.name == job && j.bot == bot))
            else {
                bail!("no such job");
            };
            let ServerMessage::Runs { runs, .. } = client
                .request(Op::ListRuns {
                    job: Some(found.id.clone()),
                    bot: None,
                    limit: Some(30),
                })
                .await?
            else {
                bail!("unexpected reply from the daemon");
            };
            show_runs(&runs, full);
            return Ok(());
        }
        JobCmd::Pause { id } => Op::SetJob { id, enabled: false },
        JobCmd::Resume { id } => Op::SetJob { id, enabled: true },
        JobCmd::Run { id } => Op::RunJob { id },
        JobCmd::Cancel { run } => {
            client.request(Op::CancelRun { id: run }).await?;
            outln!("Cancelled.");
            return Ok(());
        }
        JobCmd::Rm { id } => Op::DeleteJob { id },
    };
    let ServerMessage::Jobs { jobs, .. } = client.request(op).await? else {
        bail!("unexpected reply from the daemon");
    };
    show_jobs(&jobs);
    Ok(())
}
