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
//!
//! Turns go to a shared server (`opencode_server`). Versions without a usable one get a process
//! per step (`run`), whose reply arrives whole.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::process::Command;
use tokio::sync::mpsc;

use super::agents::AgentModel;
use super::cli_process::{TempDir, allowlisted_env, run_with_input};
use super::opencode_server::Failure;
use super::prompt_protocol::{agent_prompt, format_transcript, reply_events, system_prompt};
use super::{ChatRequest, Effort, LlmBackend, LlmError, LlmEvent, LlmStream, TokenUsage};

pub use super::opencode_server::Conversations;

pub struct OpenCodeBackend {
    command: String,
    open: Conversations,
}

/// A throwaway OpenCode home: none of the user's own config, plugins, MCP servers or instruction
/// files. Listing models uses it too, so the picker offers exactly what a turn can run.
pub(super) struct Isolated {
    temp: TempDir,
    cwd: PathBuf,
    env: Vec<(String, String)>,
}

impl Isolated {
    pub(super) fn new(config: &Value) -> std::io::Result<Self> {
        let temp = TempDir::new("wot-opencode-")?;
        let cwd = temp.path().join("cwd");
        let config_dir = temp.path().join("config");
        let config_home = temp.path().join("config-home");
        for dir in [&cwd, &config_dir, &config_home] {
            std::fs::create_dir_all(dir)?;
        }
        let config_path = temp.path().join("opencode.json");
        std::fs::write(&config_path, config.to_string())?;
        let env = allowlisted_env(&[
            ("OPENCODE_CONFIG", &config_path.to_string_lossy()),
            ("OPENCODE_CONFIG_DIR", &config_dir.to_string_lossy()),
            ("XDG_CONFIG_HOME", &config_home.to_string_lossy()),
            ("OPENCODE_DISABLE_PROJECT_CONFIG", "1"),
            ("OPENCODE_DISABLE_CLAUDE_CODE", "1"),
            ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
        ]);
        Ok(Self { temp, cwd, env })
    }

    pub(super) fn command(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        cmd.current_dir(&self.cwd)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        cmd
    }
}

/// Whether this build's `run` has `--archived`, which keeps our one-step sessions out of the
/// user's own session list. Asked once per executable.
async fn supports_archived(command: &str) -> bool {
    static KNOWN: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);
    let known = |f: &mut dyn FnMut(&mut HashMap<String, bool>) -> Option<bool>| {
        let mut guard = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        f(guard.get_or_insert_with(HashMap::new))
    };
    if let Some(yes) = known(&mut |m| m.get(command).copied()) {
        return yes;
    }
    let mut cmd = Command::new(command);
    cmd.args(["run", "--help"])
        .env_clear()
        .envs(allowlisted_env(&[]))
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await else {
        return false;
    };
    // Some versions print help on stderr.
    let yes = [&out.stdout, &out.stderr]
        .iter()
        .any(|b| String::from_utf8_lossy(b).contains("--archived"));
    known(&mut |m| m.insert(command.to_owned(), yes));
    yes
}

/// `provider/model#variant` values to try in order: the asked-for effort first, then the model's
/// own default, because a saved effort may not exist for this model.
fn model_refs(model: &str, effort: Option<Effort>) -> Vec<String> {
    match effort {
        Some(e) if !model.contains('#') => vec![format!("{model}#{e}"), model.to_owned()],
        _ => vec![model.to_owned()],
    }
}

pub(super) fn is_unknown_variant(e: &LlmError) -> bool {
    matches!(e, LlmError::Api(m) if m.contains("Variant unavailable"))
}

impl OpenCodeBackend {
    /// `command`: the executable to run (see `agents::locate`).
    pub fn new(command: impl Into<String>, open: Conversations) -> Self {
        Self {
            command: command.into(),
            open,
        }
    }

    async fn start(&self, req: &ChatRequest, session: Option<&str>) -> Result<LlmStream, LlmError> {
        let model = match req.model.trim() {
            "" => crate::settings::OPENCODE_FALLBACK_MODEL,
            m => m,
        };
        let refs = model_refs(model, req.reasoning_effort);
        // Requests without tools are one-off side jobs (summaries, reviews): nothing to keep.
        let key = session.filter(|_| !req.tools.is_empty());
        let prompt = agent_prompt(&system_prompt(&req.messages), &req.tools);
        let turn = self
            .open
            .turn(&self.command, req, &refs[0], &prompt, key)
            .await;
        let Some(turn) = turn else {
            return self.run_once(req, prompt, refs).await;
        };
        let (open, command, req) = (self.open.clone(), self.command.clone(), req.clone());
        let key = key.map(str::to_owned);
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(async move {
            let work = async {
                let mut done = turn.run(&tx).await;
                // The saved effort may not exist for this model: use the model's own default.
                if let (Err(Failure::UnknownVariant), Some(plain)) = (&done, refs.get(1))
                    && let Some(turn) = open.turn(&command, &req, plain, &prompt, None).await
                {
                    done = turn.run(&tx).await;
                }
                done
            };
            let done = tokio::select! {
                done = work => done,
                // Stopped by the user: dropping the conversation interrupts it.
                () = tx.closed() => return,
            };
            let error = match done {
                // Kept before `tx` closes: the next step starts when this stream ends.
                Ok(conversation) => {
                    if let Some(key) = key {
                        open.keep(&key, conversation);
                    }
                    return;
                }
                Err(Failure::UnknownVariant) => {
                    LlmError::Api(format!("OpenCode has no such effort for {}", refs[0]))
                }
                Err(Failure::Error(e)) => e,
            };
            let _ = tx.send(Err(error)).await;
        });
        Ok(rx)
    }

    /// One process for one step, for versions without a usable server.
    async fn run_once(
        &self,
        req: &ChatRequest,
        prompt: String,
        refs: Vec<String>,
    ) -> Result<LlmStream, LlmError> {
        let (transcript, images) = format_transcript(&req.messages);
        let home = Isolated::new(&json!({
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
        }))
        .map_err(io_llm)?;

        let mut args: Vec<String> = ["run", "--standalone", "--format", "json", "--agent", "wot"]
            .map(str::to_owned)
            .to_vec();
        if supports_archived(&self.command).await {
            args.push("--archived".to_owned());
        }
        for (i, image) in images.iter().enumerate() {
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(image.data.as_str())
            else {
                continue;
            };
            let ext = super::prompt_protocol::image_extension(&image.mime);
            let path = home.temp.path().join(format!("image-{i}.{ext}"));
            if std::fs::write(&path, bytes).is_ok() {
                args.push("--file".to_owned());
                args.push(path.to_string_lossy().into_owned());
            }
        }
        let input = if transcript.trim().is_empty() {
            "Continue the conversation.".to_owned()
        } else {
            format!("{transcript}\n\nRespond to the final message using the JSON tool protocol.")
        };

        let command = self.command.clone();
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(async move {
            let last = refs.len() - 1;
            for (i, model) in refs.iter().enumerate() {
                let mut cmd = home.command(&command);
                cmd.args(&args).arg("--model").arg(model);
                let Some(out) = run_with_input(cmd, input.clone(), tx.closed()).await else {
                    return;
                };
                let events = match out {
                    Ok(o) => parse_run_output(
                        &String::from_utf8_lossy(&o.stdout),
                        &String::from_utf8_lossy(&o.stderr),
                        o.status.success(),
                    ),
                    Err(e) => Err(LlmError::Api(format!("could not run OpenCode: {e}"))),
                };
                match events {
                    Err(e) if i < last && is_unknown_variant(&e) => continue,
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                    }
                    Ok(events) => {
                        for ev in events {
                            if tx.send(Ok(ev)).await.is_err() {
                                return;
                            }
                        }
                    }
                }
                return;
            }
        });
        Ok(rx)
    }
}

impl LlmBackend for OpenCodeBackend {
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

fn io_llm(e: std::io::Error) -> LlmError {
    LlmError::Api(format!("preparing OpenCode request: {e}"))
}

pub(crate) fn usage_of(tokens: &Value) -> Option<TokenUsage> {
    let n = |path: &str| tokens.pointer(path).and_then(Value::as_u64).unwrap_or(0);
    tokens.is_object().then(|| TokenUsage {
        input_tokens: n("/input") + n("/cache/read") + n("/cache/write"),
        output_tokens: n("/output") + n("/reasoning"),
        cached_tokens: n("/cache/read"),
    })
}

pub(super) fn error_of(err: &Value) -> LlmError {
    let msg = match err.get("message").and_then(Value::as_str) {
        Some(m) => m.to_owned(),
        None => err.to_string(),
    };
    let msg: String = msg.chars().take(2000).collect();
    match err.get("status").and_then(Value::as_u64) {
        Some(s @ 400..=599) => LlmError::Status {
            status: s as u16,
            body: msg,
        },
        _ => LlmError::Api(format!("OpenCode error: {msg}")),
    }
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
                usage = usage_of(&v["part"]["tokens"]).or(usage);
            }
            "error" => {
                error_event = Some(error_of(&v["error"]));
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

async fn capture(mut cmd: Command, timeout: Duration) -> Result<String, String> {
    let out = tokio::time::timeout(timeout, cmd.output())
        .await
        .map_err(|_| "OpenCode did not answer in time".to_owned())?
        .map_err(|e| format!("could not run OpenCode: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(format!(
        "OpenCode could not list its models: {}",
        err.trim().chars().take(300).collect::<String>()
    ))
}

/// Models a turn can use (one per line from `opencode models`), with names, context windows and
/// effort levels where this OpenCode version can report them.
pub async fn list_models(command: &Path) -> Result<Vec<AgentModel>, String> {
    let program = command.to_string_lossy().into_owned();
    let home = Isolated::new(&json!({"share": "disabled", "autoupdate": false}))
        .map_err(|e| format!("preparing OpenCode: {e}"))?;
    let mut list = home.command(&program);
    list.args(["models", "--standalone"]);
    let (ids, details) = tokio::join!(
        capture(list, Duration::from_secs(20)),
        model_details(&program)
    );
    let mut details = details;
    let mut seen = HashSet::new();
    let models: Vec<AgentModel> = ids?
        .lines()
        .map(str::trim)
        .filter(|l| l.contains('/') && !l.contains(char::is_whitespace))
        .filter(|l| seen.insert((*l).to_owned()))
        .map(|id| {
            details.remove(id).unwrap_or_else(|| AgentModel {
                id: id.to_owned(),
                display_name: None,
                efforts: Vec::new(),
                reasoning: false,
                context: None,
            })
        })
        .collect();
    if models.is_empty() {
        return Err("OpenCode returned no models".to_owned());
    }
    Ok(models)
}

/// Best effort: older versions have no `api` command, and a service that just started answers
/// with an empty catalog first.
async fn model_details(program: &str) -> HashMap<String, AgentModel> {
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(700)).await;
        }
        let mut cmd = Command::new(program);
        cmd.args(["api", "GET", "/api/model"])
            .current_dir(std::env::temp_dir())
            .env_clear()
            .envs(allowlisted_env(&[]))
            .stdin(Stdio::null())
            .kill_on_drop(true);
        let Ok(out) = capture(cmd, Duration::from_secs(5)).await else {
            break;
        };
        let details = parse_model_details(&out);
        if !details.is_empty() {
            return details;
        }
    }
    HashMap::new()
}

fn parse_model_details(out: &str) -> HashMap<String, AgentModel> {
    let v: Value = serde_json::from_str(out).unwrap_or(Value::Null);
    let rows = v.get("data").and_then(Value::as_array);
    rows.into_iter()
        .flatten()
        .filter_map(|m| {
            let text = |k: &str| m.get(k).and_then(Value::as_str);
            let id = format!("{}/{}", text("providerID")?, text("id")?);
            let efforts: Vec<String> = m
                .get("variants")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| v.get("id").and_then(Value::as_str))
                .filter(|v| v.parse::<Effort>().is_ok())
                .map(str::to_owned)
                .collect();
            let model = AgentModel {
                id: id.clone(),
                display_name: text("name").map(str::to_owned),
                reasoning: !efforts.is_empty(),
                efforts,
                context: m.pointer("/limit/context").and_then(Value::as_u64),
            };
            Some((id, model))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{ChatMessage, FunctionCall, ToolCallMsg, ToolSpec};

    #[test]
    fn transcript_renders_tools_results_and_collects_latest_images() {
        let images = std::sync::Arc::new(vec![crate::llm::Media::png(
            "f.png",
            "aGVsbG8=".to_string(),
        )]);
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
            ChatMessage::user_with_media("latest", images),
        ];
        let (text, imgs) = format_transcript(&messages);
        assert!(text.contains("USER:\nhi"));
        assert!(text.contains("<tool_call name=\"bash\">{\"command\":\"ls\"}</tool_call>"));
        assert!(text.contains("TOOL RESULT (call c1):\nout"));
        assert!(text.ends_with("USER:\nlatest\n[image attached]"));
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].data.as_str(), "aGVsbG8=");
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
    fn effort_becomes_a_variant_with_a_plain_fallback() {
        assert_eq!(model_refs("p/m", None), ["p/m"]);
        assert_eq!(model_refs("p/m", Some(Effort::High)), ["p/m#high", "p/m"]);
        assert_eq!(model_refs("p/m#low", Some(Effort::High)), ["p/m#low"]);
        let line = json!({"type":"error","error":{"type":"provider.no-route","message":"Variant unavailable for p/m: high"}}).to_string();
        assert!(is_unknown_variant(
            &parse_run_output(&line, "", true).unwrap_err()
        ));
    }

    #[test]
    fn model_details_carry_names_context_and_known_efforts() {
        let out = json!({"data":[{
            "id":"m","providerID":"p","name":"Model M","limit":{"context":1000},
            "variants":[{"id":"low"},{"id":"thinking"},{"id":"max"}]
        }]})
        .to_string();
        let m = &parse_model_details(&out)["p/m"];
        assert_eq!(m.display_name.as_deref(), Some("Model M"));
        assert_eq!(m.efforts, ["low", "max"]);
        assert_eq!((m.context, m.reasoning), (Some(1000), true));
        assert!(parse_model_details("not json").is_empty());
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
