//! Shells in workspaces: the daemon owns the PTY and the screen, clients draw frames.

mod process;
mod screen;

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::Duration;

use portable_pty::{Child, ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use screen::{ScreenState, Snapshot};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep, sleep_until};
use wot_protocol::{ErrorCode, Op, ReqId, ServerMessage, TerminalInfo, WorkTarget};

use super::runtime;
use crate::Daemon;
use crate::daemon::OpError;

const MAX_TERMINALS: usize = 16;
const SCROLLBACK_LINES: usize = 2_000;
const MIN_COLS: u16 = 2;
const MAX_COLS: u16 = 500;
const MIN_ROWS: u16 = 1;
const MAX_ROWS: u16 = 300;
const MAX_INPUT_BYTES: usize = 64 * 1024;
const MAX_INPUT_B64: usize = MAX_INPUT_BYTES.div_ceil(3) * 4;
/// ~60 frames a second.
const FRAME_INTERVAL: Duration = Duration::from_millis(17);
/// How long a watcher waits before re-checking a backed-up connection.
const BACKPRESSURE_WAIT: Duration = Duration::from_millis(25);
const HANGUP_WAIT: Duration = Duration::from_millis(400);
const KILL_WAIT: Duration = Duration::from_secs(2);
const NO_EXIT: i32 = i32::MIN;

/// Daemon-wide terminal state: the live shells by id, their numbers and the shutdown watcher.
#[derive(Default)]
pub(crate) struct Terminals {
    state: Mutex<TerminalMap>,
}

#[derive(Default)]
struct TerminalMap {
    next: u64,
    map: HashMap<String, Arc<Terminal>>,
    shutdown_watch: bool,
}

impl Drop for Terminals {
    fn drop(&mut self) {
        let terminals: Vec<Arc<Terminal>> = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.map.drain().map(|(_, t)| t).collect()
        };
        for term in &terminals {
            term.mark_closed();
        }
        // Synchronous fallback for a daemon dropped without `shutdown`.
        for term in &terminals {
            term.terminate_blocking();
        }
    }
}

struct Terminal {
    id: String,
    ordinal: u64,
    target: WorkTarget,
    title: String,
    screen: Mutex<ScreenState>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Option<u32>,
    /// The PTY slave device (`/dev/ttys003`, `/dev/pts/0`), used to find every process group
    /// attached to this terminal when it is closed.
    #[cfg(unix)]
    tty: Option<String>,
    exit_code: AtomicI32,
    closed: AtomicBool,
    changed: watch::Sender<u64>,
    /// Bumped by every resize so watchers send all rows even if the size did not change.
    full_seq: AtomicU64,
    ended: Mutex<bool>,
    ended_cv: Condvar,
}

/// Terminals one connection watches.
#[derive(Default)]
pub struct Watching {
    watchers: HashMap<String, WatchHandle>,
}

struct WatchHandle {
    task: JoinHandle<()>,
    signal: Arc<WatchSignal>,
}

/// Per-connection overrides for a watcher: its scroll position and a forced full frame.
#[derive(Default)]
struct WatchSignal {
    scroll: AtomicU32,
    force_full: AtomicBool,
    notify: Notify,
}

impl Drop for Watching {
    fn drop(&mut self) {
        for (_, handle) in self.watchers.drain() {
            handle.task.abort();
        }
    }
}

impl Terminal {
    fn info(&self) -> TerminalInfo {
        let (cols, rows) = {
            let screen = self.screen.lock().unwrap_or_else(|e| e.into_inner());
            (screen.cols(), screen.rows())
        };
        let code = self.exit_code.load(Ordering::Acquire);
        TerminalInfo {
            id: self.id.clone(),
            target: self.target.clone(),
            title: self.title.clone(),
            cols,
            rows,
            exit_code: (code != NO_EXIT).then_some(code),
        }
    }

    fn snapshot(&self, scroll: u32) -> Snapshot {
        self.screen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot(scroll)
    }

    /// Wakes every watcher: new output, a resize or the terminal closing.
    fn bump(&self) {
        self.changed
            .send_modify(|version| *version = version.wrapping_add(1));
    }

    fn mark_closed(&self) {
        self.closed.store(true, Ordering::Release);
        self.bump();
    }

    fn resize(&self, cols: u16, rows: u16) {
        {
            let mut screen = self.screen.lock().unwrap_or_else(|e| e.into_inner());
            screen.resize(cols, rows);
        }
        if let Some(master) = self
            .master
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        self.full_seq.fetch_add(1, Ordering::AcqRel);
        self.bump();
    }

    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        let mut writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let Some(writer) = writer.as_mut() else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "terminal closed",
            ));
        };
        writer.write_all(bytes)?;
        writer.flush()
    }

    fn has_ended(&self) -> bool {
        self.exit_code.load(Ordering::Acquire) != NO_EXIT
    }

    fn finish(&self, code: i32, daemon: &Weak<Daemon>) {
        let first = self
            .exit_code
            .compare_exchange(NO_EXIT, code, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        *self.ended.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.ended_cv.notify_all();
        if first
            && !self.closed.load(Ordering::Acquire)
            && let Some(daemon) = daemon.upgrade()
        {
            work_changed(&daemon);
        }
    }

    fn wait_ended(&self, timeout: Duration) -> bool {
        let guard = self.ended.lock().unwrap_or_else(|e| e.into_inner());
        let (guard, _) = self
            .ended_cv
            .wait_timeout_while(guard, timeout, |done| !*done)
            .unwrap_or_else(|e| e.into_inner());
        *guard
    }
}

fn not_found() -> OpError {
    OpError::new(ErrorCode::NotFound, "no such terminal")
}

fn internal(message: impl Into<String>) -> OpError {
    OpError::new(ErrorCode::Internal, message)
}

fn clamp_size(cols: u16, rows: u16) -> (u16, u16) {
    (
        cols.clamp(MIN_COLS, MAX_COLS),
        rows.clamp(MIN_ROWS, MAX_ROWS),
    )
}

fn terminal(daemon: &Daemon, id: &str) -> Result<Arc<Terminal>, OpError> {
    let found = daemon
        .terminals
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .map
        .get(id)
        .cloned();
    match found {
        Some(term) if !term.closed.load(Ordering::Acquire) => Ok(term),
        _ => Err(not_found()),
    }
}

/// Where a terminal starts: `runtime::directory`, or the test seam's directory.
fn directory(daemon: &Daemon, target: &WorkTarget) -> Result<PathBuf, OpError> {
    if let Some(root) = TEST_DIRECTORY_ROOT.get() {
        let name = match target {
            WorkTarget::Workspace { id } => format!("ws-{id}"),
            WorkTarget::Session { id } => format!("session-{}", id.0),
        };
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let dir = root.join(safe);
        std::fs::create_dir_all(&dir)
            .map_err(|e| internal(format!("could not create terminal directory: {e}")))?;
        return Ok(dir);
    }
    runtime::directory(daemon, target)
}

static TEST_DIRECTORY_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Test seam: make every target open in `<root>/ws-<id>` (or `session-<id>`) instead of going
/// through `runtime::directory`, which needs projects and workspaces that terminal tests do not
/// build. Only the first call has an effect.
#[doc(hidden)]
pub fn set_test_directory_root(root: PathBuf) {
    let _ = TEST_DIRECTORY_ROOT.set(root);
}

/// The environment a login shell gets: the daemon's normal environment minus wot's own
/// variables and provider keys, plus the terminal settings programs expect.
fn shell_command(dir: &Path) -> CommandBuilder {
    let mut cmd = CommandBuilder::new_default_prog();
    cmd.cwd(dir);
    let stripped: Vec<_> = std::env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| strip_env(key))
        .collect();
    for key in stripped {
        cmd.env_remove(key);
    }
    // Also cover names that are not in the daemon's environment yet.
    for key in [
        "OPENCODE_API_KEY",
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
        "CLAUDE_CODE_OAUTH_TOKEN",
    ] {
        cmd.env_remove(key);
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd
}

fn strip_env(key: &OsStr) -> bool {
    let Some(key) = key.to_str() else {
        return false;
    };
    let upper = key.to_ascii_uppercase();
    upper.starts_with("WOT_") || upper.ends_with("_API_KEY") || upper == "CLAUDE_CODE_OAUTH_TOKEN"
}

/// Hook for the runtime's `WorkChanged` push (to connections with `CAP_WORK`). The runtime
/// builder implements this one function; terminals call it when opened, closed and on exit.
fn work_changed(_daemon: &Daemon) {
    // WORK_CHANGED_HOOK: runtime builder puts the WorkChanged broadcast here.
}

fn ensure_shutdown_watch(daemon: &Arc<Daemon>) {
    let spawn = {
        let mut state = daemon
            .terminals
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.shutdown_watch {
            false
        } else {
            state.shutdown_watch = true;
            true
        }
    };
    if spawn {
        let token = daemon.shutdown_token();
        let weak = Arc::downgrade(daemon);
        tokio::spawn(async move {
            token.cancelled().await;
            if let Some(daemon) = weak.upgrade() {
                shutdown_all(&daemon).await;
            }
        });
    }
}

async fn open_terminal(
    daemon: &Arc<Daemon>,
    target: WorkTarget,
    cols: u16,
    rows: u16,
) -> Result<TerminalInfo, OpError> {
    let (cols, rows) = clamp_size(cols, rows);
    let dir = directory(daemon, &target)?;
    let mut state = daemon
        .terminals
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if state.map.len() >= MAX_TERMINALS {
        return Err(OpError::new(
            ErrorCode::Busy,
            format!("too many terminals (at most {MAX_TERMINALS})"),
        ));
    }
    let ordinal = state.next + 1;
    let id = format!("t{ordinal}");
    let title = format!("Terminal {ordinal}");
    let pty = native_pty_system();
    let pair = pty
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| internal(format!("could not open a terminal: {e}")))?;
    let cmd = shell_command(&dir);
    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| internal(format!("could not start the shell: {e}")))?;
    // The parent must not hold the slave open, or the master never sees EOF when the shell ends.
    drop(pair.slave);
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| internal(format!("could not read the terminal: {e}")))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| internal(format!("could not write the terminal: {e}")))?;
    let pid = child.process_id();
    let killer = child.clone_killer();
    #[cfg(unix)]
    let tty = pair
        .master
        .tty_name()
        .map(|path| path.to_string_lossy().into_owned());
    let term = Arc::new(Terminal {
        id: id.clone(),
        ordinal,
        target,
        title,
        screen: Mutex::new(ScreenState::new(cols, rows)),
        writer: Mutex::new(Some(writer)),
        master: Mutex::new(Some(pair.master)),
        killer: Mutex::new(killer),
        pid,
        #[cfg(unix)]
        tty,
        exit_code: AtomicI32::new(NO_EXIT),
        closed: AtomicBool::new(false),
        changed: watch::channel(0u64).0,
        full_seq: AtomicU64::new(0),
        ended: Mutex::new(false),
        ended_cv: Condvar::new(),
    });
    let thread_term = term.clone();
    let weak = Arc::downgrade(daemon);
    if let Err(e) = std::thread::Builder::new()
        .name(format!("wot-term-{id}"))
        .spawn(move || run_pty(thread_term, reader, child, weak))
    {
        term.mark_closed();
        term.hangup();
        term.kill();
        return Err(internal(format!(
            "could not start the terminal thread: {e}"
        )));
    }
    state.next = ordinal;
    state.map.insert(id, term.clone());
    drop(state);
    ensure_shutdown_watch(daemon);
    work_changed(daemon);
    Ok(term.info())
}

/// Blocks on PTY reads for the life of one terminal; no polling and no CPU while idle.
fn run_pty(
    term: Arc<Terminal>,
    mut reader: Box<dyn Read + Send>,
    mut child: Box<dyn Child + Send + Sync>,
    daemon: Weak<Daemon>,
) {
    let mut buf = [0u8; 32 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let replies = {
                    let mut screen = term.screen.lock().unwrap_or_else(|e| e.into_inner());
                    screen.process(&buf[..n])
                };
                if !replies.is_empty() {
                    let _ = term.write(&replies);
                }
                term.bump();
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let code = match child.wait() {
        Ok(status) => i32::try_from(status.exit_code()).unwrap_or(1),
        Err(_) => -1,
    };
    term.finish(code, &daemon);
}

async fn close_terminals(terminals: Vec<Arc<Terminal>>) {
    for term in &terminals {
        term.mark_closed();
    }
    let mut handles = Vec::with_capacity(terminals.len());
    for term in terminals {
        handles.push(tokio::task::spawn_blocking(move || {
            term.terminate_blocking();
        }));
    }
    for handle in handles {
        let _ = handle.await;
    }
}

async fn shutdown_all(daemon: &Arc<Daemon>) {
    let terminals: Vec<Arc<Terminal>> = {
        let mut state = daemon
            .terminals
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.map.drain().map(|(_, t)| t).collect()
    };
    close_terminals(terminals).await;
}

async fn write_input(term: &Arc<Terminal>, data: &str) -> Result<(), OpError> {
    let bytes = decode_base64(data).map_err(|e| match e {
        InputError::TooLarge => OpError::new(
            ErrorCode::BadRequest,
            format!("terminal input is too large (at most {MAX_INPUT_BYTES} bytes)"),
        ),
        InputError::Invalid => OpError::new(ErrorCode::BadRequest, "terminal input is not base64"),
    })?;
    if bytes.is_empty() {
        return Ok(());
    }
    if term.has_ended() || term.closed.load(Ordering::Acquire) {
        return Err(OpError::new(ErrorCode::BadRequest, "the shell has ended"));
    }
    let term = term.clone();
    let written = tokio::task::spawn_blocking(move || term.write(&bytes))
        .await
        .map_err(|e| internal(e.to_string()))?;
    written.map_err(|e| {
        OpError::new(
            ErrorCode::BadRequest,
            format!("could not write to terminal: {e}"),
        )
    })
}

#[derive(Debug, PartialEq, Eq)]
enum InputError {
    TooLarge,
    Invalid,
}

/// Strict RFC 4648 base64 (standard alphabet, optional `=` padding).
fn decode_base64(data: &str) -> Result<Vec<u8>, InputError> {
    if data.len() > MAX_INPUT_B64 {
        return Err(InputError::TooLarge);
    }
    let bytes = data.as_bytes();
    if bytes.len() % 4 == 1 {
        return Err(InputError::Invalid);
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut bits = 0u8;
    let mut buf = 0u32;
    let mut padding = 0usize;
    for &byte in bytes {
        if byte == b'=' {
            padding += 1;
            if padding > 2 {
                return Err(InputError::Invalid);
            }
            continue;
        }
        if padding > 0 {
            return Err(InputError::Invalid);
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(InputError::Invalid),
        };
        buf = (buf << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            if out.len() > MAX_INPUT_BYTES {
                return Err(InputError::TooLarge);
            }
            buf &= (1u32 << bits) - 1;
        }
    }
    if padding > 0 && !bytes.len().is_multiple_of(4) {
        return Err(InputError::Invalid);
    }
    if bits >= 6 {
        return Err(InputError::Invalid);
    }
    Ok(out)
}

async fn watch_loop(
    term: Arc<Terminal>,
    out: mpsc::Sender<ServerMessage>,
    signal: Arc<WatchSignal>,
    mut rx: watch::Receiver<u64>,
    mut last: Snapshot,
    mut last_full_seq: u64,
) {
    let mut dirty = false;
    let mut want_full = false;
    let mut next_at = tokio::time::Instant::now() + FRAME_INTERVAL;
    loop {
        if term.closed.load(Ordering::Acquire) || out.is_closed() {
            return;
        }
        if !dirty {
            tokio::select! {
                changed = rx.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    dirty = true;
                }
                _ = signal.notify.notified() => dirty = true,
            }
        }
        if signal.force_full.swap(false, Ordering::AcqRel) {
            want_full = true;
        }
        let full_seq = term.full_seq.load(Ordering::Acquire);
        if full_seq != last_full_seq {
            want_full = true;
        }
        // Coalesce bursts to about 60 fps. A scroll or a full refresh goes out at once.
        if !want_full {
            let now = tokio::time::Instant::now();
            if now < next_at {
                tokio::select! {
                    _ = sleep_until(next_at) => {}
                    _ = signal.notify.notified() => want_full = true,
                }
            }
        }
        // A slow client gets the latest state, not a growing backlog: keep only a few messages
        // queued in front of this watcher's frame. While it is behind, sleep instead of spinning
        // on screen changes; the next frame is built from the newest screen.
        while out.capacity() + 4 < out.max_capacity() {
            tokio::select! {
                _ = sleep(BACKPRESSURE_WAIT) => {}
                _ = signal.notify.notified() => want_full = true,
            }
            if term.closed.load(Ordering::Acquire) || out.is_closed() {
                return;
            }
            if signal.force_full.swap(false, Ordering::AcqRel) {
                want_full = true;
            }
        }
        rx.borrow_and_update();
        let snap = term.snapshot(signal.scroll.load(Ordering::Acquire));
        let full_seq_now = term.full_seq.load(Ordering::Acquire);
        if full_seq_now != last_full_seq {
            want_full = true;
        }
        let Some(frame) = snap.frame_since(&last, want_full) else {
            dirty = false;
            want_full = false;
            continue;
        };
        let message = ServerMessage::TerminalOutput {
            terminal: term.id.clone(),
            frame,
        };
        match out.try_send(message) {
            Ok(()) => {
                last = snap;
                last_full_seq = full_seq_now;
                want_full = false;
                dirty = false;
                next_at = tokio::time::Instant::now() + FRAME_INTERVAL;
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                tokio::select! {
                    _ = sleep(BACKPRESSURE_WAIT) => {}
                    _ = signal.notify.notified() => want_full = true,
                }
            }
            Err(mpsc::error::TrySendError::Closed(_)) => return,
        }
    }
}

pub async fn handle(
    daemon: &Arc<Daemon>,
    watching: &mut Watching,
    out: &mpsc::Sender<ServerMessage>,
    req_id: &ReqId,
    op: Op,
) -> Result<Option<ServerMessage>, OpError> {
    let ack = || {
        Some(ServerMessage::Ack {
            req_id: req_id.clone(),
        })
    };
    match op {
        Op::OpenTerminal { target, cols, rows } => {
            let terminal = open_terminal(daemon, target, cols, rows).await?;
            Ok(Some(ServerMessage::Terminal {
                req_id: req_id.clone(),
                terminal,
            }))
        }
        Op::WatchTerminal { terminal: id } => {
            let term = terminal(daemon, &id)?;
            if let Some(old) = watching.watchers.remove(&id) {
                old.task.abort();
            }
            // Subscribe before the snapshot so output arriving while the initial frame is sent
            // is not missed.
            let rx = term.changed.subscribe();
            let last_full_seq = term.full_seq.load(Ordering::Acquire);
            let snap = term.snapshot(0);
            let frame = snap.full_frame();
            out.send(ServerMessage::TerminalOutput {
                terminal: id.clone(),
                frame,
            })
            .await
            .map_err(|_| internal("connection closed"))?;
            let signal = Arc::new(WatchSignal::default());
            let task = tokio::spawn(watch_loop(
                term,
                out.clone(),
                signal.clone(),
                rx,
                snap,
                last_full_seq,
            ));
            watching.watchers.insert(id, WatchHandle { task, signal });
            Ok(ack())
        }
        Op::UnwatchTerminal { terminal: id } => {
            if let Some(old) = watching.watchers.remove(&id) {
                old.task.abort();
            }
            Ok(ack())
        }
        Op::TerminalInput { terminal: id, data } => {
            let term = terminal(daemon, &id)?;
            write_input(&term, &data).await?;
            Ok(None)
        }
        Op::ResizeTerminal {
            terminal: id,
            cols,
            rows,
        } => {
            let term = terminal(daemon, &id)?;
            let (cols, rows) = clamp_size(cols, rows);
            term.resize(cols, rows);
            Ok(ack())
        }
        Op::ScrollTerminal {
            terminal: id,
            lines,
        } => {
            if let Some(handle) = watching.watchers.get(&id) {
                handle.signal.scroll.store(lines, Ordering::Release);
                handle.signal.force_full.store(true, Ordering::Release);
                handle.signal.notify.notify_one();
            } else if !daemon
                .terminals
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .map
                .contains_key(&id)
            {
                return Err(not_found());
            }
            Ok(ack())
        }
        Op::CloseTerminal { terminal: id } => {
            let removed = daemon
                .terminals
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .map
                .remove(&id);
            let Some(term) = removed else {
                return Err(not_found());
            };
            term.mark_closed();
            if let Some(old) = watching.watchers.remove(&id) {
                old.task.abort();
            }
            work_changed(daemon);
            let term = term.clone();
            let _ = tokio::task::spawn_blocking(move || term.terminate_blocking()).await;
            Ok(ack())
        }
        _ => Err(OpError::new(ErrorCode::BadRequest, "not a terminal op")),
    }
}

/// Every terminal, for `ServerMessage::Work`.
pub fn list(daemon: &Daemon) -> Vec<TerminalInfo> {
    let mut terms: Vec<Arc<Terminal>> = daemon
        .terminals
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .map
        .values()
        .cloned()
        .collect();
    terms.sort_by_key(|term| term.ordinal);
    terms.iter().map(|term| term.info()).collect()
}

/// Close every terminal of a target and wait for its processes to end (it is being removed).
pub async fn close_all(daemon: &Arc<Daemon>, target: &WorkTarget) {
    let removed: Vec<Arc<Terminal>> = {
        let mut state = daemon
            .terminals
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let ids: Vec<String> = state
            .map
            .iter()
            .filter(|(_, term)| &term.target == target)
            .map(|(id, _)| id.clone())
            .collect();
        ids.into_iter()
            .filter_map(|id| state.map.remove(&id))
            .collect()
    };
    close_terminals(removed).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes_padded_and_unpadded_input() {
        assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode_base64("aGVsbG8").unwrap(), b"hello");
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64(&"QUFB".repeat(16)).unwrap().len(), 48);
    }

    #[test]
    fn base64_rejects_garbage_and_oversize_input() {
        for bad in ["!", "A", "A===", "QUFB=", "Q===", "QUF=Q"] {
            assert_eq!(decode_base64(bad), Err(InputError::Invalid), "{bad:?}");
        }
        assert_eq!(
            decode_base64(&"QUFB".repeat(30_000)),
            Err(InputError::TooLarge)
        );
        // Exactly the 64 KiB limit in padded base64 is accepted; one byte more is not.
        let exact = vec![b'x'; MAX_INPUT_BYTES];
        let mut encoded = b64_encode(&exact);
        assert_eq!(decode_base64(&encoded).unwrap(), exact);
        let over = vec![b'x'; MAX_INPUT_BYTES + 1];
        encoded = b64_encode(&over);
        assert_eq!(decode_base64(&encoded), Err(InputError::TooLarge));
    }

    fn b64_encode(data: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let n = (u32::from(chunk[0]) << 16)
                | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
                | u32::from(*chunk.get(2).unwrap_or(&0));
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((n >> 6) & 63) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(n & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    #[test]
    fn environment_scrubbing_drops_wot_and_provider_keys() {
        for key in [
            "WOT_DATA_DIR",
            "WOT_SOCKET",
            "OPENCODE_API_KEY",
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "GEMINI_API_KEY",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "opencode_api_key",
        ] {
            assert!(strip_env(OsStr::new(key)), "{key}");
        }
        for key in ["PATH", "HOME", "TERM", "TERMINAL_TEST_KEEP", "SHELL"] {
            assert!(!strip_env(OsStr::new(key)), "{key}");
        }
    }

    #[test]
    fn shell_command_sets_terminal_variables_and_cwd() {
        let cmd = shell_command(Path::new("/tmp"));
        assert_eq!(cmd.get_env("TERM"), Some(OsStr::new("xterm-256color")));
        assert_eq!(cmd.get_env("COLORTERM"), Some(OsStr::new("truecolor")));
        assert_eq!(cmd.get_cwd(), Some(&std::ffi::OsString::from("/tmp")));
        assert!(cmd.get_env("OPENCODE_API_KEY").is_none());
        assert!(cmd.get_env("ANTHROPIC_API_KEY").is_none());
        assert!(cmd.get_env("OPENAI_API_KEY").is_none());
    }
}
