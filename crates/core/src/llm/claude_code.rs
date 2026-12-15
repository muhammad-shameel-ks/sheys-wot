//! Claude Code CLI backend.
//!
//! Uses the installed `claude` executable and its own sign-in (Claude Pro/Max or a
//! setup token) as the model. The daemon keeps the conversation, tools, approvals and
//! memory: the CLI runs with its built-in tools and settings turned off, answers one
//! model turn, and returns tool-use blocks through the existing `LlmEvent` stream.
//! A tiny read-only stdio MCP server (`wotd --mcp-inventory`) shows the CLI the tool
//! list without ever running a tool; every call comes back to our agent loop.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use super::cli_process::{TempDir, allowlisted_env};
use super::{ChatMessage, ChatRequest, LlmBackend, LlmError, LlmEvent, LlmStream, TokenUsage};

pub const TOOL_SERVER: &str = "wot";
pub const TOOL_PREFIX: &str = "mcp__wot__";

/// Curated models offered by the settings picker (aliases `claude --model` accepts).
pub const MODELS: &[&str] = &["sonnet", "opus", "fable"];

const BRIDGE_ENV: &[(&str, &str)] = &[
    ("DISABLE_AUTOUPDATER", "1"),
    ("DISABLE_AUTO_COMPACT", "1"),
    ("DISABLE_COMPACT", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("ENABLE_TOOL_SEARCH", "false"),
];

pub struct ClaudeCodeBackend {
    command: String,
}

impl ClaudeCodeBackend {
    pub fn new() -> Self {
        Self {
            command: std::env::var("WOT_CLAUDE_BIN")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "claude".to_owned()),
        }
    }

    #[cfg(test)]
    fn with_command(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
        }
    }

    async fn start(&self, req: &ChatRequest) -> Result<LlmStream, LlmError> {
        let offered: HashSet<String> = req.tools.iter().map(|t| t.name.clone()).collect();
        let (system, frames) = build_frames(&req.messages)?;
        let manifest = json!({
            "tools": req.tools.iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": t.parameters,
            })).collect::<Vec<_>>()
        });

        let temp = TempDir::new("wot-claude-").map_err(io_llm)?;
        let cwd = temp.path().join("cwd");
        std::fs::create_dir_all(&cwd).map_err(io_llm)?;

        let system_file = if !system.trim().is_empty() {
            let p = temp.path().join("system.txt");
            std::fs::write(&p, &system).map_err(io_llm)?;
            Some(p)
        } else {
            None
        };
        let mcp_config = if !req.tools.is_empty() {
            let manifest_path = temp.path().join("tools.json");
            std::fs::write(&manifest_path, manifest.to_string()).map_err(io_llm)?;
            let config_path = temp.path().join("mcp.json");
            let config = json!({
                "mcpServers": {
                    TOOL_SERVER: {
                        "type": "stdio",
                        "command": inventory_command(),
                        "args": ["--mcp-inventory", manifest_path],
                    }
                }
            });
            std::fs::write(&config_path, config.to_string()).map_err(io_llm)?;
            Some(config_path)
        } else {
            None
        };

        let model = req.model.trim();
        let model = if model.is_empty() { "sonnet" } else { model };
        let mut cmd = Command::new(&self.command);
        cmd.arg("-p")
            .arg("--input-format")
            .arg("stream-json")
            .arg("--output-format")
            .arg("stream-json")
            .arg("--verbose")
            .arg("--include-partial-messages")
            .arg("--model")
            .arg(model)
            .arg("--tools")
            .arg("")
            .arg("--strict-mcp-config")
            .arg("--setting-sources")
            .arg("")
            .arg("--permission-mode")
            .arg("dontAsk")
            .arg("--max-turns")
            .arg("1")
            .arg("--disable-slash-commands")
            .arg("--no-session-persistence");
        if let Some(p) = &system_file {
            cmd.arg("--system-prompt-file").arg(p);
        }
        if let Some(p) = &mcp_config {
            cmd.arg("--mcp-config").arg(p);
        }
        if let Some(effort) = effort_flag(req.reasoning_effort) {
            cmd.arg("--effort").arg(effort);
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
            if e.kind() == std::io::ErrorKind::NotFound {
                LlmError::Api(format!(
                    "Claude Code is not installed ({} not found). Install it and run `claude auth login`.",
                    self.command
                ))
            } else {
                LlmError::Api(format!("could not start Claude Code: {e}"))
            }
        })?;

        let mut stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (tx, rx) = mpsc::channel(64);
        let expect_tools = !req.tools.is_empty();
        tokio::spawn(async move {
            let _temp = temp;
            let stderr_tail = Arc::new(Mutex::new(String::new()));
            let stderr_task = stderr.map(|stderr| {
                let tail = stderr_tail.clone();
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let mut buf = tail.lock().expect("stderr tail poisoned");
                        buf.push_str(&line);
                        buf.push('\n');
                        if buf.len() > 4_000 {
                            let keep = buf.len() - 2_000;
                            let start = buf
                                .char_indices()
                                .find(|(i, _)| *i >= keep)
                                .map(|(i, _)| i)
                                .unwrap_or(0);
                            buf.drain(..start);
                        }
                    }
                })
            });

            let mut parser = StreamParser::new(offered, expect_tools);
            let mut failed = false;
            let mut frame_idx = 0usize;
            let mut pending_ack = false;
            let mut input_open = true;

            if let Some(stdout) = stdout {
                let mut lines = BufReader::new(stdout).lines();
                loop {
                    // Write history frames one at a time: a `shouldQuery:false` frame must
                    // be acknowledged with an empty result before the next frame is sent.
                    while input_open && !pending_ack && frame_idx < frames.len() {
                        let frame = &frames[frame_idx];
                        let is_ack =
                            frame.get("shouldQuery").and_then(Value::as_bool) == Some(false);
                        if let Some(s) = stdin.as_mut() {
                            let mut line = frame.to_string();
                            line.push('\n');
                            if s.write_all(line.as_bytes()).await.is_err() {
                                stdin = None;
                                input_open = false;
                                break;
                            }
                            let _ = s.flush().await;
                        }
                        frame_idx += 1;
                        if is_ack {
                            pending_ack = true;
                        }
                    }
                    if input_open && frame_idx >= frames.len() {
                        if let Some(mut s) = stdin.take() {
                            let _ = s.shutdown().await;
                        }
                        input_open = false;
                    }

                    let line = tokio::select! {
                        _ = tx.closed() => {
                            let _ = child.kill().await;
                            failed = true;
                            break;
                        }
                        line = lines.next_line() => line,
                    };
                    let line = match line {
                        Ok(Some(l)) => l,
                        Ok(None) => {
                            if pending_ack || frame_idx < frames.len() || input_open {
                                let _ = tx
                                    .send(Err(LlmError::Api(
                                        "Claude Code exited while loading the conversation"
                                            .to_owned(),
                                    )))
                                    .await;
                                failed = true;
                            }
                            break;
                        }
                        Err(e) => {
                            let _ = tx
                                .send(Err(LlmError::Api(format!(
                                    "reading Claude Code output: {e}"
                                ))))
                                .await;
                            failed = true;
                            break;
                        }
                    };
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let event: Value = match serde_json::from_str(line) {
                        Ok(v) => v,
                        Err(_) => {
                            let snippet: String = line.chars().take(200).collect();
                            let _ = tx
                                .send(Err(LlmError::Api(format!(
                                    "Claude Code printed non-JSON output: {snippet}"
                                ))))
                                .await;
                            failed = true;
                            break;
                        }
                    };
                    if pending_ack {
                        if event.get("type").and_then(Value::as_str) == Some("result") {
                            let empty = event.get("num_turns").and_then(Value::as_u64) == Some(0)
                                && event.get("is_error").and_then(Value::as_bool) != Some(true);
                            if !empty {
                                let _ = tx
                                    .send(Err(LlmError::Api(
                                        "This Claude Code version cannot load conversation history. Run `claude update`."
                                            .to_owned(),
                                    )))
                                    .await;
                                failed = true;
                                break;
                            }
                            pending_ack = false;
                            continue;
                        }
                        if event.get("type").and_then(Value::as_str) != Some("system") {
                            continue;
                        }
                    }
                    match parser.push(&event) {
                        Ok(events) => {
                            for ev in events {
                                if tx.send(Ok(ev)).await.is_err() {
                                    let _ = child.kill().await;
                                    failed = true;
                                    break;
                                }
                            }
                            if failed {
                                break;
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e)).await;
                            failed = true;
                            break;
                        }
                    }
                }
            }
            if failed {
                let _ = child.kill().await;
            }
            let status = child.wait().await.ok();
            if let Some(t) = stderr_task {
                let _ = t.await;
            }
            if failed {
                return;
            }
            let tail = stderr_tail
                .lock()
                .expect("stderr tail poisoned")
                .trim()
                .to_owned();
            match parser.finish(status, &tail) {
                Ok(events) => {
                    for ev in events {
                        if tx.send(Ok(ev)).await.is_err() {
                            return;
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                }
            }
        });
        Ok(rx)
    }
}

impl Default for ClaudeCodeBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmBackend for ClaudeCodeBackend {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        _session_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(self.start(req))
    }
}

fn io_llm(e: std::io::Error) -> LlmError {
    LlmError::Api(format!("preparing Claude Code request: {e}"))
}

fn inventory_command() -> String {
    if let Ok(bin) = std::env::var("WOTD_BIN")
        && !bin.trim().is_empty()
    {
        return bin;
    }
    if let Ok(exe) = std::env::current_exe() {
        let name = exe.file_name().and_then(|s| s.to_str()).unwrap_or_default();
        if name == "wotd" || name.starts_with("wotd-") {
            return exe.to_string_lossy().into_owned();
        }
    }
    "wotd".to_owned()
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
                for image in message.images.iter() {
                    blocks.push(json!({
                        "type": "image",
                        "source": {"type": "base64", "media_type": "image/png", "data": image},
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
    stop_reason: Option<String>,
    input_tokens: u64,
    output_tokens: u64,
    cache_read: u64,
    cache_creation: u64,
}

impl StreamParser {
    fn new(offered: HashSet<String>, expect_tools: bool) -> Self {
        Self {
            offered,
            expect_tools,
            ..Self::default()
        }
    }

    fn apply_usage(&mut self, u: &Value) {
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
                if let Some(u) = event.get("usage") {
                    self.apply_usage(u);
                }
                if event.get("is_error").and_then(Value::as_bool) == Some(true) {
                    let subtype = event.get("subtype").and_then(Value::as_str).unwrap_or("");
                    let turn_limit = self.saw_tool && subtype == "error_max_turns";
                    if !turn_limit {
                        return Err(cli_error(event, None));
                    }
                }
            }
            _ => {}
        }
        Ok(out)
    }

    fn finish(
        &mut self,
        status: Option<std::process::ExitStatus>,
        stderr_tail: &str,
    ) -> Result<Vec<LlmEvent>, LlmError> {
        if !self.saw_result && !self.saw_output {
            let code = status
                .and_then(|s| s.code())
                .map(|c| c.to_string())
                .unwrap_or_else(|| "unknown".to_owned());
            let detail = if stderr_tail.is_empty() {
                String::new()
            } else {
                format!(": {}", stderr_tail.chars().take(500).collect::<String>())
            };
            return Err(LlmError::Api(format!(
                "Claude Code exited without a reply (exit code {code}){detail}"
            )));
        }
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
        Ok(out)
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

/// Read-only stdio MCP server used only to show our tools to Claude Code. It lists the
/// manifest and refuses every call, because the daemon's agent loop runs tools itself.
pub fn run_mcp_inventory(manifest_path: &Path) -> std::io::Result<()> {
    let raw = std::fs::read_to_string(manifest_path)?;
    let manifest: Value = serde_json::from_str(&raw)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tools = manifest.get("tools").cloned().unwrap_or(manifest);
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = request.get("id").cloned() else {
            continue; // notification
        };
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": TOOL_SERVER, "version": "1"},
                }
            }),
            "tools/list" => json!({"jsonrpc": "2.0", "id": id, "result": {"tools": tools}}),
            "tools/call" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {"isError": true, "content": [{"type": "text", "text": "wot runs its tools itself."}]}
            }),
            "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": -32601, "message": "Method not found"}
            }),
        };
        serde_json::to_writer(&mut stdout, &response)?;
        stdout.write_all(b"\n")?;
        stdout.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{FunctionCall, ToolCallMsg, ToolSpec};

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
    fn parser_streams_text_tool_and_usage_and_tolerates_tool_turn_limit() {
        let offered: HashSet<String> = ["bash".to_string()].into_iter().collect();
        let mut p = StreamParser::new(offered, true);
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
            json!({"type":"result","subtype":"error_max_turns","is_error":true,"result":"max turns","usage":{"input_tokens":5,"output_tokens":7,"cache_read_input_tokens":2}}),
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
        let tail = p.finish(None, "").unwrap();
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
        let mut p = StreamParser::new(offered, false);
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
        let mut p = StreamParser::new(HashSet::new(), false);
        let init = json!({"type":"system","subtype":"init","tools":["Bash"]});
        assert!(matches!(p.push(&init), Err(LlmError::Api(msg)) if msg.contains("Bash")));

        let mut p = StreamParser::new(HashSet::new(), false);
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
    fn backend_is_constructible_with_custom_command() {
        let b = ClaudeCodeBackend::with_command("claude");
        assert_eq!(b.command, "claude");
        let _ = ToolSpec {
            name: "x".into(),
            description: "d".into(),
            parameters: json!({}),
        };
    }
}
