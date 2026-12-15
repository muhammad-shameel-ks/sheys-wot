//! OpenCode CLI backend.
//!
//! Drives the installed `opencode` executable with its own sign-in/plan (`opencode auth
//! login`), never an API key. OpenCode runs with all of its own tools, plugins, MCP
//! servers and instruction files disabled and answers one model turn; our daemon keeps
//! the conversation, tools, approvals and memory.
//!
//! OpenCode's CLI has no raw chat-completions surface, so this backend uses a strict
//! JSON tool protocol: the agent prompt carries the tool manifest and asks for one JSON
//! object (`{"reply": "...", "tool_calls": [...]}`), which is translated back into the
//! provider-neutral `LlmEvent` stream. Plain-text replies still pass through unchanged.

use std::collections::HashSet;
use std::process::Stdio;
use std::time::Duration;

use base64::Engine as _;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::process::Command;
use tokio::sync::mpsc;

use super::cli_process::{TempDir, allowlisted_env};
use super::prompt_protocol::{agent_prompt, format_transcript, reply_events, system_prompt};
use super::{ChatRequest, LlmBackend, LlmError, LlmEvent, LlmStream, TokenUsage};

pub struct OpenCodeBackend {
    command: String,
}

impl OpenCodeBackend {
    pub fn new() -> Self {
        Self {
            command: std::env::var("WOT_OPENCODE_BIN")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "opencode".to_owned()),
        }
    }

    async fn start(&self, req: &ChatRequest) -> Result<LlmStream, LlmError> {
        let system = system_prompt(&req.messages);
        let (transcript, images) = format_transcript(&req.messages);
        let prompt = agent_prompt(&system, &req.tools);
        let config = json!({
            "permission": {"*": "deny"},
            "agent": {
                "wot": {
                    "mode": "primary",
                    "prompt": prompt,
                    "permission": {"*": "deny"},
                }
            },
            "default_agent": "wot",
            "plugins": ["-opencode.tool.skill"],
            "share": "disabled",
            "autoupdate": false,
            "snapshot": false,
        });

        let temp = TempDir::new("wot-opencode-").map_err(io_llm)?;
        let cwd = temp.path().join("cwd");
        let config_dir = temp.path().join("config");
        let config_home = temp.path().join("config-home");
        for dir in [&cwd, &config_dir, &config_home] {
            std::fs::create_dir_all(dir).map_err(io_llm)?;
        }
        let config_path = temp.path().join("opencode.json");
        std::fs::write(&config_path, config.to_string()).map_err(io_llm)?;

        let mut image_files = Vec::new();
        for (i, image) in images.iter().enumerate() {
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(image) else {
                continue;
            };
            let path = temp.path().join(format!("image-{i}.png"));
            if std::fs::write(&path, bytes).is_ok() {
                image_files.push(path);
            }
        }

        let model = req.model.trim();
        let model = if model.is_empty() {
            crate::settings::OPENCODE_FALLBACK_MODEL
        } else {
            model
        };
        let config_path_s = config_path.to_string_lossy().into_owned();
        let config_dir_s = config_dir.to_string_lossy().into_owned();
        let config_home_s = config_home.to_string_lossy().into_owned();
        let extra = [
            ("OPENCODE_CONFIG", config_path_s.as_str()),
            ("OPENCODE_CONFIG_DIR", config_dir_s.as_str()),
            ("XDG_CONFIG_HOME", config_home_s.as_str()),
            ("OPENCODE_DISABLE_PROJECT_CONFIG", "1"),
            ("OPENCODE_DISABLE_CLAUDE_CODE", "1"),
            ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
        ];
        let env = allowlisted_env(&extra);

        let mut cmd = Command::new(&self.command);
        cmd.arg("run")
            .arg("--standalone")
            .arg("--format")
            .arg("json")
            .arg("--agent")
            .arg("wot")
            .arg("--model")
            .arg(model);
        for file in &image_files {
            cmd.arg("--file").arg(file);
        }
        let full_prompt = if transcript.trim().is_empty() {
            "Continue the conversation.".to_owned()
        } else {
            format!("{transcript}\n\nRespond to the final message using the JSON tool protocol.")
        };
        cmd.arg(full_prompt)
            .current_dir(&cwd)
            .env_clear()
            .envs(env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                LlmError::Api(format!(
                    "OpenCode is not installed ({} not found). Install it and run `opencode auth login` if you use a plan/provider.",
                    self.command
                ))
            } else {
                LlmError::Api(format!("could not start OpenCode: {e}"))
            }
        })?;

        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(async move {
            let _temp = temp;
            let fut = child.wait_with_output();
            tokio::pin!(fut);
            let output = tokio::select! {
                out = &mut fut => match out {
                    Ok(o) => o,
                    Err(e) => {
                        let _ = tx.send(Err(LlmError::Api(format!("OpenCode failed: {e}")))).await;
                        return;
                    }
                },
                _ = tx.closed() => return,
            };
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            match parse_run_output(&stdout, &stderr, output.status.success()) {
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

impl Default for OpenCodeBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmBackend for OpenCodeBackend {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        _session_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(self.start(req))
    }
}

fn io_llm(e: std::io::Error) -> LlmError {
    LlmError::Api(format!("preparing OpenCode request: {e}"))
}

/// Parse `opencode run --format json` output into neutral events.
fn parse_run_output(stdout: &str, stderr: &str, success: bool) -> Result<Vec<LlmEvent>, LlmError> {
    let mut text = String::new();
    let mut reasoning = String::new();
    let mut usage = None;
    let mut error_event: Option<LlmError> = None;

    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "text" => {
                if let Some(t) = v
                    .get("part")
                    .and_then(|p| p.get("text"))
                    .and_then(Value::as_str)
                {
                    text.push_str(t);
                }
            }
            "reasoning" => {
                if let Some(t) = v
                    .get("part")
                    .and_then(|p| p.get("text"))
                    .and_then(Value::as_str)
                {
                    reasoning.push_str(t);
                }
            }
            "step_finish" => {
                if let Some(tokens) = v.get("part").and_then(|p| p.get("tokens")) {
                    let n = |k: &str| tokens.get(k).and_then(Value::as_u64).unwrap_or(0);
                    let cache = tokens.get("cache");
                    let read = cache
                        .and_then(|c| c.get("read"))
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let write = cache
                        .and_then(|c| c.get("write"))
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    usage = Some(TokenUsage {
                        input_tokens: n("input").saturating_add(read).saturating_add(write),
                        output_tokens: n("output"),
                        cached_tokens: read,
                    });
                }
            }
            "error" => {
                let err = v.get("error").cloned().unwrap_or(Value::Null);
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| err.to_string());
                let msg: String = msg.chars().take(2000).collect();
                let status = err.get("status").and_then(Value::as_u64).map(|n| n as u16);
                error_event = Some(match status {
                    Some(s) if s >= 400 => LlmError::Status {
                        status: s,
                        body: msg,
                    },
                    _ => LlmError::Api(format!("OpenCode error: {msg}")),
                });
            }
            _ => {}
        }
    }

    if let Some(err) = error_event {
        return Err(err);
    }
    if !success {
        let detail = stderr.trim();
        let detail = if detail.is_empty() {
            String::new()
        } else {
            format!(": {}", detail.chars().take(500).collect::<String>())
        };
        return Err(LlmError::Api(format!(
            "OpenCode exited with an error{detail}"
        )));
    }

    reply_events(&text, &reasoning, usage, "OpenCode returned no reply")
}

/// Models the installed OpenCode CLI can use (one per line from `opencode models`).
pub async fn list_models() -> Result<Vec<String>, String> {
    let command = std::env::var("WOT_OPENCODE_BIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "opencode".to_owned());
    let mut cmd = Command::new(&command);
    cmd.arg("models")
        .env_clear()
        .envs(allowlisted_env(&[]))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(15), cmd.output())
        .await
        .map_err(|_| "OpenCode did not list its models in time".to_owned())?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("OpenCode is not installed ({command} not found)")
            } else {
                format!("could not run OpenCode: {e}")
            }
        })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "OpenCode could not list its models: {}",
            err.trim().chars().take(300).collect::<String>()
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut seen = HashSet::new();
    let models: Vec<String> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter(|l| seen.insert((*l).to_owned()))
        .map(str::to_owned)
        .collect();
    if models.is_empty() {
        Err("OpenCode returned no models".to_owned())
    } else {
        Ok(models)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{ChatMessage, FunctionCall, ToolCallMsg, ToolSpec};

    #[test]
    fn transcript_renders_tools_results_and_collects_latest_images() {
        let images = std::sync::Arc::new(vec!["aGVsbG8=".to_string()]);
        let messages = vec![
            ChatMessage::system("sys"),
            ChatMessage::user("hi"),
            ChatMessage::assistant_tool_calls(
                Some("calling".into()),
                vec![ToolCallMsg {
                    id: "c1".into(),
                    kind: "function",
                    function: FunctionCall {
                        name: "bash".into(),
                        arguments: r#"{"command":"ls"}"#.into(),
                    },
                }],
            ),
            ChatMessage::tool_result("c1", "out"),
            ChatMessage::user_with_images("latest", images),
        ];
        let (text, imgs) = format_transcript(&messages);
        assert!(text.contains("USER:\nhi"));
        assert!(text.contains("<tool_call name=\"bash\">{\"command\":\"ls\"}</tool_call>"));
        assert!(text.contains("TOOL RESULT (call c1):\nout"));
        assert!(text.ends_with("USER:\nlatest\n[image attached]"));
        assert_eq!(imgs, vec!["aGVsbG8=".to_string()]);
        let prompt = agent_prompt(
            "sys",
            &[ToolSpec {
                name: "bash".into(),
                description: "run".into(),
                parameters: json!({"type":"object"}),
            }],
        );
        assert!(prompt.contains("\"name\": \"bash\""));
        assert!(prompt.contains("JSON object"));
    }

    #[test]
    fn parses_json_protocol_reply_and_tool_calls() {
        let stdout = [
            json!({"type":"step_start"}).to_string(),
            json!({"type":"text","part":{"text":r#"{"reply":"on it","tool_calls":[{"name":"bash","arguments":{"command":"ls"}}]}"#}}).to_string(),
            json!({"type":"step_finish","part":{"reason":"stop","tokens":{"input":10,"output":4,"cache":{"read":2,"write":0}}}}).to_string(),
        ]
        .join("\n");
        let events = parse_run_output(&stdout, "", true).unwrap();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LlmEvent::TextDelta(t) if t == "on it"))
        );
        assert!(events.iter().any(|e| matches!(e, LlmEvent::ToolCallDelta { name: Some(n), arguments: Some(a), .. } if n == "bash" && a.contains("ls"))));
        assert!(events.iter().any(|e| matches!(
            e,
            LlmEvent::Usage(TokenUsage {
                input_tokens: 12,
                output_tokens: 4,
                cached_tokens: 2
            })
        )));
        assert!(matches!(events.last(), Some(LlmEvent::Finish(r)) if r == "tool_calls"));
    }

    #[test]
    fn tolerates_fenced_json_and_plain_text_fallback() {
        let fenced = json!({"type":"text","part":{"text":"```json\n{\"reply\":\"hello\"}\n```"}})
            .to_string();
        let events = parse_run_output(&fenced, "", true).unwrap();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LlmEvent::TextDelta(t) if t == "hello"))
        );

        let plain = json!({"type":"text","part":{"text":"just text"}}).to_string();
        let events = parse_run_output(&plain, "", true).unwrap();
        assert!(matches!(&events[0], LlmEvent::TextDelta(t) if t == "just text"));
    }

    #[test]
    fn surfaces_opencode_error_events_and_exit_failures() {
        let line =
            json!({"type":"error","error":{"message":"Free usage limit reached","status":429}})
                .to_string();
        assert!(matches!(
            parse_run_output(&line, "", true),
            Err(LlmError::Status { status: 429, .. })
        ));
        assert!(matches!(
            parse_run_output("", "boom", false),
            Err(LlmError::Api(msg)) if msg.contains("boom")
        ));
        assert!(matches!(
            parse_run_output("", "", true),
            Err(LlmError::Api(msg)) if msg.contains("no reply")
        ));
    }
}
