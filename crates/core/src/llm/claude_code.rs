//! Claude Code CLI backend.
//!
//! Uses the installed `claude` executable and its own sign-in (Claude Pro/Max or a
//! setup token) as the model. The daemon keeps the conversation, tools, approvals and
//! memory: the CLI runs with its built-in tools and settings turned off, answers one
//! model message at a time, and returns tool-use blocks through the existing `LlmEvent`
//! stream. The process stays open between steps, so a step does not start a CLI or replay
//! the history; tool calls come back to our agent loop over the same pipes.

use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc;

use super::cli_process::{TempDir, allowlisted_env};
use super::live::{Pool, Seen};
use super::{ChatMessage, ChatRequest, LlmBackend, LlmError, LlmEvent, LlmStream, TokenUsage};

pub const TOOL_SERVER: &str = "wot";
pub const TOOL_PREFIX: &str = "mcp__wot__";

/// Curated models offered by the settings picker (aliases `claude --model` accepts).
pub const MODELS: &[&str] = &["sonnet", "opus", "haiku", "fable"];

const BRIDGE_ENV: &[(&str, &str)] = &[
    ("DISABLE_AUTOUPDATER", "1"),
    ("DISABLE_AUTO_COMPACT", "1"),
    ("DISABLE_COMPACT", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("ENABLE_TOOL_SEARCH", "false"),
    // A tool call may wait for the user's approval.
    ("MCP_TOOL_TIMEOUT", "86400000"),
];

/// One running `claude` process: the CLI keeps the conversation, our loop runs the tools.
///
/// The CLI asks for each tool through an in-process MCP server spoken over the same pipes. Such a
/// call stays unanswered while our agent loop runs the tool (with approvals, however long they
/// take); the next request brings the result and the CLI goes on where it stopped.
pub struct Conversation {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    stderr: Arc<Mutex<String>>,
    seen: Seen,
    tools: Value,
    offered: HashSet<String>,
    /// Tool calls the CLI waits on: (tool use id, control request id, JSON-RPC id).
    waiting: Vec<(String, Value, Value)>,
    results: HashMap<String, String>,
    _temp: TempDir,
}

/// Idle conversations, shared by every backend the daemon creates.
#[derive(Clone, Default)]
pub struct Conversations(Pool<Conversation>);

pub struct ClaudeCodeBackend {
    command: String,
    open: Conversations,
}

impl ClaudeCodeBackend {
    /// `command`: the executable to run (see `agents::locate`).
    pub fn new(command: impl Into<String>, open: Conversations) -> Self {
        Self {
            command: command.into(),
            open,
        }
    }

    async fn start(&self, req: &ChatRequest, session: Option<&str>) -> Result<LlmStream, LlmError> {
        // Requests without tools are one-off side jobs (summaries, reviews): nothing to keep.
        let key = session.filter(|_| !req.tools.is_empty()).map(str::to_owned);
        let kept = key.as_deref().and_then(|k| self.open.0.take(k));
        let (mut conversation, frames) = match kept.and_then(|c| c.resume(&self.command, req)) {
            Some(resumed) => resumed,
            None => Conversation::open(&self.command, req)?,
        };
        let pool = self.open.0.clone();
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(async move {
            let done = tokio::select! {
                done = conversation.step(&frames, &tx) => done,
                // Stopped by the user: dropping the conversation kills the process.
                () = tx.closed() => return,
            };
            match (done, key) {
                // Kept before `tx` closes: the next step starts when this stream ends.
                (Ok(true), Some(key)) => pool.put(&key, conversation),
                (Ok(_), _) => {}
                (Err(e), _) => {
                    let _ = tx.send(Err(e)).await;
                }
            }
        });
        Ok(rx)
    }
}

impl LlmBackend for ClaudeCodeBackend {
    fn media_support(&self) -> super::media::MediaSupport {
        super::media::MediaSupport::ImagesOnly
    }

    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        session_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(self.start(req, session_id))
    }
}

impl Conversation {
    /// Start a process and the frames that give it the whole conversation.
    fn open(command: &str, req: &ChatRequest) -> Result<(Self, Vec<Value>), LlmError> {
        let (system, history) = build_frames(&req.messages)?;
        let temp = TempDir::new("wot-claude-").map_err(io_llm)?;
        let cwd = temp.path().join("cwd");
        std::fs::create_dir_all(&cwd).map_err(io_llm)?;

        let model = match req.model.trim() {
            "" => "sonnet",
            m => m,
        };
        let mut cmd = Command::new(command);
        cmd.args(["-p", "--input-format", "stream-json"])
            .args(["--output-format", "stream-json"])
            .args(["--verbose", "--include-partial-messages"])
            .args(["--model", model])
            .args(["--tools", "", "--strict-mcp-config"])
            .args(["--setting-sources", ""])
            .args(["--permission-mode", "dontAsk"])
            .args(["--disable-slash-commands", "--no-session-persistence"]);
        if !system.trim().is_empty() {
            let path = temp.path().join("system.txt");
            std::fs::write(&path, &system).map_err(io_llm)?;
            cmd.arg("--system-prompt-file").arg(path);
        }
        let mut frames = Vec::with_capacity(history.len() + 1);
        if !req.tools.is_empty() {
            let config = json!({"mcpServers": {TOOL_SERVER: {"type": "sdk", "name": TOOL_SERVER}}});
            // Only our own server: every call still goes through wot's approvals.
            cmd.arg("--mcp-config")
                .arg(config.to_string())
                .args(["--allowedTools", "mcp__wot"]);
            frames.push(json!({
                "type": "control_request",
                "request_id": "wot-init",
                "request": {"subtype": "initialize", "sdkMcpServers": [TOOL_SERVER]},
            }));
        }
        frames.extend(history);
        if let Some(effort) = effort_flag(req.reasoning_effort) {
            cmd.args(["--effort", effort]);
        }

        let mut extra = BRIDGE_ENV.to_vec();
        let max_tokens;
        if let Some(n) = req.max_tokens {
            max_tokens = n.to_string();
            extra.push(("CLAUDE_CODE_MAX_OUTPUT_TOKENS", &max_tokens));
        }
        cmd.current_dir(&cwd)
            .env_clear()
            .envs(allowlisted_env(&extra))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| {
            LlmError::Api(if e.kind() == std::io::ErrorKind::NotFound {
                format!("Claude Code is not installed ({command} not found). Install it and run `claude auth login`.")
            } else {
                format!("could not start Claude Code: {e}")
            })
        })?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(LlmError::Api("could not talk to Claude Code".to_owned()));
        };
        let stderr = Arc::new(Mutex::new(String::new()));
        if let Some(pipe) = child.stderr.take() {
            tokio::spawn(keep_tail(pipe, stderr.clone()));
        }
        let tools = req
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "inputSchema": t.parameters}))
            .collect();
        let conversation = Self {
            child,
            stdin,
            lines: BufReader::new(stdout).lines(),
            stderr,
            seen: Seen::new(command, req),
            tools,
            offered: req.tools.iter().map(|t| t.name.clone()).collect(),
            waiting: Vec::new(),
            results: HashMap::new(),
            _temp: temp,
        };
        Ok((conversation, frames))
    }

    /// This conversation with what `req` adds to it, or `None` when it cannot go on from here.
    fn resume(mut self, command: &str, req: &ChatRequest) -> Option<(Self, Vec<Value>)> {
        if !matches!(self.child.try_wait(), Ok(None)) {
            return None;
        }
        let added = self.seen.new_messages(command, req)?;
        let mut frames = Vec::new();
        if self.seen.calls.is_empty() {
            frames = build_frames(added).ok()?.1;
        } else {
            // A message next to the results (steering) cannot be slipped into the CLI's own turn.
            for m in added {
                let id = m.tool_call_id.clone().filter(|_| m.role == "tool")?;
                self.results
                    .insert(id, m.content.clone().unwrap_or_default());
            }
            if !self.seen.calls.iter().all(|c| self.results.contains_key(c)) {
                return None;
            }
            for (call, request, rpc) in std::mem::take(&mut self.waiting) {
                let result = tool_result(self.results.remove(&call)?);
                frames.push(mcp_reply(&request, &rpc, result));
            }
        }
        self.seen = Seen::new(command, req);
        Some((self, frames))
    }

    async fn write(&mut self, frame: &Value) -> std::io::Result<()> {
        let mut line = frame.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.flush().await
    }

    /// Send `frames` and stream one model message. `true`: the process can take the next step.
    async fn step(
        &mut self,
        frames: &[Value],
        tx: &mpsc::Sender<Result<LlmEvent, LlmError>>,
    ) -> Result<bool, LlmError> {
        let mut parser = StreamParser::new(self.offered.clone());
        let mut frames = frames.iter();
        // A history frame (`shouldQuery:false`) is confirmed with an empty result before the next.
        let mut confirming = false;
        while !parser.message_done {
            while !confirming && let Some(frame) = frames.next() {
                if self.write(frame).await.is_err() {
                    return Err(self.exited().await);
                }
                confirming = frame.get("shouldQuery").and_then(Value::as_bool) == Some(false);
            }
            let line = match self.lines.next_line().await {
                Ok(Some(l)) => l,
                Ok(None) => return Err(self.exited().await),
                Err(e) => {
                    return Err(LlmError::Api(format!("reading Claude Code output: {e}")));
                }
            };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let event: Value = serde_json::from_str(line).map_err(|_| {
                let snippet: String = line.chars().take(200).collect();
                LlmError::Api(format!("Claude Code printed non-JSON output: {snippet}"))
            })?;
            match event.get("type").and_then(Value::as_str).unwrap_or("") {
                "control_request" => {
                    let is_call = self.control(&event).await?;
                    // Without partial messages nothing else marks the end of the message.
                    if is_call && parser.saw_tool && !parser.streamed_content {
                        break;
                    }
                    continue;
                }
                "control_response" => {
                    if event.pointer("/response/subtype").and_then(Value::as_str) == Some("error") {
                        return Err(LlmError::Api(
                            "This Claude Code version cannot use wot's tools. Run `claude update`."
                                .to_owned(),
                        ));
                    }
                    continue;
                }
                "result" if confirming => {
                    let empty = event.get("num_turns").and_then(Value::as_u64) == Some(0)
                        && event.get("is_error").and_then(Value::as_bool) != Some(true);
                    if !empty {
                        return Err(LlmError::Api(
                            "This Claude Code version cannot load conversation history. Run `claude update`."
                                .to_owned(),
                        ));
                    }
                    confirming = false;
                    continue;
                }
                kind if confirming && kind != "system" => continue,
                _ => {}
            }
            for ev in parser.push(&event)? {
                self.seen.note(&ev);
                let _ = tx.send(Ok(ev)).await;
            }
        }
        for ev in parser.finish() {
            let _ = tx.send(Ok(ev)).await;
        }
        // After e.g. a length stop the CLI may go on by itself; our loop decides that.
        Ok(parser.saw_tool || parser.saw_result)
    }

    /// Answer the CLI's side requests. `true` for a tool call, which is answered when our loop
    /// has the result.
    async fn control(&mut self, event: &Value) -> Result<bool, LlmError> {
        let request = event.get("request_id").cloned().unwrap_or(Value::Null);
        let message = event.pointer("/request/message");
        let method = message
            .and_then(|m| m.get("method"))
            .and_then(Value::as_str);
        let rpc = message.and_then(|m| m.get("id")).cloned();
        let mut is_call = false;
        let reply = match method {
            None => json!({
                "type": "control_response",
                "response": {"subtype": "error", "request_id": request, "error": "Not supported"},
            }),
            Some("tools/call") => {
                is_call = true;
                let rpc = rpc.unwrap_or(Value::Null);
                let call = message
                    .and_then(|m| m.pointer("/params/_meta/claudecode~1toolUseId"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        LlmError::Api(
                            "This Claude Code version is too old for wot. Run `claude update`."
                                .to_owned(),
                        )
                    })?
                    .to_owned();
                match self.results.remove(&call) {
                    Some(result) => mcp_reply(&request, &rpc, tool_result(result)),
                    None => {
                        self.waiting.push((call, request, rpc));
                        return Ok(true);
                    }
                }
            }
            Some(method) => {
                let result = match method {
                    "initialize" => json!({
                        "protocolVersion": message
                            .and_then(|m| m.pointer("/params/protocolVersion"))
                            .and_then(Value::as_str)
                            .unwrap_or("2025-06-18"),
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": TOOL_SERVER, "version": "1"},
                    }),
                    "tools/list" => json!({"tools": self.tools}),
                    _ => json!({}),
                };
                mcp_reply(&request, &rpc.unwrap_or(json!(0)), result)
            }
        };
        if self.write(&reply).await.is_err() {
            return Err(self.exited().await);
        }
        Ok(is_call)
    }

    /// The process closed its pipes: say why.
    async fn exited(&mut self) -> LlmError {
        let status = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
        let code = match status {
            Ok(Ok(s)) => s.code().map(|c| c.to_string()),
            _ => None,
        };
        let code = code.unwrap_or_else(|| "unknown".to_owned());
        let tail = self.stderr.lock().unwrap_or_else(PoisonError::into_inner);
        let detail: String = tail.trim().chars().take(500).collect();
        let sep = if detail.is_empty() { "" } else { ": " };
        LlmError::Api(format!(
            "Claude Code exited without a reply (exit code {code}){sep}{detail}"
        ))
    }
}

fn tool_result(text: String) -> Value {
    json!({"content": [{"type": "text", "text": text}]})
}

fn mcp_reply(request: &Value, rpc: &Value, result: Value) -> Value {
    json!({
        "type": "control_response",
        "response": {
            "subtype": "success",
            "request_id": request,
            "response": {"mcp_response": {"jsonrpc": "2.0", "id": rpc, "result": result}},
        },
    })
}

/// Keep the last couple of KB the CLI wrote to stderr, for error messages.
pub(crate) async fn keep_tail(pipe: ChildStderr, tail: Arc<Mutex<String>>) {
    let mut lines = BufReader::new(pipe).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let mut buf = tail.lock().unwrap_or_else(PoisonError::into_inner);
        buf.push_str(&line);
        buf.push('\n');
        if buf.len() > 4_000 {
            let start = buf.ceil_char_boundary(buf.len() - 2_000);
            buf.drain(..start);
        }
    }
}

fn io_llm(e: std::io::Error) -> LlmError {
    LlmError::Api(format!("preparing Claude Code request: {e}"))
}

fn effort_flag(effort: Option<super::Effort>) -> Option<&'static str> {
    match effort? {
        super::Effort::None | super::Effort::Minimal | super::Effort::Low => Some("low"),
        super::Effort::Medium => Some("medium"),
        super::Effort::High => Some("high"),
        super::Effort::XHigh => Some("xhigh"),
        super::Effort::Max => Some("max"),
    }
}

fn text_blocks_append(content: Option<&str>, blocks: &mut Vec<Value>) {
    if let Some(text) = content
        && !text.is_empty()
    {
        blocks.push(json!({"type": "text", "text": text}));
    }
}

/// Convert the provider-neutral conversation into Claude Code stream-json input frames:
/// the system prompt separately, each tool call renamed to our inventory MCP server, and
/// earlier user frames marked `shouldQuery:false` so only the last message asks the model.
pub(crate) fn build_frames(messages: &[ChatMessage]) -> Result<(String, Vec<Value>), LlmError> {
    let mut system_parts = Vec::new();
    let mut frames: Vec<Value> = Vec::new();
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut next_id = 0u32;

    let map_id = |orig: &str, ids: &mut HashMap<String, String>, next: &mut u32| -> String {
        if let Some(existing) = ids.get(orig) {
            return existing.clone();
        }
        let mapped = format!("toolu_wot_{}", *next);
        *next += 1;
        ids.insert(orig.to_string(), mapped.clone());
        mapped
    };
    let add_user = |blocks: Vec<Value>, frames: &mut Vec<Value>| {
        if blocks.is_empty() {
            return;
        }
        if let Some(last) = frames.last_mut()
            && last.get("type").and_then(Value::as_str) == Some("user")
            && let Some(content) = last
                .get_mut("message")
                .and_then(|m| m.get_mut("content"))
                .and_then(Value::as_array_mut)
        {
            content.extend(blocks);
            return;
        }
        frames.push(json!({
            "type": "user",
            "message": {"role": "user", "content": blocks},
        }));
    };

    for message in messages {
        match message.role {
            "system" => {
                if let Some(text) = &message.content
                    && !text.trim().is_empty()
                {
                    system_parts.push(text.clone());
                }
            }
            "user" => {
                let mut blocks = Vec::new();
                text_blocks_append(message.content.as_deref(), &mut blocks);
                // Anthropic image blocks take PNG, JPEG, GIF and WebP; anything else reaches the
                // model by path (the prompt note says so).
                for image in message.media.iter().filter(|m| {
                    matches!(
                        m.mime.as_str(),
                        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
                    )
                }) {
                    blocks.push(json!({
                        "type": "image",
                        "source": {"type": "base64", "media_type": image.mime, "data": image.data.as_str()},
                    }));
                }
                add_user(blocks, &mut frames);
            }
            "assistant" => {
                let mut blocks = Vec::new();
                text_blocks_append(message.content.as_deref(), &mut blocks);
                if let Some(calls) = &message.tool_calls {
                    for call in calls {
                        let mapped = map_id(&call.id, &mut ids, &mut next_id);
                        let input = match serde_json::from_str::<Value>(&call.function.arguments) {
                            Ok(Value::Object(map)) => Value::Object(map),
                            Ok(other) => json!({"value": other}),
                            Err(_) => json!({"raw": call.function.arguments}),
                        };
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": mapped,
                            "name": format!("{TOOL_PREFIX}{}", call.function.name),
                            "input": input,
                        }));
                    }
                }
                if !blocks.is_empty() {
                    frames.push(json!({
                        "type": "assistant",
                        "message": {"role": "assistant", "content": blocks},
                    }));
                }
            }
            "tool" => {
                let orig = message.tool_call_id.as_deref().unwrap_or("");
                let mapped = map_id(orig, &mut ids, &mut next_id);
                let text = message.content.as_deref().unwrap_or("");
                let block = if text.is_empty() {
                    json!({"type": "tool_result", "tool_use_id": mapped})
                } else {
                    json!({
                        "type": "tool_result",
                        "tool_use_id": mapped,
                        "content": [{"type": "text", "text": text}],
                    })
                };
                add_user(vec![block], &mut frames);
            }
            _ => {}
        }
    }

    let Some(last) = frames.last() else {
        return Err(LlmError::Api(
            "Claude Code requires at least one user message".to_owned(),
        ));
    };
    if last.get("type").and_then(Value::as_str) != Some("user") {
        return Err(LlmError::Api(
            "Claude Code can only answer a conversation that ends with a user message".to_owned(),
        ));
    }
    let last_index = frames.len() - 1;
    for (i, frame) in frames.iter_mut().enumerate() {
        if i < last_index && frame.get("type").and_then(Value::as_str) == Some("user") {
            frame["shouldQuery"] = Value::Bool(false);
        }
    }
    Ok((system_parts.join("\n\n"), frames))
}

#[derive(Default)]
struct StreamParser {
    offered: HashSet<String>,
    expect_tools: bool,
    saw_result: bool,
    saw_tool: bool,
    saw_output: bool,
    streamed_content: bool,
    /// The model message is complete (and, unless it ends in tool calls, so is the CLI's turn).
    message_done: bool,
    saw_usage: bool,
    stop_reason: Option<String>,
    input_tokens: u64,
    output_tokens: u64,
    cache_read: u64,
    cache_creation: u64,
}

impl StreamParser {
    fn new(offered: HashSet<String>) -> Self {
        Self {
            expect_tools: !offered.is_empty(),
            offered,
            ..Self::default()
        }
    }

    fn apply_usage(&mut self, u: &Value) {
        self.saw_usage = true;
        let n = |k: &str| u.get(k).and_then(Value::as_u64);
        if let Some(v) = n("input_tokens") {
            self.input_tokens = v;
        }
        if let Some(v) = n("output_tokens") {
            self.output_tokens = v;
        }
        if let Some(v) = n("cache_read_input_tokens") {
            self.cache_read = v;
        }
        if let Some(v) = n("cache_creation_input_tokens") {
            self.cache_creation = v;
        }
    }

    fn call_name(&self, raw: &str) -> String {
        let stripped = raw.strip_prefix(TOOL_PREFIX).unwrap_or(raw);
        if self.offered.contains(stripped) {
            stripped.to_owned()
        } else {
            raw.to_owned()
        }
    }

    fn push(&mut self, event: &Value) -> Result<Vec<LlmEvent>, LlmError> {
        let mut out = Vec::new();
        match event.get("type").and_then(Value::as_str).unwrap_or("") {
            "system" => {
                if event.get("subtype").and_then(Value::as_str) != Some("init") {
                    return Ok(out);
                }
                if let Some(tools) = event.get("tools").and_then(Value::as_array) {
                    for tool in tools {
                        let Some(name) = tool.as_str() else { continue };
                        if !name.starts_with(TOOL_PREFIX)
                            && name != "ListMcpResourcesTool"
                            && name != "ReadMcpResourceTool"
                        {
                            return Err(LlmError::Api(format!(
                                "Claude Code started with its own tools enabled: {name}"
                            )));
                        }
                    }
                }
                if self.expect_tools {
                    let connected = event
                        .get("mcp_servers")
                        .and_then(Value::as_array)
                        .and_then(|servers| {
                            servers.iter().find(|s| {
                                s.get("name").and_then(Value::as_str) == Some(TOOL_SERVER)
                            })
                        })
                        .and_then(|s| s.get("status").and_then(Value::as_str))
                        == Some("connected");
                    if !connected {
                        return Err(LlmError::Api(
                            "Claude Code could not load wot's tools".to_owned(),
                        ));
                    }
                }
            }
            "stream_event" => {
                let native = event.get("event").cloned().unwrap_or(Value::Null);
                match native.get("type").and_then(Value::as_str).unwrap_or("") {
                    "message_start" => {
                        self.streamed_content = true;
                        if let Some(u) = native.get("message").and_then(|m| m.get("usage")) {
                            self.apply_usage(u);
                        }
                    }
                    "content_block_start" => {
                        self.streamed_content = true;
                        let index = native.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
                        let Some(block) = native.get("content_block") else {
                            return Ok(out);
                        };
                        if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                            let raw = block.get("name").and_then(Value::as_str).unwrap_or("");
                            let name = self.call_name(raw);
                            self.saw_tool = true;
                            self.saw_output = true;
                            out.push(LlmEvent::ToolCallDelta {
                                index,
                                id: block.get("id").and_then(Value::as_str).map(str::to_owned),
                                name: Some(name),
                                arguments: None,
                            });
                        }
                    }
                    "content_block_delta" => {
                        let index = native.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
                        let delta = native.get("delta").cloned().unwrap_or(Value::Null);
                        match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                            "text_delta" => {
                                if let Some(text) = delta.get("text").and_then(Value::as_str)
                                    && !text.is_empty()
                                {
                                    self.streamed_content = true;
                                    self.saw_output = true;
                                    out.push(LlmEvent::TextDelta(text.to_owned()));
                                }
                            }
                            "thinking_delta" => {
                                if let Some(text) = delta.get("thinking").and_then(Value::as_str)
                                    && !text.is_empty()
                                {
                                    self.streamed_content = true;
                                    out.push(LlmEvent::ReasoningDelta(text.to_owned()));
                                }
                            }
                            "input_json_delta" => {
                                if let Some(part) =
                                    delta.get("partial_json").and_then(Value::as_str)
                                    && !part.is_empty()
                                {
                                    out.push(LlmEvent::ToolCallDelta {
                                        index,
                                        id: None,
                                        name: None,
                                        arguments: Some(part.to_owned()),
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                    "message_delta" => {
                        if let Some(u) = native.get("usage") {
                            self.apply_usage(u);
                        }
                        if let Some(reason) = native
                            .get("delta")
                            .and_then(|d| d.get("stop_reason"))
                            .and_then(Value::as_str)
                        {
                            self.stop_reason = Some(reason.to_owned());
                        }
                    }
                    // A plain end waits for the CLI's `result`; a tool call is answered by us.
                    "message_stop" => {
                        self.message_done = self.saw_tool
                            || !matches!(self.stop_reason.as_deref(), None | Some("end_turn"));
                    }
                    _ => {}
                }
            }
            "assistant" => {
                if let Some(err) = event
                    .get("error")
                    .filter(|v| !v.is_null())
                    .or_else(|| event.get("message").and_then(|m| m.get("error")))
                    .filter(|v| !v.is_null())
                {
                    return Err(cli_error(
                        err,
                        event.get("message").and_then(|m| m.get("content")),
                    ));
                }
                if let Some(u) = event.get("message").and_then(|m| m.get("usage")) {
                    self.apply_usage(u);
                }
                // Fallback when partial stream events were not emitted.
                if !self.streamed_content
                    && let Some(content) = event
                        .get("message")
                        .and_then(|m| m.get("content"))
                        .and_then(Value::as_array)
                {
                    for (pos, block) in content.iter().enumerate() {
                        match block.get("type").and_then(Value::as_str).unwrap_or("") {
                            "text" => {
                                if let Some(text) = block.get("text").and_then(Value::as_str)
                                    && !text.is_empty()
                                {
                                    self.saw_output = true;
                                    out.push(LlmEvent::TextDelta(text.to_owned()));
                                }
                            }
                            "thinking" => {
                                if let Some(text) = block.get("thinking").and_then(Value::as_str)
                                    && !text.is_empty()
                                {
                                    out.push(LlmEvent::ReasoningDelta(text.to_owned()));
                                }
                            }
                            "tool_use" => {
                                let raw = block.get("name").and_then(Value::as_str).unwrap_or("");
                                let name = self.call_name(raw);
                                let args = block
                                    .get("input")
                                    .cloned()
                                    .unwrap_or_else(|| json!({}))
                                    .to_string();
                                self.saw_tool = true;
                                self.saw_output = true;
                                out.push(LlmEvent::ToolCallDelta {
                                    index: pos as u32,
                                    id: block.get("id").and_then(Value::as_str).map(str::to_owned),
                                    name: Some(name),
                                    arguments: Some(args),
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
            "result" => {
                self.saw_result = true;
                self.message_done = true;
                // Adds up every message of the CLI's turn: only a fallback for this one's usage.
                if let Some(u) = event.get("usage").filter(|_| !self.saw_usage) {
                    self.apply_usage(u);
                }
                if event.get("is_error").and_then(Value::as_bool) == Some(true) {
                    return Err(cli_error(event, None));
                }
            }
            _ => {}
        }
        Ok(out)
    }

    fn finish(&self) -> Vec<LlmEvent> {
        let mut out = Vec::new();
        let input = self
            .input_tokens
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_creation);
        if input > 0 || self.output_tokens > 0 {
            out.push(LlmEvent::Usage(TokenUsage {
                input_tokens: input,
                output_tokens: self.output_tokens,
                cached_tokens: self.cache_read,
            }));
        }
        out.push(LlmEvent::Finish(if self.saw_tool {
            "tool_calls".to_owned()
        } else {
            self.stop_reason
                .clone()
                .unwrap_or_else(|| "stop".to_owned())
        }));
        out
    }
}

fn cli_error(err: &Value, content: Option<&Value>) -> LlmError {
    let detail = err
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            err.get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .or_else(|| err.get("result").and_then(Value::as_str).map(str::to_owned))
        .or_else(|| {
            err.get("errors").and_then(Value::as_array).map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
        })
        .or_else(|| content.map(value_text))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            err.get("subtype")
                .and_then(Value::as_str)
                .unwrap_or("unknown error")
                .to_owned()
        });
    let detail: String = detail.chars().take(2000).collect();
    let status = err
        .get("api_error_status")
        .or_else(|| err.get("status"))
        .and_then(Value::as_u64)
        .map(|n| n as u16)
        .or_else(|| {
            let lower = detail.to_ascii_lowercase();
            if lower.contains("rate limit") || lower.contains("429") {
                Some(429)
            } else if lower.contains("not logged in")
                || lower.contains("authentication")
                || lower.contains("401")
            {
                Some(401)
            } else {
                None
            }
        });
    match status {
        Some(s) if s >= 400 => LlmError::Status {
            status: s,
            body: detail,
        },
        _ => LlmError::Api(format!("Claude Code error: {detail}")),
    }
}

fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{FunctionCall, ToolCallMsg};

    #[test]
    fn frames_map_history_tools_and_results() {
        let messages = vec![
            ChatMessage::system("sys one"),
            ChatMessage::system("sys two"),
            ChatMessage::user("hello"),
            ChatMessage::assistant_tool_calls(
                Some("calling".into()),
                vec![ToolCallMsg {
                    id: "call/1".into(),
                    kind: "function",
                    function: FunctionCall {
                        name: "bash".into(),
                        arguments: r#"{"command":"echo hi"}"#.into(),
                    },
                }],
            ),
            ChatMessage::tool_result("call/1", "hi\n"),
            ChatMessage::user("now answer"),
        ];
        let (system, frames) = build_frames(&messages).unwrap();
        assert_eq!(system, "sys one\n\nsys two");
        // The tool result and the following user message share one user frame.
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0]["type"], "user");
        assert_eq!(frames[1]["type"], "assistant");
        let tool_use = &frames[1]["message"]["content"][1];
        assert_eq!(tool_use["type"], "tool_use");
        assert_eq!(tool_use["name"], "mcp__wot__bash");
        let mapped = tool_use["id"].as_str().unwrap();
        assert_eq!(frames[2]["type"], "user");
        let result = &frames[2]["message"]["content"][0];
        assert_eq!(result["type"], "tool_result");
        assert_eq!(result["tool_use_id"], mapped);
        assert_eq!(result["content"][0]["text"], "hi\n");
        assert_eq!(frames[2]["message"]["content"][1]["text"], "now answer");
        // Earlier user frames never ask the model; the last frame does.
        assert_eq!(frames[0]["shouldQuery"], false);
        assert!(frames[2].get("shouldQuery").is_none());
    }

    #[test]
    fn earlier_user_frames_are_history_only() {
        let messages = vec![
            ChatMessage::user("first"),
            ChatMessage::assistant("reply"),
            ChatMessage::user("second"),
        ];
        let (_, frames) = build_frames(&messages).unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0]["shouldQuery"], false);
        assert!(frames[2].get("shouldQuery").is_none());
    }

    #[test]
    fn frames_require_user_ending() {
        let err =
            build_frames(&[ChatMessage::system("s"), ChatMessage::assistant("hi")]).unwrap_err();
        assert!(matches!(err, LlmError::Api(msg) if msg.contains("ends with a user")));
    }

    #[test]
    fn parser_streams_a_tool_message_and_its_own_usage() {
        let offered: HashSet<String> = ["bash".to_string()].into_iter().collect();
        let mut p = StreamParser::new(offered);
        let init = json!({
            "type":"system","subtype":"init",
            "tools":["mcp__wot__bash"],
            "mcp_servers":[{"name":"wot","status":"connected"}]
        });
        assert!(p.push(&init).unwrap().is_empty());
        let events: Vec<LlmEvent> = [
            json!({"type":"stream_event","event":{"type":"message_start","message":{"usage":{"input_tokens":5,"output_tokens":0,"cache_read_input_tokens":2}}}}),
            json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_1","name":"mcp__wot__bash","input":{}}}}),
            json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"command\":\"ls\"}"}}}),
            json!({"type":"stream_event","event":{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":7}}}),
            json!({"type":"stream_event","event":{"type":"message_stop"}}),
        ]
        .iter()
        .flat_map(|e| p.push(e).unwrap())
        .collect();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LlmEvent::ToolCallDelta { name: Some(n), .. } if n == "bash"))
        );
        assert!(events.iter().any(
            |e| matches!(e, LlmEvent::ToolCallDelta { arguments: Some(a), .. } if a.contains("ls"))
        ));
        assert!(p.message_done);
        let tail = p.finish();
        assert!(matches!(
            tail[0],
            LlmEvent::Usage(TokenUsage {
                input_tokens: 7,
                output_tokens: 7,
                cached_tokens: 2
            })
        ));
        assert!(matches!(&tail[1], LlmEvent::Finish(r) if r == "tool_calls"));
    }

    #[test]
    fn parser_falls_back_to_complete_assistant_message() {
        let offered: HashSet<String> = ["read".to_string()].into_iter().collect();
        let mut p = StreamParser::new(offered);
        let event = json!({
            "type":"assistant",
            "message":{
                "content":[
                    {"type":"text","text":"checking"},
                    {"type":"tool_use","id":"toolu_9","name":"mcp__wot__read","input":{"path":"a"}}
                ],
                "usage":{"input_tokens":10,"output_tokens":3}
            }
        });
        let events = p.push(&event).unwrap();
        assert!(matches!(&events[0], LlmEvent::TextDelta(t) if t == "checking"));
        assert!(matches!(&events[1], LlmEvent::ToolCallDelta { name: Some(n), .. } if n == "read"));
    }

    #[test]
    fn parser_rejects_builtin_tools_and_surfaces_cli_errors() {
        let mut p = StreamParser::new(HashSet::new());
        let init = json!({"type":"system","subtype":"init","tools":["Bash"]});
        assert!(matches!(p.push(&init), Err(LlmError::Api(msg)) if msg.contains("Bash")));

        let mut p = StreamParser::new(HashSet::new());
        let err = json!({
            "type":"result","is_error":true,"subtype":"error_during_execution",
            "api_error_status":429,"result":"rate limited"
        });
        assert!(matches!(
            p.push(&err),
            Err(LlmError::Status { status: 429, .. })
        ));
    }

    #[test]
    fn a_reply_waits_for_the_turn_result_and_keeps_its_own_usage() {
        let mut p = StreamParser::new(HashSet::new());
        let stream = |e: Value| json!({"type":"stream_event","event":e});
        for e in [
            json!({"type":"message_start","message":{"usage":{"input_tokens":5}}}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":7}}),
            json!({"type":"message_stop"}),
        ] {
            p.push(&stream(e)).unwrap();
        }
        assert!(!p.message_done);
        // The result adds up every step of the CLI's turn.
        p.push(&json!({"type":"result","is_error":false,"usage":{"input_tokens":900,"output_tokens":70}}))
            .unwrap();
        assert!(p.message_done);
        assert!(matches!(
            p.finish()[0],
            LlmEvent::Usage(TokenUsage {
                input_tokens: 5,
                output_tokens: 7,
                ..
            })
        ));
    }
}
