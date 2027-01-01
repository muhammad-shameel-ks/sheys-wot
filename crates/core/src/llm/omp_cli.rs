//! Oh My Pi (`omp`) CLI backend.
//!
//! Drives the installed `omp` executable with its own sign-in/plan, never an API
//! key. OMP runs headless with its tools, extensions, skills, rules, context files
//! and LSP disabled, and answers one model turn through the same strict JSON tool
//! protocol as the OpenCode backend: our daemon keeps the conversation, tools,
//! approvals and memory.

use base64::Engine as _;
use futures_util::future::BoxFuture;
use serde_json::Value;
use tokio::process::Command;
use tokio::sync::mpsc;

use super::cli_process::{TempDir, allowlisted_env, stream_with_input};
use super::prompt_protocol::{
    ReplyStream, agent_prompt, format_transcript, reply_events, system_prompt,
};
use super::{ChatRequest, Effort, LlmBackend, LlmError, LlmEvent, LlmStream, TokenUsage};

pub struct OmpBackend {
    command: String,
}

fn thinking_flag(effort: Effort) -> &'static str {
    match effort {
        Effort::None => "off",
        other => other.as_str(),
    }
}

impl OmpBackend {
    /// `command`: the executable to run (see `agents::locate`).
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
        }
    }

    async fn start(&self, req: &ChatRequest) -> Result<LlmStream, LlmError> {
        let system = system_prompt(&req.messages);
        let (transcript, images) = format_transcript(&req.messages);

        let temp = TempDir::new("wot-omp-").map_err(io_llm)?;
        let cwd = temp.path().join("cwd");
        std::fs::create_dir_all(&cwd).map_err(io_llm)?;
        // `--system-prompt` reads a file when given a path; the tool list is too big for an
        // argument on Linux.
        let system_file = temp.path().join("system.txt");
        std::fs::write(&system_file, agent_prompt(&system, &req.tools)).map_err(io_llm)?;

        let model = match req.model.trim() {
            "" => crate::settings::OMP_FALLBACK_MODEL,
            m => m,
        };
        let input = if transcript.trim().is_empty() {
            "Continue the conversation.".to_owned()
        } else {
            format!("{transcript}\n\nRespond to the final message using the JSON tool protocol.")
        };

        let mut cmd = Command::new(&self.command);
        cmd.args([
            "-p",
            "--mode",
            "json",
            "--no-session",
            "--no-extensions",
            "--no-skills",
            "--no-rules",
            "--no-context-files",
            "--no-tools",
            "--no-lsp",
            "--no-pty",
        ])
        .arg("--system-prompt")
        .arg(&system_file)
        .arg("--model")
        .arg(model);
        if let Some(effort) = req.reasoning_effort {
            cmd.arg("--thinking").arg(thinking_flag(effort));
        }
        for (i, image) in images.iter().enumerate() {
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(image.data.as_str())
            else {
                continue;
            };
            let ext = super::prompt_protocol::image_extension(&image.mime);
            let path = temp.path().join(format!("image-{i}.{ext}"));
            if std::fs::write(&path, bytes).is_ok() {
                cmd.arg(format!("@{}", path.display()));
            }
        }
        cmd.current_dir(&cwd).env_clear().envs(allowlisted_env(&[]));

        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(async move {
            let _temp = temp;
            let mut reply = ReplyStream::default();
            let on_line = |line: &str| delta_event(line, &mut reply);
            let Some(out) = stream_with_input(cmd, input, &tx, on_line).await else {
                return;
            };
            let events = match out {
                Ok(o) => parse_output(
                    &String::from_utf8_lossy(&o.stdout),
                    &String::from_utf8_lossy(&o.stderr),
                    o.status.success(),
                ),
                Err(e) => Err(LlmError::Api(format!("could not run Oh My Pi: {e}"))),
            };
            match events {
                Ok(events) => {
                    for ev in reply.rest(events) {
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

impl LlmBackend for OmpBackend {
    fn media_support(&self) -> super::media::MediaSupport {
        super::media::MediaSupport::ImagesOnly
    }

    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        _session_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(self.start(req))
    }
}

fn io_llm(e: std::io::Error) -> LlmError {
    LlmError::Api(format!("preparing Oh My Pi request: {e}"))
}

/// The visible part of one `message_update` line.
fn delta_event(line: &str, reply: &mut ReplyStream) -> Option<LlmEvent> {
    // Every other line repeats whole messages: not worth parsing twice.
    if !line.starts_with(r#"{"type":"message_update""#) {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    let ev = v.get("assistantMessageEvent")?;
    let delta = ev.get("delta")?.as_str().filter(|d| !d.is_empty())?;
    match ev.get("type")?.as_str()? {
        "text_delta" => reply.text(delta),
        "thinking_delta" => Some(reply.reasoning(delta)),
        _ => None,
    }
}

/// Read the last finished assistant message from `--mode json` output.
fn parse_output(stdout: &str, stderr: &str, success: bool) -> Result<Vec<LlmEvent>, LlmError> {
    let message = stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .filter(|v| v.get("type").and_then(Value::as_str) == Some("message_end"))
        .filter_map(|mut v| v.get_mut("message").map(Value::take))
        .rfind(|m| m.get("role").and_then(Value::as_str) == Some("assistant"));
    let Some(message) = message else {
        let detail: String = stderr.trim().chars().take(500).collect();
        return Err(LlmError::Api(match (success, detail.is_empty()) {
            (true, _) => "Oh My Pi returned no reply".to_owned(),
            (false, true) => "Oh My Pi exited with an error".to_owned(),
            (false, false) => format!("Oh My Pi exited with an error: {detail}"),
        }));
    };
    if message.get("stopReason").and_then(Value::as_str) == Some("error") {
        let why = message
            .get("errorMessage")
            .and_then(Value::as_str)
            .unwrap_or("the model request failed");
        let why: String = why.chars().take(2000).collect();
        return Err(LlmError::Api(format!("Oh My Pi error: {why}")));
    }
    let join = |kind: &str| -> String {
        let blocks = message.get("content").and_then(Value::as_array);
        blocks
            .into_iter()
            .flatten()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some(kind))
            .filter_map(|b| b.get(kind).and_then(Value::as_str))
            .collect()
    };
    let usage = message.get("usage").map(|u| {
        let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
        TokenUsage {
            input_tokens: n("input") + n("cacheRead") + n("cacheWrite"),
            output_tokens: n("output"),
            cached_tokens: n("cacheRead"),
        }
    });
    reply_events(
        &join("text"),
        &join("thinking"),
        usage,
        "Oh My Pi returned no reply",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_updates_stream_the_reply() {
        let mut reply = ReplyStream::default();
        let mut line = |kind: &str, delta: &str| {
            let v = serde_json::json!({"contentIndex": 0, "delta": delta, "type": kind});
            let line = format!(r#"{{"type":"message_update","assistantMessageEvent":{v}}}"#);
            delta_event(&line, &mut reply)
        };
        assert_eq!(
            line("thinking_delta", "hm"),
            Some(LlmEvent::ReasoningDelta("hm".into()))
        );
        assert_eq!(line("text_delta", r#"{"reply":"#), None);
        assert_eq!(
            line("text_delta", r#""hel"#),
            Some(LlmEvent::TextDelta("hel".into()))
        );
        assert_eq!(delta_event(r#"{"type":"message_end"}"#, &mut reply), None);
    }
    use serde_json::json;

    fn end(message: Value) -> String {
        [
            json!({"type":"agent_start"}).to_string(),
            json!({"type":"message_end","message":{"role":"user","content":[]}}).to_string(),
            json!({"type":"message_end","message":message}).to_string(),
        ]
        .join("\n")
    }

    #[test]
    fn parses_reply_tools_thinking_and_usage() {
        let out = end(json!({
            "role":"assistant","stopReason":"stop",
            "content":[
                {"type":"thinking","thinking":"hmm"},
                {"type":"text","text":r#"{"reply":"done","tool_calls":[{"name":"bash","arguments":{"command":"ls"}}]}"#}
            ],
            "usage":{"input":10,"output":4,"cacheRead":3,"cacheWrite":1}
        }));
        let events = parse_output(&out, "", true).unwrap();
        assert!(events.contains(&LlmEvent::ReasoningDelta("hmm".into())));
        assert!(events.contains(&LlmEvent::TextDelta("done".into())));
        assert!(events.contains(&LlmEvent::Usage(TokenUsage {
            input_tokens: 14,
            output_tokens: 4,
            cached_tokens: 3
        })));
        assert_eq!(events.last(), Some(&LlmEvent::Finish("tool_calls".into())));
    }

    #[test]
    fn failures_say_why() {
        let msg = |r: Result<Vec<LlmEvent>, LlmError>| r.unwrap_err().to_string();
        assert!(msg(parse_output("", "Model not found", false)).contains("Model not found"));
        assert!(msg(parse_output("", "", true)).contains("no reply"));
        let out = end(
            json!({"role":"assistant","stopReason":"error","errorMessage":"429 slow down","content":[]}),
        );
        assert!(msg(parse_output(&out, "", true)).contains("429 slow down"));
    }
}
