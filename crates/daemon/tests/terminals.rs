#![cfg(unix)]
//! Work terminals end to end: real shells behind a real daemon PTY, driven over the protocol.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once, OnceLock};
use std::time::{Duration, Instant};

use wot_client::{Client, ClientError};
use wot_core::settings::Settings;
use wot_core::testing::ScriptedLlm;
use wot_core::{journal::Journal, memory::MemoryStore, store::Store};
use wot_daemon::work::terminals;
use wot_daemon::{Daemon, FixedProvider, server, socket};
use wot_protocol::*;

static INIT: Once = Once::new();
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(0);

fn setup() -> PathBuf {
    INIT.call_once(|| {
        let root = std::env::temp_dir().join(format!("wot-terminals-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        ROOT.set(root.clone()).unwrap();
        wot_daemon::work::terminals::set_test_directory_root(root.clone());
    });
    ROOT.get().unwrap().clone()
}

/// Tests mutate no process environment themselves (`unsafe-code` is forbidden). Each test runs
/// its body in a child copy of this test binary whose environment is set safely through
/// `Command::env`: a quiet login shell (`/bin/sh`), a scratch `HOME`, wot variables and provider
/// keys to scrub, and a normal variable to keep.
fn spawn_helper(test: &str) -> bool {
    if std::env::var_os("WOT_TERMINALS_HELPER").is_some() {
        return false;
    }
    let root = std::env::temp_dir().join(format!("wot-term-helper-{}-{test}", std::process::id()));
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let exe = std::env::current_exe().unwrap();
    let output = std::process::Command::new(exe)
        .args([test, "--exact", "--nocapture"])
        .env("WOT_TERMINALS_HELPER", "1")
        .env("HOME", &home)
        .env("SHELL", "/bin/sh")
        .env("WOT_TEST_LEAK", "wot-leak-value")
        .env("OPENCODE_API_KEY", "opencode-leak-value")
        .env("ANTHROPIC_API_KEY", "anthropic-leak-value")
        .env("OPENAI_API_KEY", "openai-leak-value")
        .env("TERMINAL_TEST_KEEP", "keep-me-42")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
    if !output.status.success() {
        eprintln!(
            "--- child stdout ---\n{}\n--- child stderr ---\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        panic!("{test} failed in its child test process: {}", output.status);
    }
    true
}

fn short() -> String {
    TurnId::new().0.chars().rev().take(10).collect()
}

fn target_dir(root: &Path, target: &WorkTarget) -> PathBuf {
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
    root.join(safe)
}

struct Env {
    daemon: Arc<Daemon>,
    sock: PathBuf,
    data: PathBuf,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.daemon.shutdown();
        let _ = std::fs::remove_dir_all(&self.data);
        let _ = std::fs::remove_file(&self.sock);
    }
}

async fn boot() -> Env {
    let root = setup();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let data = root.join(format!("t{n}"));
    std::fs::create_dir_all(&data).unwrap();
    let llm = ScriptedLlm::new(vec![]);
    let daemon = Daemon::new(
        Arc::new(Journal::new(Store::open_in_memory().unwrap())),
        Arc::new(FixedProvider(llm)),
        Settings::default,
        data.join("bots"),
        Arc::new(MemoryStore::open_in_memory().unwrap()),
    );
    let sock = std::env::temp_dir().join(format!("wt-{}-{n}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let listener = socket::bind(&sock).await.unwrap();
    tokio::spawn(server::serve(listener, daemon.clone()));
    Env { daemon, sock, data }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let a = u32::from(chunk[0]);
        let b = u32::from(*chunk.get(1).unwrap_or(&0));
        let c = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (a << 16) | (b << 8) | c;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// The client-side copy of what the terminal displays, folded from `TerminalFrame`s.
struct Screen {
    cols: u16,
    rows: u16,
    lines: Vec<Vec<TerminalRun>>,
    cursor: Option<(u16, u16)>,
    app_cursor: bool,
    bracketed_paste: bool,
    scroll: u32,
    scrollback: u32,
    frames: usize,
    full_frames: usize,
    last_full: bool,
}

impl Screen {
    fn new() -> Self {
        Self {
            cols: 80,
            rows: 24,
            lines: vec![Vec::new(); 24],
            cursor: Some((0, 0)),
            app_cursor: false,
            bracketed_paste: false,
            scroll: 0,
            scrollback: 0,
            frames: 0,
            full_frames: 0,
            last_full: false,
        }
    }

    fn apply(&mut self, frame: &TerminalFrame) {
        self.frames += 1;
        self.last_full = frame.full;
        if frame.full {
            self.full_frames += 1;
            self.lines = vec![Vec::new(); usize::from(frame.rows)];
        }
        for line in &frame.lines {
            if let Some(slot) = self.lines.get_mut(usize::from(line.row)) {
                *slot = line.runs.clone();
            }
        }
        self.cols = frame.cols;
        self.rows = frame.rows;
        self.cursor = frame.cursor;
        self.app_cursor = frame.app_cursor;
        self.bracketed_paste = frame.bracketed_paste;
        self.scroll = frame.scroll;
        self.scrollback = frame.scrollback;
    }

    fn row_text(&self, row: usize) -> String {
        self.lines
            .get(row)
            .map(|runs| runs.iter().map(|r| r.text.as_str()).collect())
            .unwrap_or_default()
    }

    fn text(&self) -> String {
        (0..self.lines.len())
            .map(|row| {
                let mut s = self.lines[row]
                    .iter()
                    .map(|r| r.text.as_str())
                    .collect::<String>();
                s.truncate(s.trim_end().len());
                s
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

struct Conn {
    client: Client,
    watched: Option<String>,
    screen: Screen,
}

impl Conn {
    async fn new(env: &Env) -> Self {
        let client =
            Client::connect_with_capabilities(&env.sock, "terminal-test", vec![CAP_WORK.into()])
                .await
                .unwrap();
        Self {
            client,
            watched: None,
            screen: Screen::new(),
        }
    }

    async fn try_request(&mut self, op: Op) -> Result<ServerMessage, ClientError> {
        self.client.request(op).await
    }

    async fn request(&mut self, op: Op) -> ServerMessage {
        self.try_request(op)
            .await
            .unwrap_or_else(|e| panic!("request failed: {e}"))
    }

    async fn ack(&mut self, op: Op) {
        match self.request(op).await {
            ServerMessage::Ack { .. } => {}
            other => panic!("expected ack, got {other:?}"),
        }
    }

    async fn open(&mut self, target: WorkTarget, cols: u16, rows: u16) -> TerminalInfo {
        match self.request(Op::OpenTerminal { target, cols, rows }).await {
            ServerMessage::Terminal { terminal, .. } => terminal,
            other => panic!("expected terminal, got {other:?}"),
        }
    }

    async fn watch(&mut self, id: &str) -> TerminalFrame {
        self.watched = Some(id.to_owned());
        self.screen = Screen::new();
        self.ack(Op::WatchTerminal {
            terminal: id.to_owned(),
        })
        .await;
        let frame = self.next_output(Duration::from_secs(5)).await;
        assert!(frame.full, "the first frame must be full");
        // Input typed before the shell's prompt is echoed ahead of it, and the output then shares
        // a line with the prompt (dash does this).
        self.wait("the shell's prompt", Duration::from_secs(5), |s| {
            !s.text().trim().is_empty()
        })
        .await;
        frame
    }

    async fn input(&mut self, id: &str, text: &str) {
        self.client
            .send(Op::TerminalInput {
                terminal: id.to_owned(),
                data: b64(text.as_bytes()),
            })
            .await
            .unwrap();
    }

    /// Ctrl-C, then wait for the new prompt: input typed before it shares the prompt's line.
    async fn interrupt(&mut self, id: &str) {
        self.input(id, "\u{3}").await;
        self.wait("a prompt after Ctrl-C", Duration::from_secs(10), |s| {
            let text = s.text();
            let last = text.lines().rev().find(|l| !l.trim().is_empty());
            last.is_some_and(|l| l.trim_end().ends_with(['$', '#']))
        })
        .await;
    }

    async fn next_output(&mut self, timeout: Duration) -> TerminalFrame {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(left, self.client.recv()).await {
                Ok(Ok(ServerMessage::TerminalOutput { terminal, frame })) => {
                    if self.watched.as_deref() == Some(terminal.as_str()) {
                        self.screen.apply(&frame);
                        return frame;
                    }
                }
                Ok(Ok(ServerMessage::WorkChanged)) => {}
                Ok(Ok(other)) => panic!("unexpected server message: {other:?}"),
                Ok(Err(e)) => panic!("connection failed: {e}"),
                Err(_) => panic!(
                    "timed out waiting for a frame; screen:\n{}",
                    self.screen.text()
                ),
            }
        }
    }

    async fn wait<F: Fn(&Screen) -> bool>(&mut self, what: &str, timeout: Duration, pred: F) {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if pred(&self.screen) {
                return;
            }
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                panic!(
                    "timed out waiting for {what}; screen:\n{}\ncursor={:?} app={} paste={} scroll={}/{}",
                    self.screen.text(),
                    self.screen.cursor,
                    self.screen.app_cursor,
                    self.screen.bracketed_paste,
                    self.screen.scroll,
                    self.screen.scrollback
                );
            }
            match tokio::time::timeout(left, self.client.recv()).await {
                Ok(Ok(ServerMessage::TerminalOutput { terminal, frame })) => {
                    if self.watched.as_deref() == Some(terminal.as_str()) {
                        self.screen.apply(&frame);
                    }
                }
                Ok(Ok(ServerMessage::WorkChanged)) => {}
                Ok(Ok(other)) => panic!("unexpected message while waiting for {what}: {other:?}"),
                Ok(Err(e)) => panic!("connection failed while waiting for {what}: {e}"),
                Err(_) => panic!(
                    "timed out waiting for {what}; screen:\n{}",
                    self.screen.text()
                ),
            }
        }
    }

    /// Waits for a line that starts at column 0 with `prefix`; returns the rest of the line.
    async fn wait_line(&mut self, prefix: &str, timeout: Duration) -> String {
        let want = prefix.to_owned();
        self.wait(&format!("output line {prefix}"), timeout, |s| {
            s.text().lines().any(|l| l.starts_with(&want))
        })
        .await;
        let text = self.screen.text();
        text.lines()
            .find_map(|line| {
                line.strip_prefix(prefix)
                    .map(|rest| rest.trim_end().to_owned())
            })
            .unwrap()
    }

    async fn wait_text(&mut self, needle: &str, timeout: Duration) {
        let want = needle.to_owned();
        self.wait(&format!("screen text {needle}"), timeout, |s| {
            s.text().contains(&want)
        })
        .await;
    }

    async fn drain_for(&mut self, quiet: Duration) -> usize {
        let mut outputs = 0;
        loop {
            match tokio::time::timeout(quiet, self.client.recv()).await {
                Err(_) => break,
                Ok(Ok(ServerMessage::TerminalOutput { terminal, frame })) => {
                    if self.watched.as_deref() == Some(terminal.as_str()) {
                        self.screen.apply(&frame);
                        outputs += 1;
                    }
                }
                Ok(Ok(ServerMessage::WorkChanged)) => {}
                Ok(Ok(other)) => panic!("unexpected message while draining: {other:?}"),
                Ok(Err(e)) => panic!("connection failed while draining: {e}"),
            }
        }
        outputs
    }
}

async fn wait_until<F: FnMut() -> bool>(what: &str, timeout: Duration, mut pred: F) {
    let deadline = Instant::now() + timeout;
    loop {
        if pred() {
            return;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for {what}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn process_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn parse_pid(rest: &str) -> u32 {
    rest.trim()
        .parse()
        .unwrap_or_else(|_| panic!("bad pid: {rest:?}"))
}

#[tokio::test]
async fn shell_starts_in_target_dir_with_clean_interactive_env() {
    if spawn_helper("shell_starts_in_target_dir_with_clean_interactive_env") {
        return;
    }
    let root = setup();
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let target = WorkTarget::Workspace {
        id: format!("env-{}", short()),
    };
    let expected = target_dir(&root, &target);
    let info = c.open(target, 240, 12).await;
    assert_eq!(info.title, "Terminal 1");
    assert_eq!((info.cols, info.rows), (240, 12));
    assert_eq!(info.exit_code, None);
    let frame = c.watch(&info.id).await;
    assert_eq!((frame.cols, frame.rows), (240, 12));

    c.input(
        &info.id,
        "printf 'TENV|%s|%s|%s|%s|%s|%s|%s|%s\\n' \"$(pwd -P)\" \"$TERM\" \"$COLORTERM\" \"${WOT_TEST_LEAK-unset}\" \"${OPENCODE_API_KEY-unset}\" \"${ANTHROPIC_API_KEY-unset}\" \"${OPENAI_API_KEY-unset}\" \"${TERMINAL_TEST_KEEP-unset}\"\n",
    )
    .await;
    let rest = c.wait_line("TENV|", Duration::from_secs(10)).await;
    let fields: Vec<&str> = rest.split('|').collect();
    assert_eq!(fields.len(), 8, "fields: {fields:?}\n{}", c.screen.text());
    assert_eq!(
        Path::new(fields[0]).canonicalize().unwrap(),
        expected.canonicalize().unwrap()
    );
    assert_eq!(fields[1], "xterm-256color");
    assert_eq!(fields[2], "truecolor");
    assert_eq!(
        &fields[3..],
        &["unset", "unset", "unset", "unset", "keep-me-42"]
    );

    // Nothing happens while the shell sits idle (first settle any prompt/cursor frames).
    c.drain_for(Duration::from_millis(250)).await;
    let quiet = c.drain_for(Duration::from_millis(200)).await;
    assert_eq!(quiet, 0, "an idle terminal must not push frames");
    c.ack(Op::CloseTerminal { terminal: info.id }).await;
}

#[tokio::test]
async fn partial_frames_send_only_changed_rows() {
    if spawn_helper("partial_frames_send_only_changed_rows") {
        return;
    }
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let info = c.open(WorkTarget::Workspace { id: short() }, 80, 12).await;
    c.watch(&info.id).await;
    c.input(&info.id, "printf 'FIRST%s\\n' _ROW\n").await;
    c.wait_line("FIRST_ROW", Duration::from_secs(10)).await;
    c.drain_for(Duration::from_millis(200)).await;

    c.input(&info.id, "printf 'SECOND%s\\n' _ROW\n").await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut found = None;
    while tokio::time::Instant::now() < deadline {
        let frame = c.next_output(Duration::from_secs(5)).await;
        let text: String = frame
            .lines
            .iter()
            .flat_map(|line| line.runs.iter().map(|run| run.text.as_str()))
            .collect();
        if text.contains("SECOND_ROW") {
            found = Some(frame);
            break;
        }
    }
    let frame = found.expect("a frame containing SECOND_ROW");
    assert!(!frame.full, "follow-up frames are partial");
    assert!(!frame.lines.is_empty());
    assert!(
        frame.lines.len() < usize::from(frame.rows),
        "sent {} of {} rows",
        frame.lines.len(),
        frame.rows
    );
    assert!(frame.lines.iter().all(|line| line.row < frame.rows));
    c.ack(Op::CloseTerminal { terminal: info.id }).await;
}

#[tokio::test]
async fn escape_codes_render_styles_flags_and_alternate_screen() {
    if spawn_helper("escape_codes_render_styles_flags_and_alternate_screen") {
        return;
    }
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let info = c.open(WorkTarget::Workspace { id: short() }, 120, 15).await;
    c.watch(&info.id).await;

    c.input(
        &info.id,
        "printf 'TCOL-\\033[1;3;4;7;31;44mSTY\\033[0m-\\033[38;2;1;2;3mRGB\\033[0m-\\033[38;5;123mIDX\\033[0m-漢字\\n'\n",
    )
    .await;
    c.wait_line("TCOL-", Duration::from_secs(10)).await;
    let row = (0..c.screen.lines.len())
        .find(|&r| c.screen.row_text(r).starts_with("TCOL-"))
        .expect("TCOL row on screen");
    let runs = &c.screen.lines[row];
    let run = |text: &str| {
        runs.iter()
            .find(|r| r.text == text)
            .unwrap_or_else(|| panic!("missing run {text:?} in {runs:?}"))
    };
    let sty = run("STY");
    assert_eq!(sty.fg.as_deref(), Some("1"));
    assert_eq!(sty.bg.as_deref(), Some("4"));
    assert!(sty.bold && sty.italic && sty.underline && sty.inverse);
    let rgb = run("RGB");
    assert_eq!(rgb.fg.as_deref(), Some("#010203"));
    assert!(!rgb.bold && !rgb.italic && !rgb.underline && !rgb.inverse);
    assert_eq!(run("IDX").fg.as_deref(), Some("123"));
    let wide = runs
        .iter()
        .find(|r| r.text.contains("漢字"))
        .expect("wide run");
    let expected_cols: u16 = wide
        .text
        .chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum();
    assert_eq!(wide.cols, expected_cols);
    assert!(wide.cols >= 4, "漢字 covers four columns: {wide:?}");

    // Hidden cursor, then visible again.
    c.input(
        &info.id,
        "printf '\\033[?25l'; sleep 1; printf '\\033[?25h'\n",
    )
    .await;
    c.wait("hidden cursor", Duration::from_secs(5), |s| {
        s.cursor.is_none()
    })
    .await;
    c.wait("visible cursor", Duration::from_secs(5), |s| {
        s.cursor.is_some()
    })
    .await;

    // Application cursor keys and bracketed paste flags. Hold them while `sleep` runs so a
    // line editor that toggles bracketed paste around its prompt (zsh does) does not race us.
    c.input(&info.id, "printf '\\033[?1h\\033[?2004h'; sleep 1\n")
        .await;
    c.wait("app cursor on", Duration::from_secs(5), |s| s.app_cursor)
        .await;
    c.wait("bracketed paste on", Duration::from_secs(5), |s| {
        s.bracketed_paste
    })
    .await;
    c.input(&info.id, "printf '\\033[?1l\\033[?2004l'; sleep 1\n")
        .await;
    c.wait("app cursor off", Duration::from_secs(5), |s| !s.app_cursor)
        .await;
    c.wait("bracketed paste off", Duration::from_secs(5), |s| {
        !s.bracketed_paste
    })
    .await;
    // Let the sleep finish so the next command starts from a fresh prompt.
    tokio::time::sleep(Duration::from_millis(1100)).await;

    // Alternate screen: while active it replaces the main screen; leaving it restores the main
    // screen exactly.
    c.input(&info.id, "printf 'MAIN%s\\n' _MARK\n").await;
    c.wait_text("MAIN_MARK", Duration::from_secs(5)).await;
    c.input(
        &info.id,
        "printf '\\033[?1049h'; printf 'ALT%s\\n' _MARK; sleep 1; printf '\\033[?1049l'\n",
    )
    .await;
    c.wait(
        "alternate screen with ALT_MARK and without MAIN_MARK",
        Duration::from_secs(5),
        |s| s.text().contains("ALT_MARK") && !s.text().contains("MAIN_MARK"),
    )
    .await;
    c.wait(
        "main screen restored without ALT_MARK",
        Duration::from_secs(5),
        |s| s.text().contains("MAIN_MARK") && !s.text().contains("ALT_MARK"),
    )
    .await;
    c.ack(Op::CloseTerminal { terminal: info.id }).await;
}

#[tokio::test]
async fn resize_resizes_the_pty_sends_full_frames_and_clamps() {
    if spawn_helper("resize_resizes_the_pty_sends_full_frames_and_clamps") {
        return;
    }
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let info = c.open(WorkTarget::Workspace { id: short() }, 120, 30).await;
    let initial = c.watch(&info.id).await;
    assert!(initial.full);
    assert_eq!((initial.cols, initial.rows), (120, 30));

    c.input(&info.id, "printf 'SZ1=%s\\n' \"$(stty size)\"\n")
        .await;
    assert_eq!(c.wait_line("SZ1=", Duration::from_secs(10)).await, "30 120");

    let full_before = c.screen.full_frames;
    c.ack(Op::ResizeTerminal {
        terminal: info.id.clone(),
        cols: 100,
        rows: 20,
    })
    .await;
    c.wait(
        "full frame after resize 100x20",
        Duration::from_secs(5),
        |s| s.cols == 100 && s.rows == 20 && s.full_frames > full_before && s.last_full,
    )
    .await;
    c.input(&info.id, "printf 'SZ2=%s\\n' \"$(stty size)\"\n")
        .await;
    assert_eq!(c.wait_line("SZ2=", Duration::from_secs(10)).await, "20 100");

    // Clamp to 2 columns, 1 row.
    let full_before = c.screen.full_frames;
    c.ack(Op::ResizeTerminal {
        terminal: info.id.clone(),
        cols: 0,
        rows: 0,
    })
    .await;
    c.wait(
        "full frame after clamping small",
        Duration::from_secs(5),
        |s| s.cols == 2 && s.rows == 1 && s.full_frames > full_before && s.last_full,
    )
    .await;
    let info = terminals::list(&env.daemon)
        .into_iter()
        .find(|t| t.id == "t1")
        .unwrap();
    assert_eq!((info.cols, info.rows), (2, 1));

    // Clamp to 500 columns, 300 rows.
    let full_before = c.screen.full_frames;
    c.ack(Op::ResizeTerminal {
        terminal: info.id.clone(),
        cols: 10_000,
        rows: 10_000,
    })
    .await;
    c.wait(
        "full frame after clamping large",
        Duration::from_secs(5),
        |s| s.cols == 500 && s.rows == 300 && s.full_frames > full_before && s.last_full,
    )
    .await;
    let info = terminals::list(&env.daemon)
        .into_iter()
        .find(|t| t.id == "t1")
        .unwrap();
    assert_eq!((info.cols, info.rows), (500, 300));
    c.ack(Op::CloseTerminal { terminal: info.id }).await;
}

#[tokio::test]
async fn ended_shell_keeps_its_screen_readable_with_exit_code_and_scrollback() {
    if spawn_helper("ended_shell_keeps_its_screen_readable_with_exit_code_and_scrollback") {
        return;
    }
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let info = c.open(WorkTarget::Workspace { id: short() }, 100, 10).await;
    c.watch(&info.id).await;
    c.input(
        &info.id,
        "i=0; while [ $i -lt 30 ]; do printf 'ROW%02d\\n' \"$i\"; i=$((i+1)); done; exit 7\n",
    )
    .await;
    c.wait_text("ROW29", Duration::from_secs(10)).await;

    let id = info.id.clone();
    let daemon = env.daemon.clone();
    wait_until("exit_code 7", Duration::from_secs(10), move || {
        terminals::list(&daemon)
            .into_iter()
            .find(|t| t.id == id)
            .and_then(|t| t.exit_code)
            == Some(7)
    })
    .await;

    // Input is refused once the shell ended, but the terminal and its screen stay.
    let err = c
        .try_request(Op::TerminalInput {
            terminal: info.id.clone(),
            data: b64(b"x"),
        })
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            ClientError::Server {
                code: ErrorCode::BadRequest,
                ..
            }
        ),
        "{err:?}"
    );
    assert_eq!(
        terminals::list(&env.daemon)
            .into_iter()
            .find(|t| t.id == info.id)
            .unwrap()
            .exit_code,
        Some(7)
    );

    // A later watcher gets the ended screen, including scrollback; scrolling does not clear it.
    let mut c2 = Conn::new(&env).await;
    let frame = c2.watch(&info.id).await;
    assert!(frame.full);
    assert!(frame.scrollback >= 20, "scrollback: {}", frame.scrollback);
    assert!(c2.screen.text().contains("ROW29"));

    c2.ack(Op::ScrollTerminal {
        terminal: info.id.clone(),
        lines: 1_000_000,
    })
    .await;
    c2.wait(
        "scrolled to the top of an ended shell",
        Duration::from_secs(5),
        |s| s.scroll > 0 && s.scroll == s.scrollback && s.text().contains("ROW00"),
    )
    .await;
    assert!(c2.screen.text().lines().any(|l| l == "ROW00"));

    c2.ack(Op::ScrollTerminal {
        terminal: info.id.clone(),
        lines: 0,
    })
    .await;
    c2.wait("back at the live screen", Duration::from_secs(5), |s| {
        s.scroll == 0 && s.text().contains("ROW29")
    })
    .await;

    c.ack(Op::CloseTerminal {
        terminal: info.id.clone(),
    })
    .await;
    assert!(
        terminals::list(&env.daemon)
            .into_iter()
            .all(|t| t.id != info.id)
    );
    let mut c3 = Conn::new(&env).await;
    let err = c3
        .try_request(Op::WatchTerminal { terminal: info.id })
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            ClientError::Server {
                code: ErrorCode::NotFound,
                ..
            }
        ),
        "{err:?}"
    );
}

#[tokio::test]
async fn input_size_validation_and_sixteen_terminal_limit() {
    if spawn_helper("input_size_validation_and_sixteen_terminal_limit") {
        return;
    }
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let watched = c.open(WorkTarget::Workspace { id: short() }, 80, 10).await;
    c.watch(&watched.id).await;

    for bad in ["!!!", "A", "QUFB=", "QUFB===="] {
        let err = c
            .try_request(Op::TerminalInput {
                terminal: watched.id.clone(),
                data: bad.to_owned(),
            })
            .await
            .unwrap_err();
        assert!(
            matches!(
                err,
                ClientError::Server {
                    code: ErrorCode::BadRequest,
                    ..
                }
            ),
            "{bad:?}: {err:?}"
        );
    }
    let too_big = "QUFB".repeat(30_000);
    let err = c
        .try_request(Op::TerminalInput {
            terminal: watched.id.clone(),
            data: too_big,
        })
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            ClientError::Server {
                code: ErrorCode::BadRequest,
                ..
            }
        ),
        "{err:?}"
    );
    // The terminal is still fine after refused input.
    c.input(&watched.id, "printf 'OK%s\\n' _INPUT\n").await;
    c.wait_line("OK_INPUT", Duration::from_secs(10)).await;

    let target = WorkTarget::Workspace {
        id: format!("limit-{}", short()),
    };
    let mut ids = vec![watched.id.clone()];
    for _ in 1..16 {
        let info = c.open(target.clone(), 20, 3).await;
        ids.push(info.id);
    }
    assert_eq!(terminals::list(&env.daemon).len(), 16);
    let err = c
        .try_request(Op::OpenTerminal {
            target: target.clone(),
            cols: 20,
            rows: 3,
        })
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            ClientError::Server {
                code: ErrorCode::Busy,
                ..
            }
        ),
        "{err:?}"
    );

    c.ack(Op::CloseTerminal {
        terminal: ids[1].clone(),
    })
    .await;
    assert_eq!(terminals::list(&env.daemon).len(), 15);
    let extra = c.open(target.clone(), 20, 3).await;
    assert_eq!(extra.id, "t17");
    assert_eq!(terminals::list(&env.daemon).len(), 16);

    // close_all of one target leaves the other target alone and removes its terminals.
    terminals::close_all(&env.daemon, &target).await;
    let left = terminals::list(&env.daemon);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, watched.id);
    c.ack(Op::CloseTerminal {
        terminal: watched.id,
    })
    .await;
}

#[tokio::test]
async fn flood_is_coalesced_to_sixty_fps_and_scrollback_is_bounded() {
    if spawn_helper("flood_is_coalesced_to_sixty_fps_and_scrollback_is_bounded") {
        return;
    }
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let info = c.open(WorkTarget::Workspace { id: short() }, 80, 24).await;
    c.watch(&info.id).await;
    c.input(&info.id, "yes FLOOD | cat -n\n").await;
    c.wait("flood on screen", Duration::from_secs(10), |s| {
        s.text().lines().filter(|l| l.ends_with("FLOOD")).count() >= 10
    })
    .await;

    let frames_before = c.screen.frames;
    let start = tokio::time::Instant::now();
    let window = Duration::from_millis(700);
    while start.elapsed() < window {
        let left = window.saturating_sub(start.elapsed());
        match tokio::time::timeout(left, c.client.recv()).await {
            Ok(Ok(ServerMessage::TerminalOutput { terminal, frame })) => {
                if c.watched.as_deref() == Some(terminal.as_str()) {
                    c.screen.apply(&frame);
                }
            }
            Ok(Ok(ServerMessage::WorkChanged)) => {}
            Ok(Ok(other)) => panic!("unexpected message during flood: {other:?}"),
            Ok(Err(e)) => panic!("connection failed during flood: {e}"),
            Err(_) => break,
        }
    }
    let frames = c.screen.frames - frames_before;
    assert!(frames > 0, "the flood should produce frames");
    assert!(
        frames <= 50,
        "coalesced to ~60 fps: {frames} frames in 700 ms"
    );
    assert_eq!(
        c.screen.scrollback, 2000,
        "scrollback is capped at 2000 lines"
    );

    // Interrupt `yes` and get a working prompt back.
    c.interrupt(&info.id).await;
    c.input(&info.id, "printf 'AFTER%s\\n' _YES\n").await;
    c.wait_line("AFTER_", Duration::from_secs(10))
        .await
        .ends_with("YES");
    assert_eq!(c.screen.scrollback, 2000);

    // Scrolling clamps to the 2000-line history.
    c.ack(Op::ScrollTerminal {
        terminal: info.id.clone(),
        lines: 10_000,
    })
    .await;
    c.wait("clamped scrollback view", Duration::from_secs(5), |s| {
        s.scroll == 2000 && s.scrollback == 2000 && s.last_full && s.scroll == s.scrollback
    })
    .await;
    assert!(c.screen.text().lines().all(|l| l.ends_with("FLOOD")));
    c.ack(Op::ScrollTerminal {
        terminal: info.id.clone(),
        lines: 0,
    })
    .await;
    c.wait("live screen after scrolling", Duration::from_secs(5), |s| {
        s.scroll == 0 && s.last_full && s.text().contains("AFTER_YES")
    })
    .await;
    c.ack(Op::CloseTerminal { terminal: info.id }).await;
}

#[tokio::test]
async fn two_watchers_share_a_terminal_with_independent_scroll_and_unwatch() {
    if spawn_helper("two_watchers_share_a_terminal_with_independent_scroll_and_unwatch") {
        return;
    }
    let env = boot().await;
    let mut a = Conn::new(&env).await;
    let info = a.open(WorkTarget::Workspace { id: short() }, 80, 10).await;
    a.watch(&info.id).await;
    a.input(
        &info.id,
        "i=0; while [ $i -lt 30 ]; do printf 'W%02d\\n' \"$i\"; i=$((i+1)); done\n",
    )
    .await;
    a.wait_text("W29", Duration::from_secs(10)).await;

    let mut b = Conn::new(&env).await;
    let first = b.watch(&info.id).await;
    assert!(first.full);
    assert_eq!(first.scroll, 0);
    assert!(first.scrollback >= 20);
    assert!(b.screen.text().contains("W29"));

    // B scrolls up; A stays on the live screen.
    b.ack(Op::ScrollTerminal {
        terminal: info.id.clone(),
        lines: 1_000,
    })
    .await;
    b.wait("B scrolled to top", Duration::from_secs(5), |s| {
        s.scroll > 0 && s.scroll == s.scrollback && s.text().contains("W00")
    })
    .await;
    assert_eq!(a.screen.scroll, 0);
    assert!(a.screen.text().contains("W29"));
    let old_scrollback = b.screen.scrollback;

    // New output reaches both; B stays scrolled, A stays live.
    a.input(&info.id, "printf 'NEW%s\\n' _LINE\n").await;
    a.wait_text("NEW_LINE", Duration::from_secs(5)).await;
    b.wait("B sees new scrollback", Duration::from_secs(5), |s| {
        s.scrollback > old_scrollback && s.scroll > 0
    })
    .await;
    assert_eq!(a.screen.scroll, 0);
    assert!(a.screen.text().contains("NEW_LINE"));
    assert!(!b.screen.text().contains("NEW_LINE"));
    assert!(b.screen.text().contains("W00"));

    // Unwatch stops B's frames without affecting A.
    b.ack(Op::UnwatchTerminal {
        terminal: info.id.clone(),
    })
    .await;
    b.drain_for(Duration::from_millis(80)).await;
    a.input(&info.id, "printf 'MORE%s\\n' _LINE\n").await;
    a.wait_text("MORE_LINE", Duration::from_secs(5)).await;
    let extra = tokio::time::timeout(Duration::from_millis(250), async {
        loop {
            match b.client.recv().await {
                Ok(ServerMessage::WorkChanged) => continue,
                other => return other,
            }
        }
    })
    .await;
    assert!(extra.is_err(), "unwatched connection got {extra:?}");
    a.ack(Op::CloseTerminal { terminal: info.id }).await;
}

#[tokio::test]
async fn a_slow_watcher_gets_the_latest_state_not_a_growing_backlog() {
    if spawn_helper("a_slow_watcher_gets_the_latest_state_not_a_growing_backlog") {
        return;
    }
    let env = boot().await;
    let mut a = Conn::new(&env).await;
    let info = a.open(WorkTarget::Workspace { id: short() }, 200, 40).await;
    a.watch(&info.id).await;
    a.input(&info.id, "yes FLOOD\n").await;
    a.wait("flood on A", Duration::from_secs(10), |s| {
        s.text().lines().filter(|l| *l == "FLOOD").count() >= 20
    })
    .await;

    // B watches but does not read while the flood runs.
    let mut b = Conn::new(&env).await;
    let first = b.watch(&info.id).await;
    assert!(first.full);
    tokio::time::sleep(Duration::from_millis(2000)).await;

    // Stop the flood; B resumes and drains. Without backpressure, 2 s at ~60 fps would queue
    // ~120 frames. The kernel socket buffer holds a fixed handful of frames (~100 KB) and the
    // daemon keeps at most a few more, then jumps straight to the newest screen.
    a.interrupt(&info.id).await;
    a.input(&info.id, "printf 'STOP%s\\n' _YES\n").await;
    a.wait_line("STOP_", Duration::from_secs(10)).await;
    let received = b.drain_for(Duration::from_millis(250)).await;
    assert!(
        received <= 64,
        "slow watcher got {received} queued frames instead of the latest state"
    );
    let b_text = b.screen.text();
    assert_eq!(b.screen.scroll, 0);
    assert_eq!(b.screen.scrollback, 2000);
    assert!(
        b_text.lines().filter(|l| *l == "FLOOD").count() >= 30,
        "{b_text}"
    );
    assert!(
        b_text.contains("STOP_YES"),
        "missing latest state:\n{b_text}"
    );
    a.ack(Op::CloseTerminal { terminal: info.id }).await;
}

#[tokio::test]
async fn close_ends_the_whole_process_group_and_shutdown_cleans_up() {
    if spawn_helper("close_ends_the_whole_process_group_and_shutdown_cleans_up") {
        return;
    }
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let info = c.open(WorkTarget::Workspace { id: short() }, 120, 10).await;
    c.watch(&info.id).await;
    c.input(&info.id, "sleep 302 & printf 'CHILDPID=%s\\n' $!\n")
        .await;
    let child = parse_pid(&c.wait_line("CHILDPID=", Duration::from_secs(10)).await);
    assert!(process_alive(child), "background child should be running");

    let start = Instant::now();
    c.ack(Op::CloseTerminal {
        terminal: info.id.clone(),
    })
    .await;
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "a normal shell should end on hangup without waiting for the kill timeout"
    );
    wait_until(
        "background child killed on close",
        Duration::from_secs(3),
        || !process_alive(child),
    )
    .await;

    // A background job that ignores hangup is killed after the short wait. Its leader gets a
    // new process group, so this also proves groups attached to the PTY are found.
    let info2 = c.open(WorkTarget::Workspace { id: short() }, 120, 10).await;
    c.watch(&info2.id).await;
    c.input(
        &info2.id,
        "sh -c 'trap \"\" HUP; while :; do sleep 1; done' & printf 'STUBBORN=%s\\n' $!\n",
    )
    .await;
    let stubborn = parse_pid(&c.wait_line("STUBBORN=", Duration::from_secs(10)).await);
    assert!(process_alive(stubborn));
    tokio::time::sleep(Duration::from_millis(150)).await;
    let start = Instant::now();
    c.ack(Op::CloseTerminal {
        terminal: info2.id.clone(),
    })
    .await;
    let elapsed = start.elapsed();
    assert!(
        elapsed >= Duration::from_millis(300) && elapsed < Duration::from_secs(3),
        "hangup wait then kill took {elapsed:?}"
    );
    wait_until("stubborn job killed", Duration::from_secs(3), || {
        !process_alive(stubborn)
    })
    .await;

    // Daemon shutdown closes terminals too.
    let info3 = c.open(WorkTarget::Workspace { id: short() }, 120, 10).await;
    c.watch(&info3.id).await;
    c.input(&info3.id, "sleep 306 & printf 'SHUTPID=%s\\n' $!\n")
        .await;
    let shut = parse_pid(&c.wait_line("SHUTPID=", Duration::from_secs(10)).await);
    assert!(process_alive(shut));
    env.daemon.shutdown();
    wait_until(
        "terminal killed on daemon shutdown",
        Duration::from_secs(3),
        || !process_alive(shut),
    )
    .await;
}

#[tokio::test]
async fn terminal_queries_get_device_attribute_and_cursor_position_answers() {
    if spawn_helper("terminal_queries_get_device_attribute_and_cursor_position_answers") {
        return;
    }
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let info = c.open(WorkTarget::Workspace { id: short() }, 120, 15).await;
    c.watch(&info.id).await;

    // Primary device attributes: ESC[?62;22c -> 9 bytes: 1b5b3f36323b323263.
    c.input(
        &info.id,
        "stty -icanon -echo min 1 time 0; printf '\\033[c'; dd bs=1 count=9 2>/dev/null | od -An -tx1 | tr -d ' \\n'; echo; stty sane\n",
    )
    .await;
    c.wait_text("1b5b3f36323b323263", Duration::from_secs(10))
        .await;

    // Cursor position report: move to row 5, column 7 (1-based) and ask; ESC[5;7R.
    c.input(
        &info.id,
        "stty -icanon -echo min 1 time 0; printf '\\033[5;7H\\033[6n'; dd bs=1 count=6 2>/dev/null | od -An -tx1 | tr -d ' \\n'; echo; stty sane\n",
    )
    .await;
    c.wait_text("1b5b353b3752", Duration::from_secs(10)).await;
    c.ack(Op::CloseTerminal { terminal: info.id }).await;
}

fn own_rss_kb() -> u64 {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

/// Total RSS of the shells spawned directly by this process (one per terminal).
fn shell_rss_kb() -> u64 {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("ps")
        .args(["-axo", "ppid=,rss=,comm="])
        .output()
        .unwrap();
    let mut total = 0u64;
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let mut fields = line.split_whitespace();
        let (Some(ppid), Some(rss)) = (fields.next(), fields.next()) else {
            continue;
        };
        if ppid == pid {
            total += rss.parse::<u64>().unwrap_or(0);
        }
    }
    total
}

#[tokio::test]
async fn idle_terminal_memory_is_measured() {
    if spawn_helper("idle_terminal_memory_is_measured") {
        return;
    }
    let env = boot().await;
    let mut c = Conn::new(&env).await;
    let base = own_rss_kb();
    let mut ids = Vec::new();
    for _ in 0..8 {
        let info = c.open(WorkTarget::Workspace { id: short() }, 100, 30).await;
        ids.push(info.id);
    }
    // Let the login shells print their prompts and settle.
    tokio::time::sleep(Duration::from_millis(800)).await;
    let after = own_rss_kb();
    let per_daemon = after.saturating_sub(base) as f64 / 8.0;
    let per_shell = shell_rss_kb() as f64 / 8.0;
    eprintln!(
        "idle terminal RSS: daemon {per_daemon:.0} KB/terminal (test process {} -> {} KB for 8), shell {per_shell:.0} KB/terminal",
        base, after
    );
    assert!(
        per_daemon < 4096.0,
        "daemon-side idle terminal RSS too high: {per_daemon:.0} KB"
    );
    for id in ids {
        c.ack(Op::CloseTerminal { terminal: id }).await;
    }
}
