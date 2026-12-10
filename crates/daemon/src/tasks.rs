//! Background shell tasks (`bash` with `background: true`).
//!
//! The command runs detached from the turn that started it, with its output going to a log file
//! under `<data>/tasks/`. When it ends, the result is delivered to the conversation as a message
//! (queued if the wot is busy), so the wot can tell the user. Tasks live in memory: a daemon
//! restart stops them and forgets them.

use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::sync::watch;
use wot_core::memory;
use wot_core::tools::background::{Background, TaskView};
use wot_protocol::{SessionId, TurnOptions};

use crate::daemon::Daemon;

const MAX_RUNNING_PER_BOT: usize = 5;
const KEEP_FINISHED: usize = 40;
/// A task that runs longer than this is killed.
const MAX_RUNTIME: Duration = Duration::from_secs(12 * 3600);

pub(crate) struct Task {
    view: TaskView,
    bot: String,
    log: std::path::PathBuf,
    pub(crate) kill: watch::Sender<bool>,
}

fn new_id() -> String {
    let id = SessionId::new().0;
    format!("bg-{}", &id[id.len().saturating_sub(8)..])
}

fn tail(path: &std::path::Path, max: usize) -> String {
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(max as u64);
    let mut buf = Vec::new();
    if f.seek(SeekFrom::Start(start)).is_ok() {
        let _ = f.take(max as u64).read_to_end(&mut buf);
    }
    let s = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        format!("[... earlier output omitted ...]\n{s}")
    } else {
        s
    }
}

impl Daemon {
    fn set_task_status(&self, id: &str, status: &str) {
        let mut tasks = self.tasks.lock().expect("tasks poisoned");
        if let Some(t) = tasks.get_mut(id) {
            t.view.status = status.to_owned();
            t.view.finished_ms = Some(memory::now_ms());
        }
        // Forget the oldest finished tasks (and their logs).
        let mut done: Vec<_> = tasks
            .values()
            .filter(|t| t.view.finished_ms.is_some())
            .map(|t| (t.view.finished_ms, t.view.id.clone()))
            .collect();
        if done.len() > KEEP_FINISHED {
            done.sort();
            for (_, old) in done.iter().take(done.len() - KEEP_FINISHED) {
                if let Some(t) = tasks.remove(old) {
                    let _ = std::fs::remove_file(t.log);
                }
            }
        }
    }

    fn start_task(
        self: &Arc<Self>,
        bot: &str,
        session: &str,
        name: &str,
        command: &str,
        mut cmd: tokio::process::Command,
    ) -> Result<String, String> {
        {
            let tasks = self.tasks.lock().expect("tasks poisoned");
            let running = tasks
                .values()
                .filter(|t| t.bot == bot && t.view.finished_ms.is_none())
                .count();
            if running >= MAX_RUNNING_PER_BOT {
                return Err(format!(
                    "{running} background tasks are already running; wait for one or kill it"
                ));
            }
        }
        std::fs::create_dir_all(&self.tasks_dir).map_err(|e| format!("creating task dir: {e}"))?;
        let id = new_id();
        let log = self.tasks_dir.join(format!("{id}.log"));
        let out = std::fs::File::create(&log).map_err(|e| format!("creating task log: {e}"))?;
        let err = out.try_clone().map_err(|e| format!("task log: {e}"))?;
        cmd.stdout(out).stderr(err).kill_on_drop(true);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to start shell: {e}"))?;
        let pid = child.id();
        let (kill, mut killed) = watch::channel(false);
        let view = TaskView {
            id: id.clone(),
            name: name.chars().take(60).collect(),
            command: command.chars().take(200).collect(),
            status: "running".into(),
            started_ms: memory::now_ms(),
            finished_ms: None,
        };
        self.tasks.lock().expect("tasks poisoned").insert(
            id.clone(),
            Task {
                view: view.clone(),
                bot: bot.to_owned(),
                log: log.clone(),
                kill,
            },
        );

        let me = self.clone();
        let (bot, session) = (bot.to_owned(), session.to_owned());
        let shutdown = self.shutdown.clone();
        tokio::spawn(async move {
            let kill_group = || async {
                if let Some(pid) = pid {
                    let _ = tokio::process::Command::new("kill")
                        .args(["-KILL", "--", &format!("-{pid}")])
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .await;
                }
            };
            let (status, notify) = tokio::select! {
                r = child.wait() => match r {
                    Ok(s) => (
                        format!("exited {}", s.code().map_or_else(|| "by signal".to_owned(), |c| c.to_string())),
                        true,
                    ),
                    Err(e) => (format!("failed: {e}"), true),
                },
                _ = killed.changed() => { kill_group().await; let _ = child.start_kill(); ("killed".to_owned(), false) }
                _ = shutdown.cancelled() => { kill_group().await; let _ = child.start_kill(); ("killed".to_owned(), false) }
                _ = tokio::time::sleep(MAX_RUNTIME) => { kill_group().await; let _ = child.start_kill(); ("timed out".to_owned(), true) }
            };
            let _ = child.wait().await;
            me.set_task_status(&view.id, &status);
            if notify {
                let output = me.vault.scrub(&bot, &tail(&log, 4000));
                let text = format!(
                    "[Background task \"{}\" ({}) finished: {}]\n{}",
                    view.name,
                    view.id,
                    status,
                    if output.trim().is_empty() {
                        "(no output)".to_owned()
                    } else {
                        output
                    }
                );
                let _ = me.send_message(
                    SessionId(session),
                    text,
                    format!("task-{}", view.id),
                    TurnOptions::default(),
                );
            }
        });
        Ok(id)
    }
}

pub struct BgHandle(pub Weak<Daemon>);

impl Background for BgHandle {
    fn spawn(
        &self,
        bot: &str,
        session: &str,
        name: &str,
        command: &str,
        cmd: tokio::process::Command,
    ) -> Result<String, String> {
        let d = self.0.upgrade().ok_or("the daemon is shutting down")?;
        d.start_task(bot, session, name, command, cmd)
    }

    fn list(&self, bot: &str) -> Vec<TaskView> {
        let Some(d) = self.0.upgrade() else {
            return vec![];
        };
        let mut v: Vec<TaskView> = d
            .tasks
            .lock()
            .expect("tasks poisoned")
            .values()
            .filter(|t| t.bot == bot)
            .map(|t| t.view.clone())
            .collect();
        v.sort_by_key(|t| t.started_ms);
        v
    }

    fn output(&self, bot: &str, id: &str, max_bytes: usize) -> Option<(TaskView, String)> {
        let d = self.0.upgrade()?;
        let (view, log) = {
            let tasks = d.tasks.lock().expect("tasks poisoned");
            let t = tasks.get(id).filter(|t| t.bot == bot)?;
            (t.view.clone(), t.log.clone())
        };
        Some((view, d.vault.scrub(bot, &tail(&log, max_bytes))))
    }

    fn kill(&self, bot: &str, id: &str) -> bool {
        let Some(d) = self.0.upgrade() else {
            return false;
        };
        let tasks = d.tasks.lock().expect("tasks poisoned");
        match tasks.get(id) {
            Some(t) if t.bot == bot && t.view.finished_ms.is_none() => t.kill.send(true).is_ok(),
            _ => false,
        }
    }
}
