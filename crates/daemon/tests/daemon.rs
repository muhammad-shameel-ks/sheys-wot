//! End-to-end tests: real Unix socket, real `wot-client`, scripted model.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use wot_client::{Client, ClientError};
use wot_core::llm::LlmError;
use wot_core::llm::LlmEvent;
use wot_core::settings::Settings;
use wot_core::testing::{ScriptedLlm, call, say};
use wot_core::{journal::Journal, store::Store};
use wot_daemon::{Daemon, FixedProvider, LlmProvider, server, socket};
use wot_protocol::*;

/// Unix socket paths are limited to ~100 bytes, so keep the directory name short.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let tail: String = TurnId::new().0.chars().rev().take(8).collect();
        let p = std::env::temp_dir().join(format!("wd-{tail}"));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Env {
    daemon: Arc<Daemon>,
    llm: Arc<ScriptedLlm>,
    socket: PathBuf,
    ws: PathBuf,
    _dir: Dir,
}

async fn start_with(
    scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    settings: Settings,
    provider: Option<Arc<dyn LlmProvider>>,
) -> Env {
    let dir = Dir::new();
    let ws = dir.0.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let socket_path = dir.0.join("d.sock");

    let llm = ScriptedLlm::new(scripts);
    let provider = provider.unwrap_or_else(|| Arc::new(FixedProvider(llm.clone())));
    let bots_root = dir.0.join("bots");
    let daemon = Daemon::new(
        Arc::new(Journal::new(Store::open_in_memory().unwrap())),
        provider,
        move || settings.clone(),
        move |bot| bots_root.join(bot),
    );
    let listener = socket::bind(&socket_path).await.unwrap();
    tokio::spawn(server::serve(listener, daemon.clone()));
    Env {
        daemon,
        llm,
        socket: socket_path,
        ws,
        _dir: dir,
    }
}

async fn start(scripts: Vec<Result<Vec<LlmEvent>, LlmError>>) -> Env {
    start_with(scripts, Settings::default(), None).await
}

async fn connect(env: &Env) -> Client {
    Client::connect(&env.socket, "test").await.unwrap()
}

async fn new_session(c: &mut Client, ws: &Path) -> SessionId {
    match c
        .request(Op::CreateSession {
            bot: BotId("default".into()),
            workspace: Some(ws.to_string_lossy().into()),
        })
        .await
        .unwrap()
    {
        ServerMessage::SessionCreated { session, .. } => session,
        other => panic!("unexpected {other:?}"),
    }
}

async fn subscribe(c: &mut Client, s: &SessionId, since_seq: Option<u64>) {
    c.request(Op::Subscribe {
        session: s.clone(),
        since_seq,
    })
    .await
    .unwrap();
}

async fn send(
    c: &mut Client,
    s: &SessionId,
    text: &str,
    key: &str,
    options: TurnOptions,
) -> Result<(), ClientError> {
    c.request(Op::SendMessage {
        session: s.clone(),
        text: text.into(),
        idempotency_key: key.into(),
        options,
    })
    .await
    .map(|_| ())
}

fn kind(e: &SessionEvent) -> String {
    serde_json::to_value(e).unwrap()["type"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn is_terminal(e: &SessionEvent) -> bool {
    matches!(
        e,
        SessionEvent::TurnCompleted { .. }
            | SessionEvent::TurnFailed { .. }
            | SessionEvent::Paused { .. }
    )
}

/// Read deltas until the turn ends, answering approvals with `decision`.
async fn drain(c: &mut Client, decision: ApprovalDecision) -> Vec<(u64, SessionEvent)> {
    let mut out = Vec::new();
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(10), c.recv())
            .await
            .expect("timed out waiting for the turn to finish")
            .unwrap();
        if let ServerMessage::Delta { seq, event, .. } = msg {
            if let SessionEvent::ApprovalRequested { approval } = &event {
                c.send(Op::Approve {
                    approval: approval.id.clone(),
                    decision,
                })
                .await
                .unwrap();
            }
            let done = is_terminal(&event);
            out.push((seq, event));
            if done {
                return out;
            }
        }
    }
}

fn kinds(events: &[(u64, SessionEvent)]) -> Vec<String> {
    events.iter().map(|(_, e)| kind(e)).collect()
}

#[tokio::test]
async fn handshake_lists_bots_and_sessions() {
    let env = start(vec![]).await;
    let mut c = connect(&env).await;
    assert!(!c.server_version().is_empty());

    match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => assert_eq!(bots[0].id.0, "default"),
        other => panic!("{other:?}"),
    }
    let s = new_session(&mut c, &env.ws).await;
    match c.request(Op::ListSessions).await.unwrap() {
        ServerMessage::Sessions { sessions, .. } => {
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].id, s);
            assert!(sessions[0].workspace.as_deref().unwrap().ends_with("ws"));
        }
        other => panic!("{other:?}"),
    }
}

/// Talk raw NDJSON to check what a hostile or old client would see.
async fn raw_lines(path: &Path, send: &[&str]) -> Vec<serde_json::Value> {
    let stream = UnixStream::connect(path).await.unwrap();
    let (rd, mut wr) = stream.into_split();
    for line in send {
        wr.write_all(format!("{line}\n").as_bytes()).await.unwrap();
    }
    let mut lines = BufReader::new(rd).lines();
    let mut out = Vec::new();
    while let Ok(Ok(Some(l))) =
        tokio::time::timeout(Duration::from_secs(2), lines.next_line()).await
    {
        out.push(serde_json::from_str(&l).unwrap());
    }
    out
}

#[tokio::test]
async fn rejects_wrong_protocol_and_ops_before_hello() {
    let env = start(vec![]).await;

    let out = raw_lines(
        &env.socket,
        &[r#"{"req_id":"r1","op":{"type":"hello","client":"x","protocol_version":999,"token":null}}"#],
    )
    .await;
    assert_eq!(out[0]["type"], "hello");
    assert_eq!(out[1]["type"], "error");
    assert_eq!(out[1]["code"], "protocol_mismatch");

    let out = raw_lines(
        &env.socket,
        &[r#"{"req_id":"r1","op":{"type":"list_bots"}}"#],
    )
    .await;
    assert_eq!(out[1]["code"], "unauthorized");

    // Garbage is reported but does not kill a good connection.
    let hello = format!(
        r#"{{"req_id":"h","op":{{"type":"hello","client":"x","protocol_version":{PROTOCOL_VERSION},"token":null}}}}"#
    );
    let out = raw_lines(
        &env.socket,
        &[
            &hello,
            "not json",
            r#"{"req_id":"r2","op":{"type":"list_bots"}}"#,
        ],
    )
    .await;
    let types: Vec<_> = out
        .iter()
        .map(|v| v["type"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(types, ["hello", "ack", "error", "bots"]);
}

#[tokio::test]
async fn two_clients_see_the_same_turn_and_approval_flows() {
    let env = start(vec![
        call("c1", "write", json!({"path": "a.txt", "content": "hi\n"})),
        say("all done"),
    ])
    .await;
    let mut a = connect(&env).await;
    let mut b = connect(&env).await;
    let s = new_session(&mut a, &env.ws).await;
    subscribe(&mut a, &s, None).await;
    subscribe(&mut b, &s, None).await;

    send(&mut a, &s, "make a file", "k1", TurnOptions::default())
        .await
        .unwrap();
    let (ea, eb) = tokio::join!(
        drain(&mut a, ApprovalDecision::ApproveOnce),
        // B only watches; A answers the approval.
        async {
            let mut out = Vec::new();
            loop {
                if let ServerMessage::Delta { seq, event, .. } = b.recv().await.unwrap() {
                    let done = is_terminal(&event);
                    out.push((seq, event));
                    if done {
                        return out;
                    }
                }
            }
        }
    );

    assert_eq!(ea, eb, "both clients must see identical events");
    assert_eq!(
        kinds(&ea),
        [
            "user_message",
            "tool_call_started",
            "assistant_message_done",
            "approval_requested",
            "approval_resolved",
            "tool_call_finished",
            "assistant_text_delta",
            "usage",
            "assistant_message_done",
            "turn_completed"
        ]
    );
    let seqs: Vec<u64> = ea.iter().map(|(s, _)| *s).collect();
    assert_eq!(
        seqs,
        (1..=10).collect::<Vec<_>>(),
        "gap-free, starting at 1"
    );
    assert_eq!(
        std::fs::read_to_string(env.ws.join("a.txt")).unwrap(),
        "hi\n"
    );
}

#[tokio::test]
async fn denial_reaches_the_model() {
    let env = start(vec![
        call("c1", "write", json!({"path": "x", "content": "1"})),
        say("ok"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "go", "k", TurnOptions::default())
        .await
        .unwrap();
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(!env.ws.join("x").exists());
    assert!(events.iter().any(|(_, e)| matches!(e, SessionEvent::ToolCallFinished { ok: false, output, .. } if output.contains("denied"))));
}

#[tokio::test]
async fn busy_while_a_turn_waits_and_cancel_ends_it() {
    let env = start(vec![
        call("c1", "bash", json!({"command": "touch hi"})),
        say("never"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "run it", "k1", TurnOptions::default())
        .await
        .unwrap();

    // Wait for the approval card, but do not answer it.
    loop {
        if let ServerMessage::Delta {
            event: SessionEvent::ApprovalRequested { .. },
            ..
        } = c.recv().await.unwrap()
        {
            break;
        }
    }
    let err = send(&mut c, &s, "second", "k2", TurnOptions::default())
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            ClientError::Server {
                code: ErrorCode::Busy,
                ..
            }
        ),
        "{err:?}"
    );

    c.request(Op::Cancel { session: s.clone() }).await.unwrap();
    let tail = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(
        matches!(tail.last().unwrap().1, SessionEvent::TurnFailed { ref message, .. } if message == "cancelled")
    );

    // The slot is free again, and cancelling nothing is an error.
    tokio::time::timeout(Duration::from_secs(5), async {
        while env.daemon.running_turns() > 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let err = c
        .request(Op::Cancel { session: s.clone() })
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ClientError::Server {
            code: ErrorCode::NotFound,
            ..
        }
    ));
}

#[tokio::test]
async fn late_subscribers_get_a_snapshot_or_a_since_seq_replay() {
    let env = start(vec![say("hello there")]).await;
    let mut a = connect(&env).await;
    let s = new_session(&mut a, &env.ws).await;
    subscribe(&mut a, &s, None).await;
    send(&mut a, &s, "hi", "k", TurnOptions::default())
        .await
        .unwrap();
    let all = drain(&mut a, ApprovalDecision::Deny).await;
    let last = all.last().unwrap().0;

    // Snapshot path.
    let mut b = connect(&env).await;
    subscribe(&mut b, &s, None).await;
    match b.recv().await.unwrap() {
        ServerMessage::Snapshot { session, seq } => {
            assert_eq!(seq, last);
            assert_eq!(session.status, SessionStatus::Idle);
            assert_eq!(session.messages.len(), 2);
            assert_eq!(session.messages[1].text, "hello there");
        }
        other => panic!("{other:?}"),
    }

    // Replay path: no snapshot, exactly the missed events.
    let mut c = connect(&env).await;
    subscribe(&mut c, &s, Some(2)).await;
    let mut replayed = Vec::new();
    for _ in 0..(last - 2) {
        match c.recv().await.unwrap() {
            ServerMessage::Delta { seq, .. } => replayed.push(seq),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(replayed, (3..=last).collect::<Vec<_>>());

    // A cursor from the future is refused.
    let mut d = connect(&env).await;
    let err = d
        .request(Op::Subscribe {
            session: s.clone(),
            since_seq: Some(last + 5),
        })
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ClientError::Server {
            code: ErrorCode::BadRequest,
            ..
        }
    ));
}

#[tokio::test]
async fn validates_requests() {
    let env = start(vec![]).await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;

    let code = |e: ClientError| match e {
        ClientError::Server { code, .. } => code,
        other => panic!("{other:?}"),
    };
    // Unknown session / bot, empty text, bad workspace, missing key.
    let e = send(
        &mut c,
        &SessionId("nope".into()),
        "x",
        "k",
        TurnOptions::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(code(e), ErrorCode::NotFound);
    let e = send(&mut c, &s, "   ", "k", TurnOptions::default())
        .await
        .unwrap_err();
    assert_eq!(code(e), ErrorCode::BadRequest);
    let e = send(&mut c, &s, "x", "", TurnOptions::default())
        .await
        .unwrap_err();
    assert_eq!(code(e), ErrorCode::BadRequest);
    let e = c
        .request(Op::CreateSession {
            bot: BotId("ghost".into()),
            workspace: None,
        })
        .await
        .unwrap_err();
    assert_eq!(code(e), ErrorCode::NotFound);
    let e = c
        .request(Op::CreateSession {
            bot: BotId("default".into()),
            workspace: Some("/definitely/not/here".into()),
        })
        .await
        .unwrap_err();
    assert_eq!(code(e), ErrorCode::BadRequest);
    let e = c
        .request(Op::Subscribe {
            session: SessionId("nope".into()),
            since_seq: None,
        })
        .await
        .unwrap_err();
    assert_eq!(code(e), ErrorCode::NotFound);
    let e = c
        .request(Op::Resume { session: s.clone() })
        .await
        .unwrap_err();
    assert_eq!(
        code(e),
        ErrorCode::BadRequest,
        "resume needs a paused session"
    );

    // No workspace given: the bot gets its own directory, created on demand.
    match c
        .request(Op::CreateSession {
            bot: BotId("default".into()),
            workspace: None,
        })
        .await
        .unwrap()
    {
        ServerMessage::SessionCreated { .. } => {}
        other => panic!("{other:?}"),
    }
    assert!(env._dir.0.join("bots").join("default").is_dir());
}

#[tokio::test]
async fn not_signed_in_is_reported_without_touching_the_log() {
    struct NoKey;
    impl LlmProvider for NoKey {
        fn backend(&self) -> Result<Arc<dyn wot_core::llm::LlmBackend>, String> {
            Err("not signed in; run `wot login`".into())
        }
    }
    let env = start_with(vec![], Settings::default(), Some(Arc::new(NoKey))).await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    let err = send(&mut c, &s, "hi", "k", TurnOptions::default())
        .await
        .unwrap_err();
    match err {
        ClientError::Server { code, message } => {
            assert_eq!(code, ErrorCode::Unauthorized);
            assert!(message.contains("wot login"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        env.daemon.journal().store().last_seq(&s).unwrap(),
        0,
        "nothing recorded"
    );
}

#[tokio::test]
async fn model_and_effort_come_from_options_then_saved_settings() {
    let settings = Settings {
        default_model: Some("saved-model".into()),
        default_effort: Some(wot_core::llm::Effort::Low),
        default_mode: None,
    };
    let env = start_with(vec![say("1"), say("2"), say("3")], settings, None).await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;

    // 1) saved defaults
    send(&mut c, &s, "a", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    // 2) explicit model + effort
    let opts = TurnOptions {
        models: vec!["m-x".into(), "m-y".into()],
        effort: Some(EffortChoice::High),
        max_steps: None,
        mode: None,
    };
    send(&mut c, &s, "b", "k2", opts).await.unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    // 3) effort auto beats the saved "low"
    let opts = TurnOptions {
        models: vec![],
        effort: Some(EffortChoice::Auto),
        max_steps: None,
        mode: None,
    };
    send(&mut c, &s, "c", "k3", opts).await.unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    let reqs = env.llm.requests();
    let got: Vec<_> = reqs
        .iter()
        .map(|r| (r.model.as_str(), r.reasoning_effort))
        .collect();
    use wot_core::llm::Effort::{High, Low};
    assert_eq!(
        got,
        [
            ("saved-model", Some(Low)),
            ("m-x", Some(High)),
            ("saved-model", None)
        ]
    );
}

#[tokio::test]
async fn approve_for_session_is_remembered_across_turns() {
    let env = start(vec![
        call("c1", "write", json!({"path": "a", "content": "1"})),
        say("one"),
        call("c2", "write", json!({"path": "b", "content": "2"})),
        say("two"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;

    send(&mut c, &s, "first", "k1", TurnOptions::default())
        .await
        .unwrap();
    let first = drain(&mut c, ApprovalDecision::ApproveForSession).await;
    assert!(kinds(&first).contains(&"approval_requested".to_owned()));

    // The agent is rebuilt per turn, yet the second turn must not ask again.
    send(&mut c, &s, "second", "k2", TurnOptions::default())
        .await
        .unwrap();
    let second = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(!kinds(&second).contains(&"approval_requested".to_owned()));
    assert!(env.ws.join("b").exists());
}

#[tokio::test]
async fn pause_then_resume_over_the_wire() {
    let env = start(vec![
        call("c1", "read", json!({"path": "x"})),
        call("c2", "read", json!({"path": "x"})),
        say("finished"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;

    let opts = TurnOptions {
        max_steps: Some(2),
        ..Default::default()
    };
    send(&mut c, &s, "loop", "k", opts).await.unwrap();
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(matches!(
        events.last().unwrap().1,
        SessionEvent::Paused { .. }
    ));

    tokio::time::timeout(Duration::from_secs(5), async {
        while env.daemon.running_turns() > 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    c.request(Op::Resume { session: s.clone() }).await.unwrap();
    let tail = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(matches!(
        tail.last().unwrap().1,
        SessionEvent::TurnCompleted { .. }
    ));
}

#[tokio::test]
async fn shutdown_closes_connections_and_cancels_turns() {
    let env = start(vec![
        call("c1", "bash", json!({"command": "touch hi"})),
        say("never"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "go", "k", TurnOptions::default())
        .await
        .unwrap();
    loop {
        if let ServerMessage::Delta {
            event: SessionEvent::ApprovalRequested { .. },
            ..
        } = c.recv().await.unwrap()
        {
            break;
        }
    }
    env.daemon.shutdown();
    tokio::time::timeout(Duration::from_secs(5), async {
        while env.daemon.running_turns() > 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the running turn must wind down on shutdown");
    let last = env
        .daemon
        .journal()
        .store()
        .events_since(&s, 0)
        .unwrap()
        .pop()
        .unwrap()
        .1;
    assert!(matches!(last, SessionEvent::TurnFailed { ref message, .. } if message == "cancelled"));
}

fn approval_count(events: &[(u64, SessionEvent)]) -> usize {
    kinds(events)
        .iter()
        .filter(|k| *k == "approval_requested")
        .count()
}

#[tokio::test]
async fn ask_mode_runs_read_only_commands_without_asking() {
    let env = start(vec![
        call("c1", "bash", json!({"command": "pwd && ls | head"})),
        call("c2", "write", json!({"path": "a", "content": "1"})),
        say("done"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "go", "k", TurnOptions::default())
        .await
        .unwrap();
    let events = drain(&mut c, ApprovalDecision::ApproveOnce).await;
    // Only the write asked.
    assert_eq!(approval_count(&events), 1);
    assert!(env.ws.join("a").exists());
}

#[tokio::test]
async fn auto_mode_skips_edits_but_still_asks_for_other_commands() {
    let env = start(vec![
        call("c1", "write", json!({"path": "a", "content": "1"})),
        call("c2", "bash", json!({"command": "touch b"})),
        call("c3", "bash", json!({"command": "ls"})),
        say("done"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    let opts = TurnOptions {
        mode: Some(ApprovalMode::Auto),
        ..Default::default()
    };
    send(&mut c, &s, "go", "k", opts).await.unwrap();
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    assert_eq!(approval_count(&events), 1, "only `touch b` should ask");
    assert!(env.ws.join("a").exists(), "workspace edit ran unasked");
    assert!(!env.ws.join("b").exists(), "denied command did not run");
}

#[tokio::test]
async fn saved_default_mode_applies_and_options_override_it() {
    let settings = Settings {
        default_mode: Some(ApprovalMode::Yolo),
        ..Default::default()
    };
    let env = start_with(
        vec![
            call("c1", "bash", json!({"command": "touch y"})),
            say("one"),
            call("c2", "bash", json!({"command": "touch z"})),
            say("two"),
        ],
        settings,
        None,
    )
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "a", "k1", TurnOptions::default())
        .await
        .unwrap();
    let first = drain(&mut c, ApprovalDecision::Deny).await;
    assert_eq!(approval_count(&first), 0);
    assert!(env.ws.join("y").exists());
    let opts = TurnOptions {
        mode: Some(ApprovalMode::Ask),
        ..Default::default()
    };
    send(&mut c, &s, "b", "k2", opts).await.unwrap();
    let second = drain(&mut c, ApprovalDecision::Deny).await;
    assert_eq!(approval_count(&second), 1);
    assert!(!env.ws.join("z").exists());
}
