//! Finding, starting, inspecting and stopping `wotd`.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use wot_client::{Client, ClientError};
use wot_core::paths;
use wot_protocol::{Op, ServerMessage};

use crate::ui;

#[derive(Args)]
pub struct DaemonArgs {
    #[command(subcommand)]
    cmd: DaemonCmd,
}

#[derive(Subcommand)]
enum DaemonCmd {
    /// Show whether the daemon is running
    Status,
    /// Start the daemon in the background
    Start,
    /// Stop the daemon (running turns are cancelled)
    Stop,
    /// Stop, then start (use after upgrading)
    Restart,
}

pub async fn daemon(args: DaemonArgs) -> Result<()> {
    match args.cmd {
        DaemonCmd::Status => status().await,
        DaemonCmd::Start => {
            if is_running().await {
                outln!("already running");
                return Ok(());
            }
            start().await?;
            outln!("{} started", ui::green("●"));
            Ok(())
        }
        DaemonCmd::Stop => {
            if stop().await? {
                outln!("stopped");
            } else {
                outln!("not running");
            }
            Ok(())
        }
        DaemonCmd::Restart => {
            stop().await?;
            start().await?;
            outln!("{} restarted", ui::green("●"));
            Ok(())
        }
    }
}

async fn is_running() -> bool {
    wot_client::is_listening(&paths::socket_path()).await
}

/// A connected client, starting the daemon first if nothing is listening.
pub async fn connect_or_start() -> Result<Client> {
    let socket = paths::socket_path();
    match Client::connect(&socket, "wot").await {
        Ok(c) => return Ok(c),
        // Nothing listening (or a stale socket file): start one below.
        Err(ClientError::Io(_)) => {}
        Err(e) => return Err(e).context("talking to the daemon (try `wot daemon restart`)"),
    }
    start().await?;
    Client::connect(&socket, "wot")
        .await
        .context("connecting to the daemon after starting it")
}

const WOTD: &str = if cfg!(windows) { "wotd.exe" } else { "wotd" };

/// `wotd` next to this executable, else on `PATH`.
fn find_wotd() -> Result<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let candidate = dir.join(WOTD);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(WOTD);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    bail!(
        "can't find the `wotd` binary next to `wot` or on PATH; install it with:\n  \
         cargo install --path crates/daemon --locked"
    )
}

/// Make the child survive this terminal closing.
#[cfg(unix)]
fn detach(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

#[cfg(windows)]
fn detach(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    // CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW. Not DETACHED_PROCESS: with no console at all,
    // every command the daemon runs (bash, git, agent CLIs) would open a window of its own.
    cmd.creation_flags(0x0000_0200 | 0x0800_0000);
}

/// Spawn `wotd` detached, logging to the data directory, and wait until it accepts connections.
async fn start() -> Result<()> {
    let wotd = find_wotd()?;
    let log_path = paths::log_path();
    if let Some(dir) = log_path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("opening {}", log_path.display()))?;
    let log_err = log.try_clone()?;

    let mut cmd = Command::new(&wotd);
    cmd.stdin(Stdio::null()).stdout(log).stderr(log_err);
    detach(&mut cmd);
    cmd.spawn()
        .with_context(|| format!("starting {}", wotd.display()))?;

    for _ in 0..100 {
        if is_running().await {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bail!(
        "the daemon did not come up within 5s; see {}",
        log_path.display()
    )
}

fn read_pid() -> Option<u32> {
    std::fs::read_to_string(paths::pid_path())
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Is `pid` really a `wotd`? Guards against killing an unrelated process via a stale pid file.
#[cfg(unix)]
fn is_wotd(pid: u32) -> bool {
    Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("wotd"))
        .unwrap_or(false)
}

#[cfg(windows)]
fn is_wotd(pid: u32) -> bool {
    Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .to_lowercase()
                .contains("wotd.exe")
        })
        .unwrap_or(false)
}

/// Ask the daemon process to exit. Unix: SIGTERM (graceful). Windows: a console-less daemon has
/// no signal to receive, so it is ended outright; interrupted turns are repaired on next start.
fn terminate(pid: u32) -> bool {
    #[cfg(unix)]
    let status = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status();
    #[cfg(windows)]
    let status = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .stdout(Stdio::null())
        .status();
    status.map(|s| s.success()).unwrap_or(false)
}

/// `Ok(true)` if a daemon was stopped, `Ok(false)` if none was running.
async fn stop() -> Result<bool> {
    if !is_running().await {
        // Tidy up after a crash.
        let _ = std::fs::remove_file(paths::socket_path());
        let _ = std::fs::remove_file(paths::pid_path());
        return Ok(false);
    }
    let Some(pid) = read_pid() else {
        bail!(
            "a daemon is running but {} is missing; stop it manually",
            paths::pid_path().display()
        );
    };
    if !is_wotd(pid) {
        bail!("pid {pid} from the pid file is not a wotd process; refusing to signal it");
    }
    if !terminate(pid) {
        bail!("could not stop pid {pid}");
    }
    for _ in 0..100 {
        if !is_running().await {
            return Ok(true);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bail!("the daemon did not stop within 5s (pid {pid})")
}

async fn status() -> Result<()> {
    let socket = paths::socket_path();
    match Client::connect(&socket, "wot").await {
        Ok(mut c) => {
            let sessions = match c.request(Op::ListSessions).await {
                Ok(ServerMessage::Sessions { sessions, .. }) => sessions.len().to_string(),
                _ => "?".into(),
            };
            let pid = read_pid()
                .map(|p| p.to_string())
                .unwrap_or_else(|| "?".into());
            outln!(
                "{} running  {}",
                ui::green("●"),
                ui::dim(&format!("v{} · pid {pid}", c.server_version()))
            );
            outln!("{}  {}", ui::dim("socket  "), socket.display());
            outln!("{}  {}", ui::dim("sessions"), sessions);
            outln!("{}  {}", ui::dim("log     "), paths::log_path().display());
            Ok(())
        }
        Err(ClientError::Io(_)) => {
            outln!("{} not running", ui::dim("○"));
            outln!("{}  {}", ui::dim("socket"), socket.display());
            bail!("the daemon is not running (it starts automatically with `wot run`)")
        }
        Err(e) => Err(e).context("talking to the daemon"),
    }
}
