#![cfg(unix)]
//! Coding agents' tools end to end: `wot work-mcp` against a real in-process daemon, with the
//! Work runtime faked.

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use wot_client::{Client, ClientError};
use wot_core::settings::Settings;
use wot_core::testing::ScriptedLlm;
use wot_core::work::tools::fake::FakeHost;
use wot_core::work::tools::{Caller, MCP_COMMAND, TOKEN_ENV};
use wot_core::{journal::Journal, memory::MemoryStore, store::Store};
use wot_daemon::{Daemon, FixedProvider, server, socket};
use wot_protocol::*;

const TOKEN: &str = "agent-token";

struct Env {
    daemon: Arc<Daemon>,
    host: Arc<FakeHost>,
    /// The calling agent's session.
    session: SessionId,
    dir: std::path::PathBuf,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.daemon.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn start(mode: ApprovalMode, depth: u32) -> Env {
    let tail: String = TurnId::new().0.chars().rev().take(8).collect();
    let dir = std::path::PathBuf::from(format!("/tmp/wm-{tail}"));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_in_memory().unwrap();
    let bot = BotId("default".into());
    let session = store.create_session(&bot, None).unwrap();
    let daemon = Daemon::new(
        Arc::new(Journal::new(store)),
        Arc::new(FixedProvider(ScriptedLlm::new(vec![]))),
        Settings::default,
        dir.join("bots"),
        Arc::new(MemoryStore::open_in_memory().unwrap()),
    );
    let mut host = FakeHost::new();
    host.tokens.push((
        TOKEN.into(),
        Caller {
            session: session.clone(),
            bot,
            depth,
            workspace: None,
            mode,
        },
    ));
    let host = Arc::new(host);
    daemon.set_work_door(host.clone());
    tokio::spawn(server::serve(
        socket::bind(&dir.join("s")).await.unwrap(),
        daemon.clone(),
    ));
    Env {
        daemon,
        host,
        session,
        dir,
    }
}

struct Mcp {
    _child: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
}

impl Mcp {
    fn spawn(env: &Env, token: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_wot"))
            .arg(MCP_COMMAND)
            .env(TOKEN_ENV, token)
            .env("WOT_SOCKET", env.dir.join("s"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        Self {
            stdin: child.stdin.take().unwrap(),
            stdout: BufReader::new(child.stdout.take().unwrap()).lines(),
            _child: child,
        }
    }

    async fn send(&mut self, msg: Value) {
        let line = format!("{msg}\n");
        self.stdin.write_all(line.as_bytes()).await.unwrap();
    }

    async fn recv(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(20), self.stdout.next_line())
            .await
            .expect("no reply")
            .unwrap()
            .expect("closed");
        serde_json::from_str(&line).unwrap()
    }

    async fn request(&mut self, id: u32, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        let reply = self.recv().await;
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    /// `(is_error, text)` of a tool call.
    async fn call(&mut self, id: u32, name: &str, args: Value) -> (bool, String) {
        let reply = self
            .request(id, "tools/call", json!({"name": name, "arguments": args}))
            .await;
        result(&reply)
    }
}

fn result(reply: &Value) -> (bool, String) {
    let r = &reply["result"];
    (
        r["isError"].as_bool().unwrap(),
        r["content"][0]["text"].as_str().unwrap().to_owned(),
    )
}

/// The card waiting in the calling agent's session.
async fn card(env: &Env) -> PendingApproval {
    for _ in 0..400 {
        let snap = env.daemon.journal().store().snapshot(&env.session).unwrap();
        if let Some(p) = snap.0.pending_approvals.first() {
            return p.clone();
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no card");
}

async fn no_card(env: &Env) {
    for _ in 0..400 {
        let snap = env.daemon.journal().store().snapshot(&env.session).unwrap();
        if snap.0.pending_approvals.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the card stayed");
}

fn start_args() -> Value {
    json!({"name": "start", "arguments": {"task": "fix it", "provider": "opencode"}})
}

#[tokio::test]
async fn initialize_list_and_call() {
    let env = start(ApprovalMode::Yolo, 1).await;
    let mut mcp = Mcp::spawn(&env, TOKEN);
    let init = mcp
        .request(1, "initialize", json!({"protocolVersion": "2025-06-18"}))
        .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    mcp.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        .await;
    let list = mcp.request(2, "tools/list", json!({})).await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["overview", "whoami", "start", "read", "send", "stop"]
    );
    let (err, text) = mcp.call(3, "whoami", json!({})).await;
    assert!(!err && text.contains("depth 1 of 2"), "{text}");
    let (err, text) = mcp.call(4, "overview", json!({})).await;
    assert!(!err && text.contains("demo (id p1)"), "{text}");
    let (err, text) = mcp
        .call(5, "start", start_args()["arguments"].clone())
        .await;
    assert!(!err && text.contains("Started agent a1"), "{text}");
    // Identity is the token's, whatever the arguments claim.
    assert_eq!(env.host.started.lock().unwrap()[0].0.session, env.session);
    let unknown = mcp.request(6, "resources/list", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32601);
}

#[tokio::test]
async fn ask_mode_waits_for_the_user_without_blocking() {
    let env = start(ApprovalMode::Ask, 1).await;
    let mut mcp = Mcp::spawn(&env, TOKEN);
    let mut user = Client::connect(&env.dir.join("s"), "test").await.unwrap();

    for (id, decision) in [
        (1, ApprovalDecision::Deny),
        (3, ApprovalDecision::ApproveOnce),
    ] {
        mcp.send(
            json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": start_args()}),
        )
        .await;
        let pending = card(&env).await;
        assert!(pending.summary.contains("fix it") && !pending.session_approvable);
        // Other calls are answered while the card waits.
        let (err, _) = mcp.call(id + 1, "whoami", json!({})).await;
        assert!(!err);
        user.request(Op::Approve {
            approval: pending.id,
            decision,
        })
        .await
        .unwrap();
        let (err, text) = result(&mcp.recv().await);
        assert_eq!(err, decision == ApprovalDecision::Deny, "{text}");
        no_card(&env).await;
    }
    assert_eq!(env.host.started.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_cancelled_call_or_finished_turn_withdraws_the_card() {
    let env = start(ApprovalMode::Ask, 1).await;
    let mut mcp = Mcp::spawn(&env, TOKEN);
    mcp.send(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": start_args()}))
        .await;
    card(&env).await;
    mcp.send(
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}),
    )
    .await;
    no_card(&env).await;

    mcp.send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": start_args()}))
        .await;
    card(&env).await;
    let turn = TurnId::new();
    env.daemon
        .journal()
        .append(&env.session, &SessionEvent::TurnCompleted { turn }, None)
        .unwrap();
    let (err, text) = result(&mcp.recv().await);
    assert!(err && text.contains("withdrawn"), "{text}");
    let snap = env.daemon.journal().store().snapshot(&env.session).unwrap();
    assert_eq!(snap.0.status, SessionStatus::Idle);
    assert!(env.host.started.lock().unwrap().is_empty());
}

#[tokio::test]
async fn limits_reach_the_agent_as_errors() {
    let env = start(ApprovalMode::Yolo, 2).await;
    let mut mcp = Mcp::spawn(&env, TOKEN);
    let (err, text) = mcp
        .call(1, "start", start_args()["arguments"].clone())
        .await;
    assert!(err && text.contains("levels deep"), "{text}");

    let env = start(ApprovalMode::Yolo, 1).await;
    *env.host.refuse.lock().unwrap() = Some("6 agents are already running: wait".into());
    let mut mcp = Mcp::spawn(&env, TOKEN);
    let (err, text) = mcp
        .call(1, "start", start_args()["arguments"].clone())
        .await;
    assert!(
        err && text == "6 agents are already running: wait",
        "{text}"
    );
}

#[tokio::test]
async fn an_agent_token_opens_only_its_tools() {
    let env = start(ApprovalMode::Yolo, 1).await;
    let sock = env.dir.join("s");
    let refused = |r: Result<ServerMessage, ClientError>| {
        assert!(
            matches!(
                r,
                Err(ClientError::Server {
                    code: ErrorCode::Unauthorized,
                    ..
                })
            ),
            "{r:?}"
        );
    };

    let mut agent = Client::connect_as_agent(&sock, TOKEN).await.unwrap();
    for op in [
        Op::ListSessions,
        Op::ListWork,
        Op::Subscribe {
            session: env.session.clone(),
            since_seq: None,
        },
        Op::Approve {
            approval: ApprovalId::new(),
            decision: ApprovalDecision::ApproveOnce,
        },
        Op::Hello {
            client: "x".into(),
            protocol_version: PROTOCOL_VERSION,
            token: None,
            capabilities: Vec::new(),
        },
    ] {
        refused(agent.request(op).await);
    }

    assert!(Client::connect_as_agent(&sock, "guess").await.is_err());
    let mut mcp = Mcp::spawn(&env, "guess");
    let (err, text) = mcp.call(1, "overview", json!({})).await;
    assert!(err && text.contains("unknown token"), "{text}");

    // The user's own connection is not an agent.
    let mut user = Client::connect(&sock, "test").await.unwrap();
    refused(
        user.request(Op::WorkTool {
            name: "overview".into(),
            args: json!({}),
        })
        .await,
    );
}
