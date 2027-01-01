//! One private `opencode serve` shared by every conversation, instead of a process per step.
//!
//! Each conversation is an OpenCode session that gets only what is new, and its reply streams as
//! it is written. The sessions are archived on creation and deleted when the conversation closes,
//! so they do not show up in the user's own list; the server stops with the last of them.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures_util::StreamExt;
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::mpsc;

use super::live::{Pool, Seen};
use super::opencode_cli::{Isolated, error_of, is_unknown_variant, usage_of};
use super::prompt_protocol::{ReplyStream, format_transcript, reply_events};
use super::sse::SseParser;
use super::{ChatRequest, LlmError, LlmEvent};

const START_TIMEOUT: Duration = Duration::from_secs(20);
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// How long an executable that has no usable server is left alone.
const RETRY_SERVER: Duration = Duration::from_secs(10 * 60);
/// Instructions of a session, set through the API; the agent's own prompt only points there.
const ENTRY: &str = "wot";

/// The running server (if any) and its idle conversations, shared by every backend.
#[derive(Clone, Default)]
pub struct Conversations(Arc<Shared>);

#[derive(Default)]
struct Shared {
    server: tokio::sync::Mutex<Weak<Server>>,
    open: Pool<Conversation>,
    no_server: Mutex<HashMap<String, Instant>>,
}

struct Server {
    command: String,
    url: String,
    password: String,
    http: reqwest::Client,
    process: Option<(Child, ChildStdin)>,
    _home: Isolated,
}

impl Drop for Server {
    fn drop(&mut self) {
        let Some((mut child, stdin)) = self.process.take() else {
            return;
        };
        // It exits when stdin closes; `kill_on_drop` covers a server that does not.
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                drop(stdin);
                let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
            });
        }
    }
}

fn random_password() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// A running `opencode serve --stdio` on loopback behind a password only we know.
pub(crate) struct Running {
    pub(crate) url: String,
    pub(crate) password: String,
    pub(crate) http: reqwest::Client,
    /// It exits when the stdin handle is dropped.
    pub(crate) process: (Child, ChildStdin),
}

/// Start the server from `cmd`: the executable with its working directory and environment set.
pub(crate) async fn serve(mut cmd: tokio::process::Command) -> Result<Running, String> {
    let password = random_password()?;
    // `--stdio`: the server exits with us, even when the daemon is killed.
    cmd.args(["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"])
        .env("OPENCODE_PASSWORD", &password)
        .env("OPENCODE_SERVER_PASSWORD", &password)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("no pipes".to_owned());
    };
    let mut stdout = BufReader::new(stdout);
    let mut line = String::new();
    tokio::time::timeout(START_TIMEOUT, stdout.read_line(&mut line))
        .await
        .map_err(|_| "it did not start in time".to_owned())?
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let mut sink = [0u8; 1024];
        while matches!(stdout.read(&mut sink).await, Ok(n) if n > 0) {}
    });
    let url = serde_json::from_str::<Value>(&line)
        .ok()
        .and_then(|v| v.get("url")?.as_str().map(str::to_owned))
        .filter(|u| u.starts_with("http://127.0.0.1:"))
        .ok_or("it has no stdio server")?;
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| e.to_string())?;
    // Anyone on this machine could use a server that ignores the password.
    let open = http.get(format!("{url}/api/info")).timeout(CALL_TIMEOUT);
    match open.send().await {
        Ok(r) if r.status().as_u16() == 401 => {}
        Ok(_) => return Err("its server is not password protected".to_owned()),
        Err(e) => return Err(e.to_string()),
    }
    Ok(Running {
        url,
        password,
        http,
        process: (child, stdin),
    })
}

impl Server {
    async fn start(command: &str) -> Result<Self, String> {
        let home = Isolated::new(&json!({
            "permission": {"*": "deny"},
            "agent": {
                "wot": {
                    "mode": "primary",
                    "prompt": format!("You are the model inside sheys-wot. Follow the `{ENTRY}` instructions exactly."),
                    "permission": {"*": "deny"},
                }
            },
            "default_agent": "wot",
            "plugins": ["-opencode.tool.skill"],
            "share": "disabled",
            "autoupdate": false,
            "snapshot": false,
            // wot compacts; a second compaction would change the history behind our back.
            "compaction": {"auto": false},
        }))
        .map_err(|e| e.to_string())?;
        let running = serve(home.command(command)).await?;
        Ok(Self {
            command: command.to_owned(),
            url: running.url,
            password: running.password,
            http: running.http,
            process: Some(running.process),
            _home: home,
        })
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}/api{path}", self.url))
            .basic_auth("opencode", Some(&self.password))
    }

    async fn call(&self, method: Method, path: &str, body: Value) -> Result<Value, LlmError> {
        let sent = self.request(method, path).timeout(CALL_TIMEOUT).json(&body);
        let response = sent.send().await.map_err(lost)?;
        let status = response.status();
        let text = response.text().await.map_err(lost)?;
        if !status.is_success() {
            let text: String = text.chars().take(500).collect();
            return Err(LlmError::Api(format!("OpenCode error {status}: {text}")));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }
}

fn lost(e: reqwest::Error) -> LlmError {
    LlmError::Api(format!("lost the OpenCode server: {e}"))
}

/// One OpenCode session.
pub(super) struct Conversation {
    server: Arc<Server>,
    session: String,
    seen: Seen,
}

impl Drop for Conversation {
    fn drop(&mut self) {
        let (server, path) = (self.server.clone(), format!("/session/{}", self.session));
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                // Stops a reply nobody reads any more; then the session is of no use to anyone.
                let stop = format!("{path}/interrupt");
                let _ = server.call(Method::POST, &stop, json!({})).await;
                let _ = server.call(Method::DELETE, &path, json!({})).await;
            });
        }
    }
}

/// What to send: everything (a new session) or only what this session has not seen.
pub(super) struct Turn {
    conversation: Conversation,
    text: String,
    images: Vec<super::Media>,
}

impl Conversations {
    async fn server(&self, command: &str) -> Option<Arc<Server>> {
        let failed = |m: &Mutex<HashMap<String, Instant>>| {
            let m = m.lock().unwrap_or_else(PoisonError::into_inner);
            m.get(command).is_some_and(|t| t.elapsed() < RETRY_SERVER)
        };
        let mut current = self.0.server.lock().await;
        if let Some(server) = current.upgrade().filter(|s| s.command == command) {
            return Some(server);
        }
        if failed(&self.0.no_server) {
            return None;
        }
        match Server::start(command).await {
            Ok(server) => {
                let server = Arc::new(server);
                *current = Arc::downgrade(&server);
                Some(server)
            }
            Err(why) => {
                tracing::info!(%why, "OpenCode server not usable; running it once per step");
                let mut m = self
                    .0
                    .no_server
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                m.insert(command.to_owned(), Instant::now());
                None
            }
        }
    }

    /// The conversation to use for `req`, or `None` when this OpenCode has no usable server.
    pub(super) async fn turn(
        &self,
        command: &str,
        req: &ChatRequest,
        model: &str,
        prompt: &str,
        key: Option<&str>,
    ) -> Option<Turn> {
        if let Some(mut conversation) = key.and_then(|k| self.0.open.take(k))
            && let Some(added) = conversation.seen.new_messages(command, req)
        {
            let (text, images) = format_transcript(added);
            conversation.seen = Seen::new(command, req);
            return Some(Turn {
                conversation,
                text,
                images,
            });
        }
        let server = self.server(command).await?;
        let session = match new_session(&server, model, prompt).await {
            Ok(session) => session,
            Err(error) => {
                tracing::warn!(%error, "OpenCode session not created; running it once");
                return None;
            }
        };
        let (text, images) = format_transcript(&req.messages);
        Some(Turn {
            conversation: Conversation {
                server,
                session,
                seen: Seen::new(command, req),
            },
            text,
            images,
        })
    }

    /// Close every idle conversation and wait (briefly) until their sessions are deleted.
    pub async fn close(&self) {
        self.0.open.clear();
        let server = self.0.server.lock().await.clone();
        for _ in 0..40 {
            if server.strong_count() == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub(super) fn keep(&self, key: &str, conversation: Conversation) {
        self.0.open.put(key, conversation);
    }
}

async fn new_session(server: &Server, model: &str, prompt: &str) -> Result<String, LlmError> {
    let (model, variant) = match model.split_once('#') {
        Some((m, v)) => (m, Some(v)),
        None => (model, None),
    };
    let (provider, id) = model.split_once('/').unwrap_or(("opencode", model));
    let mut choice = json!({"providerID": provider, "id": id});
    if let Some(v) = variant {
        choice["variant"] = json!(v);
    }
    let body = json!({"agent": "wot", "title": "wot", "model": choice});
    let made = server.call(Method::POST, "/session", body).await?;
    let id = made
        .pointer("/data/id")
        .and_then(Value::as_str)
        .filter(|id| id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .ok_or_else(|| LlmError::Api("OpenCode made no session".to_owned()))?
        .to_owned();
    let path = format!("/session/{id}");
    let entry = format!("/experimental/session/{id}/instructions/entries/{ENTRY}");
    let ready = async {
        server
            .call(Method::PATCH, &path, json!({"archived": true}))
            .await?;
        server
            .call(Method::PUT, &entry, json!({"value": prompt}))
            .await
    };
    match ready.await {
        Ok(_) => Ok(id),
        Err(e) => {
            let _ = server.call(Method::DELETE, &path, json!({})).await;
            Err(e)
        }
    }
}

/// How a turn ended when it did not end in a reply.
pub(super) enum Failure {
    /// The model has no such effort level; nothing was sent to `tx`.
    UnknownVariant,
    Error(LlmError),
}

impl From<LlmError> for Failure {
    fn from(e: LlmError) -> Self {
        if is_unknown_variant(&e) {
            Self::UnknownVariant
        } else {
            Self::Error(e)
        }
    }
}

impl Turn {
    /// Send the prompt and stream the reply. Gives the conversation back for the next step.
    pub(super) async fn run(
        self,
        tx: &mpsc::Sender<Result<LlmEvent, LlmError>>,
    ) -> Result<Conversation, Failure> {
        let mut conversation = self.conversation;
        let server = conversation.server.clone();
        let session = conversation.session.clone();

        // Listen before asking, so no part of the reply is missed.
        let events = server.request(Method::GET, "/event").send();
        let events = events.await.map_err(lost)?;
        if !events.status().is_success() {
            let why = format!("OpenCode events: {}", events.status());
            return Err(LlmError::Api(why).into());
        }
        let mut events = events.bytes_stream();
        let mut sse = SseParser::default();

        let text = match self.text.trim() {
            "" => "Continue the conversation.".to_owned(),
            t => format!("{t}\n\nRespond to the final message using the JSON tool protocol."),
        };
        let files: Vec<Value> = self
            .images
            .iter()
            .map(|i| json!({"uri": format!("data:{};base64,{}", i.mime, i.data)}))
            .collect();
        let mut prompt = Some(json!({"text": text, "files": files}));

        let mut raw = String::new();
        let mut reply = ReplyStream::default();
        let mut usage = None;
        loop {
            let chunk = match events.next().await {
                Some(chunk) => chunk.map_err(lost)?,
                None => {
                    let why = "the OpenCode server stopped during the reply";
                    return Err(LlmError::Api(why.to_owned()).into());
                }
            };
            // The first bytes are the server saying that the subscription is live.
            if let Some(prompt) = prompt.take() {
                let path = format!("/session/{session}/prompt");
                server.call(Method::POST, &path, prompt).await?;
            }
            for event in sse.push(&chunk) {
                let event: Value = serde_json::from_str(&event).unwrap_or(Value::Null);
                let data = &event["data"];
                if data["sessionID"].as_str() != Some(&session) {
                    continue;
                }
                let delta = data["delta"].as_str().unwrap_or("");
                let out = match event["type"].as_str().unwrap_or("") {
                    "session.text.delta" => {
                        raw.push_str(delta);
                        reply.text(delta)
                    }
                    "session.reasoning.delta" if !delta.is_empty() => Some(reply.reasoning(delta)),
                    "session.step.ended" => {
                        usage = usage_of(&data["tokens"]);
                        None
                    }
                    // OpenCode tries again: fine as long as nothing of the first try was shown.
                    "session.retry.scheduled" if reply.started() => {
                        return Err(error_of(&data["error"]).into());
                    }
                    "session.retry.scheduled" => {
                        raw.clear();
                        reply = ReplyStream::default();
                        None
                    }
                    "session.execution.failed" => return Err(error_of(&data["error"]).into()),
                    "session.execution.interrupted" | "session.deleted" => {
                        let why = "the OpenCode session was stopped";
                        return Err(LlmError::Api(why.to_owned()).into());
                    }
                    "session.execution.succeeded" => {
                        let all = reply_events(&raw, "", usage, "OpenCode returned no reply")?;
                        for ev in &all {
                            conversation.seen.note(ev);
                        }
                        for ev in reply.rest(all) {
                            let _ = tx.send(Ok(ev)).await;
                        }
                        return Ok(conversation);
                    }
                    _ => None,
                };
                if let Some(ev) = out {
                    let _ = tx.send(Ok(ev)).await;
                }
            }
        }
    }
}
