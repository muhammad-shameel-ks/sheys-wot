//! OpenCode (v2) as a coding agent with its own tools, driven over `opencode serve --stdio`.
//!
//! The server runs with the user's own config, agents and login. One server serves every agent: it
//! costs a few hundred MB, and it takes the directory per session. Its MCP servers are per
//! directory, not per session, so each agent's wot server gets a name of its own, and session
//! permission rules hide all the others from it. It stops with the last agent.

mod translate;

#[cfg(all(test, unix))]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::Method;
use serde_json::{Value, json};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;
use wot_protocol::{ApprovalDecision, ApprovalMode, Attachment, EffortChoice};

use self::translate::{Act, Pending, State, answer_of};
use super::{
    Adapter, AgentEvent, AgentOptions, AgentSession, Delivery, McpCommand, OpenSpec, Opened,
    WorkError,
};
use crate::llm::cli_process::allowlisted_env;
use crate::llm::opencode_server::serve;
use crate::llm::sse::SseParser;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// A new directory loads its plugins, agents and models in the background; how long to wait.
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const READY_POLL: Duration = Duration::from_millis(100);
/// Largest file the server takes inline.
const MAX_FILE: u64 = 20 * 1024 * 1024;
const DENIED: &str = "The user declined this. Continue without it.";

#[derive(Default)]
pub struct OpenCode {}

type Inbox = mpsc::UnboundedSender<Value>;

/// Who gets the events of which session.
#[derive(Default)]
struct Routes {
    roots: HashMap<String, Inbox>,
    /// Sub-agent session -> the root it descends from.
    children: HashMap<String, String>,
    dead: bool,
}

impl Routes {
    fn dispatch(&mut self, event: Value) {
        let data = &event["data"];
        let session = data["sessionID"]
            .as_str()
            .or_else(|| data["form"]["sessionID"].as_str());
        let Some(session) = session else { return };
        if event["type"] == "session.created"
            && let Some(parent) = data["parentID"].as_str()
        {
            let root = self.children.get(parent).map_or(parent, String::as_str);
            if self.roots.contains_key(root) {
                let root = root.to_owned();
                self.children.insert(session.to_owned(), root);
            }
        }
        let root = self.children.get(session).map_or(session, String::as_str);
        if let Some(inbox) = self.roots.get(root) {
            let _ = inbox.send(event);
        }
    }

    fn remove(&mut self, root: &str) {
        self.roots.remove(root);
        self.children.retain(|_, r| r != root);
    }

    fn fail(&mut self) {
        self.dead = true;
        for inbox in self.roots.values() {
            let _ = inbox.send(json!({"type": "wot.exited"}));
        }
        self.roots.clear();
        self.children.clear();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Server {
    url: String,
    password: String,
    http: reqwest::Client,
    process: Option<(Child, ChildStdin)>,
    routes: Arc<Mutex<Routes>>,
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

enum CallError {
    /// 404.
    Missing,
    Failed(String),
}

impl From<CallError> for WorkError {
    fn from(e: CallError) -> Self {
        match e {
            CallError::Missing => {
                WorkError::Failed("OpenCode no longer has this conversation".to_owned())
            }
            CallError::Failed(why) => WorkError::Failed(why),
        }
    }
}

fn failed(why: impl std::fmt::Display) -> WorkError {
    WorkError::Failed(why.to_string())
}

/// Percent-encoding for a query value or a `file:` path (`keep`: characters left as they are).
fn encode(text: &str, keep: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || keep.as_bytes().contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn located(path: &str, dir: &str) -> String {
    format!("{path}?location%5Bdirectory%5D={}", encode(dir, "/"))
}

async fn command_output(command: &str, env: &[(String, String)]) -> Result<String, WorkError> {
    let mut cmd = Command::new(command);
    cmd.arg("--version")
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let run = tokio::time::timeout(Duration::from_secs(10), cmd.output()).await;
    let out = run
        .map_err(|_| failed("OpenCode did not answer `--version`"))?
        .map_err(|e| failed(format!("could not run OpenCode: {e}")))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The major version in `opencode v2.7.0` or `1.4.3`.
fn major(version: &str) -> Option<u32> {
    let word = version.split_whitespace().last()?;
    word.trim_start_matches('v').split('.').next()?.parse().ok()
}

impl Server {
    async fn start(command: &str) -> Result<Arc<Self>, WorkError> {
        let mut env = allowlisted_env(&[]);
        for key in ["SSH_AUTH_SOCK", "OPENCODE_CONFIG", "OPENCODE_CONFIG_DIR"] {
            if let Ok(value) = std::env::var(key) {
                env.push((key.to_owned(), value));
            }
        }
        let version = command_output(command, &env).await?;
        if major(&version).is_some_and(|v| v < 2) {
            return Err(failed(format!(
                "OpenCode {} is too old: agents need version 2. Run `opencode upgrade`.",
                version.trim()
            )));
        }
        let mut cmd = Command::new(command);
        cmd.env_clear()
            .envs(env.iter().map(|(k, v)| (k, v)))
            .kill_on_drop(true);
        if let Some(home) = std::env::var_os("HOME") {
            cmd.current_dir(home);
        }
        let running = serve(cmd)
            .await
            .map_err(|why| failed(format!("could not start the OpenCode server: {why}")))?;
        let server = Self {
            url: running.url,
            password: running.password,
            http: running.http,
            process: Some(running.process),
            routes: Arc::default(),
        };

        // One subscription for everything, live before anything is asked.
        let events = server.request(Method::GET, "/event").send().await;
        let events = events
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| failed(format!("OpenCode events: {e}")))?;
        let routes = server.routes.clone();
        tokio::spawn(async move {
            let mut stream = events.bytes_stream();
            let mut sse = SseParser::default();
            while let Some(Ok(chunk)) = stream.next().await {
                for data in sse.push(&chunk) {
                    if let Ok(event) = serde_json::from_str(&data) {
                        lock(&routes).dispatch(event);
                    }
                }
            }
            lock(&routes).fail();
        });
        Ok(Arc::new(server))
    }

    /// The running server for `command`, starting one when there is none.
    async fn shared(command: &str) -> Result<Arc<Self>, WorkError> {
        static OPEN: tokio::sync::Mutex<Vec<(String, Weak<Server>)>> =
            tokio::sync::Mutex::const_new(Vec::new());
        let mut open = OPEN.lock().await;
        open.retain(|(_, s)| s.upgrade().is_some_and(|s| !lock(&s.routes).dead));
        if let Some(server) = open
            .iter()
            .find(|(c, _)| c == command)
            .and_then(|(_, s)| s.upgrade())
        {
            return Ok(server);
        }
        let server = Self::start(command).await?;
        open.push((command.to_owned(), Arc::downgrade(&server)));
        Ok(server)
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}/api{path}", self.url))
            .basic_auth("opencode", Some(&self.password))
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, CallError> {
        let mut request = self.request(method, path).timeout(CALL_TIMEOUT);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let lost = |e: reqwest::Error| CallError::Failed(format!("lost the OpenCode server: {e}"));
        let response = request.send().await.map_err(lost)?;
        let status = response.status();
        let text = response.text().await.map_err(lost)?;
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        match status.as_u16() {
            200..=299 => Ok(value),
            404 => Err(CallError::Missing),
            _ => {
                let why = value["message"].as_str().unwrap_or(&text);
                let why: String = why.chars().take(500).collect();
                Err(CallError::Failed(format!("OpenCode error {status}: {why}")))
            }
        }
    }
}

/// The MCP server's name on the shared server: its own name plus a suffix no other agent has.
fn unique_name(mcp: &McpCommand) -> Result<String, WorkError> {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).map_err(failed)?;
    let suffix: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{}-{suffix}", mcp.name))
}

fn rule(action: &str, effect: &str) -> Value {
    json!({"action": action, "resource": "*", "effect": effect})
}

/// The session's permission rules (the last match wins). `agent`: the rules of the user's agent,
/// repeated after ours so that what they deny or ask about stays that way. `mcp`: the shared name
/// prefix of the wot servers and this session's own server.
fn rules(mode: ApprovalMode, agent: &[Value], mcp: Option<(&str, &str)>) -> Vec<Value> {
    let mut out = Vec::new();
    // Yolo needs no rules: whatever OpenCode still asks about is allowed as it comes.
    if mode != ApprovalMode::Yolo {
        out.push(rule("*", "ask"));
        for action in [
            "read",
            "glob",
            "grep",
            "question",
            "skill",
            "subagent",
            "websearch",
        ] {
            out.push(rule(action, "allow"));
        }
        if mode == ApprovalMode::Auto {
            out.push(rule("edit", "allow"));
        }
        let blanket = rule("*", "allow");
        out.extend(agent.iter().filter(|r| **r != blanket).cloned());
    }
    if let Some((prefix, own)) = mcp {
        out.push(rule(&format!("{prefix}-*"), "deny"));
        // The daemon decides what its own tools need.
        out.push(rule(&format!("{own}_*"), "allow"));
    }
    out
}

fn effort_name(effort: EffortChoice) -> Option<&'static str> {
    Some(match effort {
        EffortChoice::Auto => return None,
        EffortChoice::None => "none",
        EffortChoice::Minimal => "minimal",
        EffortChoice::Low => "low",
        EffortChoice::Medium => "medium",
        EffortChoice::High => "high",
        EffortChoice::XHigh => "xhigh",
        EffortChoice::Max => "max",
    })
}

struct Inner {
    server: Arc<Server>,
    id: String,
    /// The directory OpenCode has the session in.
    dir: String,
    state: Mutex<State>,
    /// For our own events, in order with the server's.
    inbox: Inbox,
    options: Mutex<AgentOptions>,
    /// The user's agent's own permission rules.
    agent_rules: Vec<Value>,
    mcp: Option<(String, String)>,
    closed: AtomicBool,
}

impl Inner {
    fn path(&self, rest: &str) -> String {
        format!("/session/{}{rest}", self.id)
    }

    async fn apply_rules(&self, mode: ApprovalMode) -> Result<(), WorkError> {
        let mcp = self.mcp.as_ref().map(|(p, o)| (p.as_str(), o.as_str()));
        let body = json!({"permissions": rules(mode, &self.agent_rules, mcp)});
        self.server
            .call(Method::PATCH, &self.path(""), Some(body))
            .await?;
        Ok(())
    }

    /// Switch to the model and effort asked for; an effort the model lacks is left out.
    async fn apply_model(&self, options: &AgentOptions) -> Result<(), WorkError> {
        let effort = options.effort.and_then(effort_name);
        if options.model.is_none() && effort.is_none() {
            return Ok(());
        }
        let asked = match &options.model {
            Some(m) => m.clone(),
            None => {
                let path = located("/model/default", &self.dir);
                let default = self.server.call(Method::GET, &path, None).await?;
                let data = &default["data"];
                let (Some(provider), Some(id)) = (data["providerID"].as_str(), data["id"].as_str())
                else {
                    return Ok(());
                };
                format!("{provider}/{id}")
            }
        };
        let (name, own_variant) = match asked.split_once('#') {
            Some((name, v)) => (name, Some(v)),
            None => (asked.as_str(), None),
        };
        let (provider, id) = name.split_once('/').unwrap_or(("opencode", name));
        let path = located("/model", &self.dir);
        let list = self.server.call(Method::GET, &path, None).await?;
        let mut models = list["data"].as_array().into_iter().flatten();
        let found = models.find(|m| m["providerID"] == provider && m["id"] == id);
        let mut choice = json!({"providerID": provider, "id": id});
        let has = |v: &str| {
            let variants = found.and_then(|m| m["variants"].as_array());
            variants.is_some_and(|l| l.iter().any(|x| x["id"] == v))
        };
        // The model list can lag plugin settlement, so a model missing from it may still work:
        // keep the effort and let the server refuse an unknown model at the next turn.
        let variant = match found {
            Some(_) => effort.filter(|e| has(e)).or(own_variant),
            None => effort.or(own_variant),
        };
        if let Some(variant) = variant {
            choice["variant"] = json!(variant);
        }
        let body = json!({"model": choice});
        self.server
            .call(Method::POST, &self.path("/model"), Some(body))
            .await?;
        Ok(())
    }

    async fn reply(
        &self,
        session: &str,
        request: &str,
        decision: &str,
        message: Option<&str>,
    ) -> Result<(), CallError> {
        let path = format!("/session/{session}/permission/{request}/reply");
        let mut body = json!({"decision": decision});
        if let Some(message) = message {
            body["message"] = json!(message);
        }
        self.server.call(Method::POST, &path, Some(body)).await?;
        Ok(())
    }

    async fn stop(&self, session: &str) -> Result<(), CallError> {
        let path = format!("/session/{session}/interrupt");
        self.server
            .call(Method::POST, &path, Some(json!({})))
            .await?;
        Ok(())
    }

    async fn interrupt(&self) -> Result<(), WorkError> {
        let (running, turn) = {
            let state = lock(&self.state);
            if !state.in_turn() {
                return Ok(());
            }
            (state.running_sessions(), state.turns)
        };
        let mut result = Ok(());
        for session in running {
            if let Err(e) = self.stop(&session).await {
                result = Err(e.into());
            }
        }
        // OpenCode says nothing when only sub-agents ran, so the turn is ended here.
        let _ = self
            .inbox
            .send(json!({"type": "wot.interrupt", "turn": turn}));
        result
    }

    async fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.interrupt().await;
        if let Some((_, own)) = &self.mcp {
            let path = located(&format!("/experimental/mcp/{own}"), &self.dir);
            let _ = self.server.call(Method::DELETE, &path, None).await;
        }
        lock(&self.server.routes).remove(&self.id);
        let _ = self.inbox.send(json!({"type": "wot.close"}));
    }
}

/// Feeds the session's events through the translator.
async fn pump(
    inner: Arc<Inner>,
    mut events: mpsc::UnboundedReceiver<Value>,
    out: mpsc::Sender<AgentEvent>,
) {
    while let Some(event) = events.recv().await {
        if event["type"] == "wot.close" {
            break;
        }
        let acts = lock(&inner.state).apply(&event);
        for act in acts {
            match act {
                Act::Emit(event) => {
                    let _ = out.send(event).await;
                }
                Act::Reply {
                    session,
                    request,
                    ok,
                } => {
                    let (decision, why) = if ok {
                        ("once", None)
                    } else {
                        ("reject", Some(DENIED))
                    };
                    if let Err(CallError::Failed(why)) =
                        inner.reply(&session, &request, decision, why).await
                    {
                        tracing::warn!(%why, "OpenCode permission not answered");
                    }
                }
                Act::Interrupt(session) => {
                    let _ = inner.stop(&session).await;
                }
            }
        }
        if event["type"] == "wot.exited" {
            break;
        }
    }
}

struct Session(Arc<Inner>);

impl Drop for Session {
    fn drop(&mut self) {
        let inner = self.0.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move { inner.close().await });
        }
    }
}

/// The prompt body: files the model can take go along, the others are named by path.
fn prompt(text: &str, attachments: &[Attachment]) -> Value {
    let mut text = text.to_owned();
    let mut files = Vec::new();
    for a in attachments {
        let inline = a.mime.starts_with("image/")
            || a.mime.starts_with("text/")
            || a.mime == "application/pdf";
        if inline && a.size <= MAX_FILE {
            let uri = format!("file://{}", encode(&a.path, "/:"));
            files.push(json!({"uri": uri, "name": a.name}));
        } else {
            text.push_str(&format!("\n\nAttached file: {}", a.path));
        }
    }
    json!({"text": text, "files": files, "delivery": "steer"})
}

#[async_trait]
impl AgentSession for Session {
    async fn send(
        &self,
        text: &str,
        attachments: &[Attachment],
        delivery: Delivery,
    ) -> Result<(), WorkError> {
        let inner = &self.0;
        if inner.closed.load(Ordering::SeqCst) {
            return Err(failed("the session is closed"));
        }
        {
            let mut state = lock(&inner.state);
            match delivery {
                Delivery::Turn if !state.begin() => {
                    return Err(failed("a turn is already running"));
                }
                Delivery::Steer if !state.in_turn() => {
                    return Err(failed("the turn has already ended"));
                }
                _ => {}
            }
            state.posting += 1;
        }
        let path = inner.path("/prompt");
        let sent = inner
            .server
            .call(Method::POST, &path, Some(prompt(text, attachments)))
            .await;
        if let Err(e) = sent {
            let mut state = lock(&inner.state);
            state.posting = state.posting.saturating_sub(1);
            match delivery {
                Delivery::Turn => state.abandon(),
                Delivery::Steer => {
                    let _ = inner.inbox.send(json!({"type": "wot.recheck"}));
                }
            }
            return Err(e.into());
        }
        Ok(())
    }

    async fn configure(&self, options: &AgentOptions) -> Result<(), WorkError> {
        let inner = &self.0;
        let before = lock(&inner.options).clone();
        if (&before.model, before.effort) != (&options.model, options.effort) {
            inner.apply_model(options).await?;
        }
        if before.mode != options.mode {
            inner.apply_rules(options.mode).await?;
            lock(&inner.state).mode = options.mode;
        }
        *lock(&inner.options) = options.clone();
        Ok(())
    }

    async fn interrupt(&self) -> Result<(), WorkError> {
        self.0.interrupt().await
    }

    async fn answer_permission(
        &self,
        id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), WorkError> {
        let inner = &self.0;
        let session = {
            let mut state = lock(&inner.state);
            let Some(Pending::Permission { .. }) = state.pending.get(id) else {
                return Err(failed("that request is no longer waiting"));
            };
            let Some(Pending::Permission {
                session,
                action,
                save,
            }) = state.pending.remove(id)
            else {
                unreachable!("checked above")
            };
            if decision == ApprovalDecision::ApproveForSession {
                let new = save.into_iter().map(|p| (action.clone(), p));
                state.allowed.extend(new);
            }
            session
        };
        let (reply, why) = match decision {
            ApprovalDecision::Deny => ("reject", Some(DENIED)),
            _ => ("once", None),
        };
        inner.reply(&session, id, reply, why).await?;
        Ok(())
    }

    async fn answer_question(
        &self,
        id: &str,
        answers: Option<Vec<Vec<String>>>,
    ) -> Result<(), WorkError> {
        let inner = &self.0;
        let (session, fields) = {
            let mut state = lock(&inner.state);
            match state.pending.remove(id) {
                Some(Pending::Question { session, fields }) => (session, fields),
                other => {
                    if let Some(other) = other {
                        state.pending.insert(id.to_owned(), other);
                    }
                    return Err(failed("that question is no longer waiting"));
                }
            }
        };
        let path = format!("/session/{session}/form/{id}");
        let body = json!({"answer": answer_of(&fields, answers.as_deref())});
        let sent = inner
            .server
            .call(Method::POST, &format!("{path}/reply"), Some(body))
            .await;
        match sent {
            Ok(_) => Ok(()),
            // A form that takes no words for "no" is cancelled, which also stops the turn.
            Err(_) if answers.is_none() => {
                inner.server.call(Method::DELETE, &path, None).await?;
                Ok(())
            }
            Err(e) => {
                let mut state = lock(&inner.state);
                let pending = Pending::Question { session, fields };
                state.pending.insert(id.to_owned(), pending);
                Err(e.into())
            }
        }
    }

    async fn close(&self) {
        self.0.close().await;
    }
}

/// OpenCode loads a directory's plugins, agents and models in the background. Until that
/// settles `/agent` and `/model` are empty, the session has none of the user's agent rules and
/// the first turn fails with "Model unavailable". Wait for both lists before setting up.
async fn wait_ready(server: &Server, dir: &str) -> Result<(), WorkError> {
    let agents = located("/agent", dir);
    let models = located("/model", dir);
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        let (agents, models) = tokio::join!(
            server.call(Method::GET, &agents, None),
            server.call(Method::GET, &models, None)
        );
        let loaded = |list: Result<Value, CallError>| match list {
            Ok(v) => Ok(v["data"].as_array().is_some_and(|l| !l.is_empty())),
            Err(CallError::Failed(why)) => Err(why),
            Err(CallError::Missing) => Ok(false),
        };
        match (loaded(agents), loaded(models)) {
            (Ok(true), Ok(true)) => return Ok(()),
            (Err(why), _) | (_, Err(why)) => return Err(WorkError::Failed(why)),
            _ if Instant::now() >= deadline => {
                return Err(failed(
                    "OpenCode did not finish loading this workspace in time",
                ));
            }
            _ => tokio::time::sleep(READY_POLL).await,
        }
    }
}

/// Permission rules of the agent new sessions use.
async fn agent_rules(server: &Server, dir: &str) -> Result<Vec<Value>, WorkError> {
    let config = server
        .call(Method::GET, &located("/config", dir), None)
        .await;
    let default = config.ok().and_then(|c| {
        let entries = c.as_array().or_else(|| c["data"].as_array())?;
        let named = entries.iter().rev().find_map(|e| {
            let info = e.get("info").unwrap_or(e);
            info["default_agent"].as_str()
        });
        named.map(str::to_owned)
    });
    let agents = server
        .call(Method::GET, &located("/agent", dir), None)
        .await?;
    let name = default.as_deref().unwrap_or("build");
    let list = agents["data"].as_array();
    let agent = list.and_then(|l| l.iter().find(|a| a["id"] == name));
    Ok(agent
        .and_then(|a| a["permissions"].as_array().cloned())
        .unwrap_or_default())
}

async fn add_mcp(
    server: &Server,
    dir: &str,
    name: &str,
    mcp: &McpCommand,
) -> Result<(), WorkError> {
    let mut command = vec![mcp.command.to_string_lossy().into_owned()];
    command.extend(mcp.args.iter().cloned());
    let env: serde_json::Map<String, Value> =
        mcp.env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    // Added at run time, so its environment reaches no config file and no shell.
    let body = json!({"config": {
        "type": "local", "command": command, "environment": env, "codemode": false,
    }});
    let path = located(&format!("/experimental/mcp/{name}"), dir);
    server.call(Method::PUT, &path, Some(body)).await?;
    // It connects in the background; the first prompt should already see its tools.
    for _ in 0..50 {
        let list = server
            .call(Method::GET, &located("/mcp", dir), None)
            .await?;
        let mut servers = list["data"].as_array().into_iter().flatten();
        let status = servers.find(|s| s["name"] == name);
        match status.and_then(|s| s["status"]["status"].as_str()) {
            Some("pending") | None => tokio::time::sleep(Duration::from_millis(100)).await,
            Some("connected") => break,
            Some(other) => {
                tracing::warn!(status = other, "wot's MCP server did not connect");
                break;
            }
        }
    }
    Ok(())
}

#[async_trait]
impl Adapter for OpenCode {
    async fn open(&self, spec: OpenSpec) -> Result<Opened, WorkError> {
        let server = Server::shared(&spec.command).await?;
        let cwd = spec.cwd.to_string_lossy().into_owned();
        let found = match &spec.resume {
            Some(id) => {
                if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    return Err(WorkError::ResumeLost);
                }
                server
                    .call(Method::GET, &format!("/session/{id}"), None)
                    .await
                    .map_err(|e| match e {
                        CallError::Missing => WorkError::ResumeLost,
                        e => e.into(),
                    })?
            }
            None => {
                let body = json!({"location": {"directory": cwd}});
                server.call(Method::POST, "/session", Some(body)).await?
            }
        };
        let id = found["data"]["id"]
            .as_str()
            .filter(|id| id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .ok_or_else(|| failed("OpenCode made no session"))?
            .to_owned();
        let dir = found["data"]["location"]["directory"]
            .as_str()
            .unwrap_or(&cwd)
            .to_owned();

        let (inbox, events) = mpsc::unbounded_channel();
        let (out, rx) = mpsc::channel(256);
        let mcp = match &spec.mcp {
            Some(m) => Some((m.name.clone(), unique_name(m)?)),
            None => None,
        };
        let state = State::new(id.clone(), PathBuf::from(&dir), spec.options.mode);
        lock(&server.routes).roots.insert(id.clone(), inbox.clone());
        let mut inner = Inner {
            agent_rules: Vec::new(),
            server,
            id: id.clone(),
            dir,
            state: Mutex::new(state),
            inbox,
            options: Mutex::new(spec.options.clone()),
            mcp,
            closed: AtomicBool::new(false),
        };
        let ready = async {
            wait_ready(&inner.server, &inner.dir).await?;
            if let (Some((_, own)), Some(command)) = (&inner.mcp, &spec.mcp) {
                add_mcp(&inner.server, &inner.dir, own, command).await?;
            }
            inner.agent_rules = agent_rules(&inner.server, &inner.dir).await?;
            inner.apply_rules(spec.options.mode).await?;
            inner.apply_model(&spec.options).await?;
            let path = format!("/experimental/session/{id}/instructions/entries/wot");
            if spec.instructions.is_empty() {
                let _ = inner.server.call(Method::DELETE, &path, None).await;
            } else {
                let body = json!({"value": spec.instructions});
                inner.server.call(Method::PUT, &path, Some(body)).await?;
            }
            Ok::<_, WorkError>(())
        };
        if let Err(e) = ready.await {
            if spec.resume.is_none() {
                let _ = inner
                    .server
                    .call(Method::DELETE, &inner.path(""), None)
                    .await;
            }
            inner.close().await;
            return Err(e);
        }
        let _ = out.try_send(AgentEvent::NativeId(id));
        let inner = Arc::new(inner);
        tokio::spawn(pump(inner.clone(), events, out));
        Ok((Arc::new(Session(inner)), rx))
    }
}
