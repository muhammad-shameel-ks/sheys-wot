//! Claude Code as a coding agent with its own tools.
//!
//! One installed, unmodified `claude` process per session, spoken to in stream-json on its pipes,
//! in the workspace, with the user's own settings, CLAUDE.md, MCP servers and sign-in. Nothing
//! here reads or forwards credentials. [`map`] turns its output into [`AgentEvent`]s; this file
//! owns the process.

mod map;
#[cfg(all(test, unix))]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};
use wot_protocol::{ApprovalDecision, ApprovalMode, Attachment, EffortChoice};

use self::map::{Mapper, Out};
use super::{
    Adapter, AgentEvent, AgentOptions, AgentSession, Delivery, McpCommand, OpenSpec, Opened,
    WorkError,
};
use crate::llm::claude_code::keep_tail;
use crate::llm::cli_process::{TempDir, allowlisted_env};
use crate::llm::media::MediaKind;

/// Start-up runs the user's hooks and connects their MCP servers.
const START_TIMEOUT: Duration = Duration::from_secs(90);
const CONTROL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a terminated CLI gets to stop its own shells before it is killed.
const EXIT_GRACE: Duration = Duration::from_secs(8);

const ENV: &[(&str, &str)] = &[
    ("DISABLE_AUTOUPDATER", "1"),
    // Without it, headless sessions have no todo list.
    ("CLAUDE_CODE_ENABLE_TODO_TOOLS", "1"),
];

/// What Windows programs need to start at all; none of it is a secret.
const WINDOWS_ENV: &[&str] = &[
    "SystemRoot",
    "ComSpec",
    "PATHEXT",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramFiles",
    "TEMP",
    "TMP",
];

pub struct ClaudeCode;

#[async_trait]
impl Adapter for ClaudeCode {
    async fn open(&self, spec: OpenSpec) -> Result<Opened, WorkError> {
        if !spec.cwd.is_dir() {
            return Err(failed(format!(
                "the workspace {} no longer exists",
                spec.cwd.display()
            )));
        }
        let temp = TempDir::new("wot-work-claude-").map_err(prepare)?;
        let mut process = Process::spawn(&spec, temp)?;
        let usage = match tokio::time::timeout(START_TIMEOUT, process.handshake(&spec)).await {
            Ok(Ok(usage)) => usage,
            Ok(Err(e)) => {
                process.stop().await;
                return Err(e);
            }
            Err(_) => {
                process.stop().await;
                return Err(failed("Claude Code did not start in time"));
            }
        };
        let (commands, inbox) = mpsc::unbounded_channel();
        let (events, receiver) = mpsc::channel(256);
        let mapper = Mapper::new(spec.cwd.clone(), mode_flag(spec.options.mode), usage);
        tokio::spawn(process.run(mapper, inbox, events));
        let session = Session {
            commands,
            bypass: spec.options.mode == ApprovalMode::Yolo,
            options: tokio::sync::Mutex::new(spec.options),
        };
        Ok((Arc::new(session), receiver))
    }
}

type Reply = oneshot::Sender<Result<(), WorkError>>;

enum Cmd {
    Send {
        content: Vec<Value>,
        delivery: Delivery,
        reply: Reply,
    },
    /// A control request; answered with the CLI's `control_response`.
    Control {
        request: Value,
        reply: Reply,
    },
    Mode(&'static str),
    Interrupt(Reply),
    Permission {
        id: String,
        decision: ApprovalDecision,
        reply: Reply,
    },
    Question {
        id: String,
        answers: Option<Vec<Vec<String>>>,
        reply: Reply,
    },
    Close(oneshot::Sender<()>),
}

/// The handle the daemon holds. Dropping it closes the channel, which stops the process.
struct Session {
    commands: mpsc::UnboundedSender<Cmd>,
    /// Launched with permission to switch permissions off.
    bypass: bool,
    options: tokio::sync::Mutex<AgentOptions>,
}

impl Session {
    async fn ask(&self, command: impl FnOnce(Reply) -> Cmd) -> Result<(), WorkError> {
        let gone = || failed("Claude Code is no longer running");
        let (reply, answer) = oneshot::channel();
        self.commands.send(command(reply)).map_err(|_| gone())?;
        match tokio::time::timeout(CONTROL_TIMEOUT, answer).await {
            Ok(answer) => answer.map_err(|_| gone())?,
            Err(_) => Err(failed("Claude Code did not answer")),
        }
    }

    async fn control(&self, request: Value) -> Result<(), WorkError> {
        self.ask(|reply| Cmd::Control { request, reply }).await
    }
}

#[async_trait]
impl AgentSession for Session {
    async fn send(
        &self,
        text: &str,
        attachments: &[Attachment],
        delivery: Delivery,
    ) -> Result<(), WorkError> {
        let content = content(text, attachments).await?;
        self.ask(|reply| Cmd::Send {
            content,
            delivery,
            reply,
        })
        .await
    }

    async fn configure(&self, options: &AgentOptions) -> Result<(), WorkError> {
        let mut current = self.options.lock().await;
        if options.mode == ApprovalMode::Yolo && !self.bypass {
            // The CLI only switches permissions off when started that way.
            return Err(WorkError::Unsupported(
                "turning approvals off needs a restart".into(),
            ));
        }
        if options.model != current.model {
            let model = options.model.as_deref().unwrap_or("default");
            self.control(json!({"subtype": "set_model", "model": model}))
                .await?;
            current.model.clone_from(&options.model);
        }
        if options.effort != current.effort {
            let level = options.effort.and_then(effort_flag);
            self.control(
                json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": level}}),
            )
            .await?;
            current.effort = options.effort;
        }
        if options.mode != current.mode {
            let mode = mode_flag(options.mode);
            self.control(json!({"subtype": "set_permission_mode", "mode": mode}))
                .await?;
            let _ = self.commands.send(Cmd::Mode(mode));
            current.mode = options.mode;
        }
        Ok(())
    }

    async fn interrupt(&self) -> Result<(), WorkError> {
        self.ask(Cmd::Interrupt).await
    }

    async fn answer_permission(
        &self,
        id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), WorkError> {
        let id = id.to_owned();
        self.ask(|reply| Cmd::Permission {
            id,
            decision,
            reply,
        })
        .await
    }

    async fn answer_question(
        &self,
        id: &str,
        answers: Option<Vec<Vec<String>>>,
    ) -> Result<(), WorkError> {
        let id = id.to_owned();
        self.ask(|reply| Cmd::Question { id, answers, reply }).await
    }

    async fn close(&self) {
        let (done, closed) = oneshot::channel();
        if self.commands.send(Cmd::Close(done)).is_ok() {
            let _ = closed.await;
        }
    }
}

/// A line for the CLI's stdin, and who wants to know it was written.
type Line = (String, Option<Reply>);

/// The running CLI and its pipes.
struct Process {
    child: Child,
    stdin: mpsc::UnboundedSender<Line>,
    lines: Lines<BufReader<ChildStdout>>,
    stderr: Arc<Mutex<String>>,
    /// Holds the MCP config (with the agent's token) and the instructions.
    _temp: TempDir,
}

impl Process {
    fn spawn(spec: &OpenSpec, temp: TempDir) -> Result<Self, WorkError> {
        let mut cmd = Command::new(&spec.command);
        cmd.args(["-p", "--input-format", "stream-json"])
            .args(["--output-format", "stream-json"])
            .args(["--verbose", "--include-partial-messages"])
            .args(["--forward-subagent-text"])
            // Permission prompts come to us as control requests.
            .args(["--permission-prompt-tool", "stdio"])
            .args(["--permission-mode", mode_flag(spec.options.mode)]);
        if spec.options.mode == ApprovalMode::Yolo {
            cmd.arg("--allow-dangerously-skip-permissions");
        }
        if let Some(model) = &spec.options.model {
            cmd.args(["--model", model]);
        }
        if let Some(effort) = spec.options.effort.and_then(effort_flag) {
            cmd.args(["--effort", effort]);
        }
        if let Some(id) = &spec.resume {
            cmd.args(["--resume", id]);
        }
        if !spec.instructions.trim().is_empty() {
            let path = temp.path().join("instructions.md");
            write_private(&path, &spec.instructions).map_err(prepare)?;
            cmd.arg("--append-system-prompt-file").arg(path);
        }
        if let Some(mcp) = &spec.mcp {
            let path = temp.path().join("mcp.json");
            write_private(&path, &mcp_config(mcp)).map_err(prepare)?;
            cmd.arg("--mcp-config").arg(path);
            // Our own tools ask for approval themselves, on the daemon's side.
            cmd.arg(format!("--allowedTools=mcp__{}", mcp.name));
        }

        let windows: Vec<(&str, String)> = if cfg!(windows) {
            WINDOWS_ENV
                .iter()
                .filter_map(|k| Some((*k, std::env::var(k).ok()?)))
                .collect()
        } else {
            Vec::new()
        };
        let mut extra = ENV.to_vec();
        extra.extend(windows.iter().map(|(k, v)| (*k, v.as_str())));
        cmd.current_dir(&spec.cwd)
            .env_clear()
            .envs(allowlisted_env(&extra))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Only a fallback (the runtime shutting down): see `stop`.
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| {
            failed(if e.kind() == std::io::ErrorKind::NotFound {
                format!(
                    "Claude Code is not installed ({} not found). Install it and run `claude auth login`.",
                    spec.command
                )
            } else {
                format!("could not start Claude Code: {e}")
            })
        })?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(failed("could not talk to Claude Code"));
        };
        let stderr = Arc::new(Mutex::new(String::new()));
        if let Some(pipe) = child.stderr.take() {
            tokio::spawn(keep_tail(pipe, stderr.clone()));
        }
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(write_lines(stdin, rx));
        Ok(Self {
            child,
            stdin: tx,
            lines: BufReader::new(stdout).lines(),
            stderr,
            _temp: temp,
        })
    }

    fn write(&self, frame: &Value, reply: Option<Reply>) {
        // A closed writer drops `reply`, which the caller reads as "no longer running".
        let _ = self.stdin.send((format!("{frame}\n"), reply));
    }

    /// The next JSON line; `None` once the CLI closed its output.
    async fn next(&mut self) -> Option<Value> {
        loop {
            let line = self.lines.next_line().await.ok()??;
            // Anything else (a hook or wrapper printing) is not part of the protocol.
            if let Ok(value) = serde_json::from_str(&line) {
                return Some(value);
            }
        }
    }

    /// Wait until the CLI is ready, which is also where a lost conversation shows. Returns what
    /// the conversation had used already, so that is not reported again.
    async fn handshake(&mut self, spec: &OpenSpec) -> Result<Option<Value>, WorkError> {
        let request = |id: &str, subtype: &str| json!({"type": "control_request", "request_id": id, "request": {"subtype": subtype}});
        self.write(&request("init", "initialize"), None);
        loop {
            let Some(event) = self.next().await else {
                return Err(self.startup_error(spec, None).await);
            };
            match event["type"].as_str() {
                Some("control_response") if event["response"]["request_id"] == "init" => {
                    if event["response"]["subtype"] != "success" {
                        return Err(failed(
                            "this Claude Code version is too old for wot. Run `claude update`.",
                        ));
                    }
                    break;
                }
                Some("result") if event["is_error"] == true => {
                    return Err(self.startup_error(spec, Some(&event)).await);
                }
                _ => {}
            }
        }
        if spec.resume.is_none() {
            return Ok(Some(json!({})));
        }
        self.write(&request("usage", "get_usage"), None);
        while let Some(event) = self.next().await {
            if event["type"] == "control_response" && event["response"]["request_id"] == "usage" {
                let usage = &event["response"]["response"]["session"]["model_usage"];
                return Ok(usage.is_object().then(|| usage.clone()));
            }
        }
        Err(self.startup_error(spec, None).await)
    }

    async fn startup_error(&mut self, spec: &OpenSpec, result: Option<&Value>) -> WorkError {
        let reason = match result {
            Some(result) => map::error_text(result),
            None => self.exit_reason().await,
        };
        let lost = result.is_some_and(|r| r["startup_failure_reason"] == "resume_target_not_found")
            || reason.contains("No conversation found");
        if lost && spec.resume.is_some() {
            WorkError::ResumeLost
        } else {
            failed(reason)
        }
    }

    async fn exit_reason(&mut self) -> String {
        let status = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
        let code = match status {
            Ok(Ok(s)) => s.code().map(|c| c.to_string()),
            _ => None,
        };
        let code = code.unwrap_or_else(|| "unknown".to_owned());
        let tail = self.stderr.lock().unwrap_or_else(PoisonError::into_inner);
        let detail: String = tail.trim().chars().take(500).collect();
        let sep = if detail.is_empty() { "" } else { ": " };
        format!("Claude Code exited (exit code {code}){sep}{detail}")
    }

    /// Serve the session until the process ends or the daemon lets go of it.
    async fn run(
        mut self,
        mut mapper: Mapper,
        mut inbox: mpsc::UnboundedReceiver<Cmd>,
        events: mpsc::Sender<AgentEvent>,
    ) {
        // Events queue here so a slow reader never keeps a command from being handled.
        let mut outbox = VecDeque::new();
        let mut waiting: HashMap<String, Reply> = HashMap::new();
        let mut requests = 0u64;
        let closed = loop {
            let mut out = Out::default();
            let mut reply = None;
            tokio::select! {
                event = self.next() => {
                    let Some(event) = event else { break None };
                    if event["type"] == "control_response" {
                        let response = &event["response"];
                        let id = response["request_id"].as_str().unwrap_or_default();
                        if let Some(reply) = waiting.remove(id) {
                            let _ = reply.send(match response["subtype"].as_str() {
                                Some("success") => Ok(()),
                                _ => Err(failed(response["error"].as_str().unwrap_or("Claude Code refused"))),
                            });
                        }
                    } else {
                        mapper.line(&event, &mut out);
                    }
                }
                command = inbox.recv() => match command {
                    None => break Some(None),
                    Some(Cmd::Close(done)) => break Some(Some(done)),
                    Some(Cmd::Send { content, delivery, reply: to }) => {
                        match mapper.send(content, delivery, &mut out) {
                            Ok(()) => reply = Some(to),
                            Err(e) => { let _ = to.send(Err(e)); }
                        }
                    }
                    Some(Cmd::Control { request, reply }) => {
                        requests += 1;
                        let id = format!("wot-{requests}");
                        out.frames.push(json!({"type": "control_request", "request_id": id, "request": request}));
                        waiting.insert(id, reply);
                    }
                    Some(Cmd::Mode(mode)) => mapper.set_mode(mode),
                    Some(Cmd::Interrupt(to)) => {
                        mapper.interrupt(&mut out);
                        reply = Some(to);
                    }
                    Some(Cmd::Permission { id, decision, reply: to }) => {
                        match mapper.permission(&id, decision, &mut out) {
                            Ok(()) => reply = Some(to),
                            Err(e) => { let _ = to.send(Err(e)); }
                        }
                    }
                    Some(Cmd::Question { id, answers, reply: to }) => {
                        match mapper.question(&id, answers, &mut out) {
                            Ok(()) => reply = Some(to),
                            Err(e) => { let _ = to.send(Err(e)); }
                        }
                    }
                },
                permit = events.reserve(), if !outbox.is_empty() => match permit {
                    Ok(permit) => if let Some(event) = outbox.pop_front() { permit.send(event) },
                    Err(_) => outbox.clear(),
                },
            }
            // The caller hears back once its last frame is written.
            let last = out.frames.len().saturating_sub(1);
            for (i, frame) in out.frames.iter().enumerate() {
                self.write(frame, if i == last { reply.take() } else { None });
            }
            if let Some(reply) = reply {
                let _ = reply.send(Ok(()));
            }
            outbox.extend(out.events);
        };
        match closed {
            Some(done) => {
                self.stop().await;
                if let Some(done) = done {
                    let _ = done.send(());
                }
            }
            None => {
                // Nothing more can be asked of it: fail callers at once.
                drop(inbox);
                drop(waiting);
                let mut out = Out::default();
                mapper.exited(self.exit_reason().await, &mut out);
                outbox.extend(out.events);
                for event in outbox {
                    if events.send(event).await.is_err() {
                        break;
                    }
                }
                self.stop().await;
            }
        }
    }

    /// Ask the CLI to end, which makes it stop the shells and servers it started, then insist.
    async fn stop(&mut self) {
        if let Some(pid) = self.child.id() {
            let pid = pid.to_string();
            let mut kill = if cfg!(windows) {
                let mut c = Command::new("taskkill");
                c.args(["/T", "/F", "/PID", &pid]);
                c
            } else {
                let mut c = Command::new("kill");
                c.args(["-TERM", &pid]);
                c
            };
            kill.stdout(Stdio::null()).stderr(Stdio::null());
            let _ = kill.status().await;
        }
        if tokio::time::timeout(EXIT_GRACE, self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
    }
}

async fn write_lines(mut stdin: ChildStdin, mut lines: mpsc::UnboundedReceiver<Line>) {
    while let Some((line, reply)) = lines.recv().await {
        let written = async {
            stdin.write_all(line.as_bytes()).await?;
            stdin.flush().await
        }
        .await;
        let ok = written.is_ok();
        if let Some(reply) = reply {
            let _ = reply.send(written.map_err(|e| failed(format!("Claude Code stopped: {e}"))));
        }
        if !ok {
            break;
        }
    }
}

/// The message as content blocks: text (which names every attachment) and the images themselves.
async fn content(text: &str, attachments: &[Attachment]) -> Result<Vec<Value>, WorkError> {
    let text = crate::attachments::with_note(text, attachments);
    let mut blocks = vec![json!({"type": "text", "text": text})];
    for a in attachments {
        let image = matches!(
            a.mime.as_str(),
            "image/png" | "image/jpeg" | "image/gif" | "image/webp"
        );
        if !image || a.size > MediaKind::Image.inline_cap() {
            continue;
        }
        let bytes = tokio::fs::read(&a.path)
            .await
            .map_err(|e| failed(format!("cannot read {}: {e}", a.name)))?;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        blocks.push(json!({"type": "image", "source": {"type": "base64", "media_type": a.mime, "data": data}}));
    }
    Ok(blocks)
}

fn mcp_config(mcp: &McpCommand) -> String {
    let env: serde_json::Map<String, Value> =
        mcp.env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    json!({"mcpServers": {&mcp.name: {
        "type": "stdio",
        "command": mcp.command,
        "args": mcp.args,
        "env": env,
        // A call may wait for the user's approval.
        "timeout": 86_400_000,
    }}})
    .to_string()
}

/// Write a file only this user can read.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
}

fn mode_flag(mode: ApprovalMode) -> &'static str {
    match mode {
        ApprovalMode::Ask => "default",
        ApprovalMode::Auto => "acceptEdits",
        ApprovalMode::Yolo => "bypassPermissions",
    }
}

fn effort_flag(effort: EffortChoice) -> Option<&'static str> {
    match effort {
        EffortChoice::Auto => None,
        EffortChoice::None | EffortChoice::Minimal | EffortChoice::Low => Some("low"),
        EffortChoice::Medium => Some("medium"),
        EffortChoice::High => Some("high"),
        EffortChoice::XHigh => Some("xhigh"),
        EffortChoice::Max => Some("max"),
    }
}

fn failed(message: impl Into<String>) -> WorkError {
    WorkError::Failed(message.into())
}

fn prepare(e: std::io::Error) -> WorkError {
    failed(format!("could not prepare Claude Code: {e}"))
}
