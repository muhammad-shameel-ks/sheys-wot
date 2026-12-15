//! Oh My Pi (`omp`) CLI backend.
//!
//! Drives the installed `omp` executable with its own sign-in/plan, never an API
//! key. OMP runs headless with its tools, extensions, skills, rules, context files
//! and LSP disabled, and answers one model turn through the same strict JSON tool
//! protocol as the OpenCode backend: our daemon keeps the conversation, tools,
//! approvals and memory.

use std::process::Stdio;

use base64::Engine as _;
use futures_util::future::BoxFuture;
use tokio::process::Command;
use tokio::sync::mpsc;

use super::cli_process::{TempDir, allowlisted_env};
use super::prompt_protocol::{agent_prompt, format_transcript, reply_events, system_prompt};
use super::{ChatRequest, LlmBackend, LlmError, LlmEvent, LlmStream};

pub struct OmpBackend {
    command: String,
}

impl OmpBackend {
    pub fn new() -> Self {
        Self {
            command: std::env::var("WOT_OMP_BIN")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "omp".to_owned()),
        }
    }

    async fn start(&self, req: &ChatRequest) -> Result<LlmStream, LlmError> {
        let system = system_prompt(&req.messages);
        let (transcript, images) = format_transcript(&req.messages);
        let prompt = agent_prompt(&system, &req.tools);

        let temp = TempDir::new("wot-omp-").map_err(io_llm)?;
        let cwd = temp.path().join("cwd");
        std::fs::create_dir_all(&cwd).map_err(io_llm)?;

        let mut image_paths = Vec::new();
        for (i, image) in images.iter().enumerate() {
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(image) else {
                continue;
            };
            let path = temp.path().join(format!("image-{i}.png"));
            if std::fs::write(&path, bytes).is_ok() {
                image_paths.push(path);
            }
        }

        let model = req.model.trim();
        let model = if model.is_empty() {
            crate::settings::OMP_FALLBACK_MODEL
        } else {
            model
        };
        let mut full_prompt = if transcript.trim().is_empty() {
            "Continue the conversation.".to_owned()
        } else {
            format!("{transcript}\n\nRespond to the final message using the JSON tool protocol.")
        };
        for path in &image_paths {
            full_prompt.push_str(&format!("\n@{}", path.display()));
        }

        let mut cmd = Command::new(&self.command);
        cmd.arg("-p")
            .arg("--no-session")
            .arg("--no-extensions")
            .arg("--no-skills")
            .arg("--no-rules")
            .arg("--no-context-files")
            .arg("--no-tools")
            .arg("--no-lsp")
            .arg("--no-pty")
            .arg("--system-prompt")
            .arg(prompt)
            .arg("--model")
            .arg(model)
            .arg(full_prompt)
            .current_dir(&cwd)
            .env_clear()
            .envs(allowlisted_env(&[]))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                LlmError::Api(format!(
                    "Oh My Pi is not installed ({} not found). Install OMP and sign in with `omp login`.",
                    self.command
                ))
            } else {
                LlmError::Api(format!("could not start Oh My Pi: {e}"))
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
                        let _ = tx
                            .send(Err(LlmError::Api(format!("Oh My Pi failed: {e}"))))
                            .await;
                        return;
                    }
                },
                _ = tx.closed() => return,
            };
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            match parse_output(&stdout, &stderr, output.status.success()) {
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

impl Default for OmpBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmBackend for OmpBackend {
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

fn parse_output(stdout: &str, stderr: &str, success: bool) -> Result<Vec<LlmEvent>, LlmError> {
    if !success {
        let detail = stderr.trim();
        let detail = if detail.is_empty() {
            String::new()
        } else {
            format!(": {}", detail.chars().take(500).collect::<String>())
        };
        return Err(LlmError::Api(format!(
            "Oh My Pi exited with an error{detail}"
        )));
    }
    reply_events(stdout, "", None, "Oh My Pi returned no reply")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::LlmEvent;

    #[test]
    fn parses_json_protocol_and_plain_text() {
        let out = r#"{"reply":"done","tool_calls":[{"name":"bash","arguments":{"command":"ls"}}]}"#;
        let events = parse_output(out, "", true).unwrap();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LlmEvent::TextDelta(t) if t == "done"))
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LlmEvent::ToolCallDelta { name: Some(n), .. } if n == "bash"))
        );
        assert!(matches!(events.last(), Some(LlmEvent::Finish(r)) if r == "tool_calls"));

        let fenced = "```json\n{\"reply\":\"hello\"}\n```";
        let events = parse_output(fenced, "", true).unwrap();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, LlmEvent::TextDelta(t) if t == "hello"))
        );

        let plain = parse_output("just text", "", true).unwrap();
        assert!(matches!(&plain[0], LlmEvent::TextDelta(t) if t == "just text"));
        assert!(matches!(
            parse_output("", "boom", false),
            Err(LlmError::Api(msg)) if msg.contains("boom")
        ));
        assert!(matches!(
            parse_output("", "", true),
            Err(LlmError::Api(msg)) if msg.contains("no reply")
        ));
    }
}
