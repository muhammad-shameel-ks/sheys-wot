#![cfg(unix)]
//! End-to-end tests: real Unix socket, real `wot-client`, scripted model.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use wot_client::{Client, ClientError};
use wot_core::llm::{ChatRequest, LlmBackend, LlmError, LlmEvent, LlmStream};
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
    titles: Arc<ScriptedLlm>,
    socket: PathBuf,
    ws: PathBuf,
    _dir: Dir,
}

/// Routes automatic-title requests to their own scripted backend, leaving the main turn's
/// scripted responses (and request log) untouched.
struct TitleRouter {
    main: Arc<dyn LlmBackend>,
    titles: Arc<dyn LlmBackend>,
}

impl LlmBackend for TitleRouter {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        session: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        let backend: Arc<dyn LlmBackend> = if wot_core::title::is_title_request(req) {
            self.titles.clone()
        } else {
            self.main.clone()
        };
        Box::pin(async move { backend.stream(req, session).await })
    }
}

struct RouterProvider(Arc<TitleRouter>);

impl LlmProvider for RouterProvider {
    fn backend(&self) -> Result<Arc<dyn LlmBackend>, String> {
        Ok(self.0.clone())
    }
}

/// A title backend that records its request, signals `started`, and waits for `release`
/// before returning `reply` — lets tests hold a title generation in flight.
struct GateTitleBackend {
    requests: std::sync::Mutex<Vec<ChatRequest>>,
    started: tokio::sync::Notify,
    release: tokio::sync::Notify,
    reply: String,
}

impl GateTitleBackend {
    fn new(reply: &str) -> Arc<Self> {
        Arc::new(Self {
            requests: std::sync::Mutex::new(Vec::new()),
            started: tokio::sync::Notify::new(),
            release: tokio::sync::Notify::new(),
            reply: reply.to_owned(),
        })
    }
}

impl LlmBackend for GateTitleBackend {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        _: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(req.clone());
            self.started.notify_one();
            self.release.notified().await;
            let (tx, rx) = tokio::sync::mpsc::channel(4);
            tx.try_send(Ok(LlmEvent::TextDelta(self.reply.clone())))
                .unwrap();
            tx.try_send(Ok(LlmEvent::Finish("stop".into()))).unwrap();
            Ok(rx)
        })
    }
}

async fn start_in_dir_full(
    dir: Dir,
    scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    title_scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    title_backend: Option<Arc<dyn LlmBackend>>,
    settings: impl Fn() -> Settings + Send + Sync + 'static,
    provider: Option<Arc<dyn LlmProvider>>,
) -> Env {
    let ws = dir.0.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let socket_path = dir.0.join("d.sock");

    let llm = ScriptedLlm::new(scripts);
    let titles = ScriptedLlm::new(title_scripts);
    let provider = provider.unwrap_or_else(|| {
        let title_impl: Arc<dyn LlmBackend> =
            title_backend.clone().unwrap_or_else(|| titles.clone());
        let main_impl: Arc<dyn LlmBackend> = llm.clone();
        Arc::new(RouterProvider(Arc::new(TitleRouter {
            main: main_impl,
            titles: title_impl,
        })))
    });
    let bots_root = dir.0.join("bots");
    let daemon = Daemon::new(
        Arc::new(Journal::new(Store::open_in_memory().unwrap())),
        provider,
        settings,
        bots_root,
        Arc::new(wot_core::memory::MemoryStore::open_in_memory().unwrap()),
    );
    let listener = socket::bind(&socket_path).await.unwrap();
    tokio::spawn(server::serve(listener, daemon.clone()));
    Env {
        daemon,
        llm,
        titles,
        socket: socket_path,
        ws,
        _dir: dir,
    }
}

async fn start_in_dir_with_titles(
    dir: Dir,
    scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    title_scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    settings: impl Fn() -> Settings + Send + Sync + 'static,
    provider: Option<Arc<dyn LlmProvider>>,
) -> Env {
    start_in_dir_full(dir, scripts, title_scripts, None, settings, provider).await
}

async fn start_in_dir(
    dir: Dir,
    scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    settings: impl Fn() -> Settings + Send + Sync + 'static,
    provider: Option<Arc<dyn LlmProvider>>,
) -> Env {
    start_in_dir_with_titles(dir, scripts, Vec::new(), settings, provider).await
}

async fn start_with_titles(
    scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    title_scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    settings: Settings,
) -> Env {
    start_in_dir_with_titles(
        Dir::new(),
        scripts,
        title_scripts,
        move || settings.clone(),
        None,
    )
    .await
}

async fn start_with_gate(
    scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    gate: Arc<GateTitleBackend>,
    settings: Settings,
) -> Env {
    let title_backend: Arc<dyn LlmBackend> = gate;
    start_in_dir_full(
        Dir::new(),
        scripts,
        Vec::new(),
        Some(title_backend),
        move || settings.clone(),
        None,
    )
    .await
}

async fn start_with(
    scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
    settings: Settings,
    provider: Option<Arc<dyn LlmProvider>>,
) -> Env {
    start_in_dir(Dir::new(), scripts, move || settings.clone(), provider).await
}

async fn start_with_store(
    scripts: Vec<Result<Vec<LlmEvent>, LlmError>>,
) -> (Env, wot_core::settings::SettingsStore) {
    let dir = Dir::new();
    let cfg = dir.0.join("cfg");
    let cfg_for_daemon = cfg.clone();
    let env = start_in_dir(
        dir,
        scripts,
        move || {
            wot_core::settings::SettingsStore::at(&cfg_for_daemon)
                .load()
                .unwrap_or_default()
        },
        None,
    )
    .await;
    env.daemon
        .set_settings_store(wot_core::settings::SettingsStore::at(&cfg));
    (env, wot_core::settings::SettingsStore::at(&cfg))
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
        attachments: Vec::new(),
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
    // The ack comes before the snapshot: without this, B's snapshot may already hold event 1.
    while !matches!(b.recv().await.unwrap(), ServerMessage::Snapshot { .. }) {}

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
    // A message sent now waits in the queue instead of failing.
    send(&mut c, &s, "second", "k2", TurnOptions::default())
        .await
        .unwrap();
    let queue = env.daemon.journal().store().snapshot(&s).unwrap().0.queue;
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].text, "second");

    c.request(Op::Cancel { session: s.clone() }).await.unwrap();
    let tail = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(
        matches!(tail.last().unwrap().1, SessionEvent::TurnFailed { ref message, .. } if message == "cancelled")
    );

    // Stopping the turn does not send the queue: it waits for the user.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        env.daemon
            .journal()
            .store()
            .snapshot(&s)
            .unwrap()
            .0
            .queue
            .len(),
        1
    );
    c.request(Op::RemoveQueued {
        session: s.clone(),
        id: "k2".into(),
    })
    .await
    .unwrap();
    assert!(
        env.daemon
            .journal()
            .store()
            .snapshot(&s)
            .unwrap()
            .0
            .queue
            .is_empty()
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

async fn wait_for_approval(c: &mut Client) -> wot_protocol::ApprovalId {
    loop {
        if let ServerMessage::Delta {
            event: SessionEvent::ApprovalRequested { approval },
            ..
        } = c.recv().await.unwrap()
        {
            return approval.id;
        }
    }
}

#[tokio::test]
async fn queued_messages_run_in_order_after_the_turn() {
    let env = start(vec![
        call("c1", "bash", json!({"command": "touch hi"})),
        say("first done"),
        say("second done"),
        say("third done"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "one", "k1", TurnOptions::default())
        .await
        .unwrap();
    let approval = wait_for_approval(&mut c).await;
    send(&mut c, &s, "two", "k2", TurnOptions::default())
        .await
        .unwrap();
    send(&mut c, &s, "three", "k3", TurnOptions::default())
        .await
        .unwrap();
    // Re-sending the same key does not queue it twice.
    send(&mut c, &s, "three", "k3", TurnOptions::default())
        .await
        .unwrap();
    assert_eq!(
        env.daemon
            .journal()
            .store()
            .snapshot(&s)
            .unwrap()
            .0
            .queue
            .len(),
        2
    );
    c.request(Op::Approve {
        approval,
        decision: ApprovalDecision::ApproveOnce,
    })
    .await
    .unwrap();
    eventually("the queue to run", || {
        texts(&env, &s).iter().any(|(_, t)| t == "third done")
    })
    .await;
    let said: Vec<String> = texts(&env, &s).into_iter().map(|(_, t)| t).collect();
    assert_eq!(
        said,
        [
            "one",
            "first done",
            "two",
            "second done",
            "three",
            "third done"
        ]
    );
    assert!(
        env.daemon
            .journal()
            .store()
            .snapshot(&s)
            .unwrap()
            .0
            .queue
            .is_empty()
    );
}

#[tokio::test]
async fn busy_queueing_reports_each_message_queued_and_dequeued_exactly_once() {
    // Regression: queueing while busy used to drain speculatively, appending
    // MessageDequeued{sent:true} (and a duplicate MessageQueued) for a turn
    // that never started, because the spawn lost the race to the busy slot.
    let env = start(vec![
        call("c1", "bash", json!({"command": "touch hi"})),
        say("first done"),
        say("second done"),
        say("third done"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "one", "k1", TurnOptions::default())
        .await
        .unwrap();
    let approval = wait_for_approval(&mut c).await;
    send(&mut c, &s, "two", "k2", TurnOptions::default())
        .await
        .unwrap();
    send(&mut c, &s, "three", "k3", TurnOptions::default())
        .await
        .unwrap();
    // Re-sending an already-queued key queues and reports nothing new.
    send(&mut c, &s, "two", "k2", TurnOptions::default())
        .await
        .unwrap();

    let events_of = |env: &Env| {
        env.daemon
            .journal()
            .store()
            .events_since(&s, 0)
            .unwrap()
            .into_iter()
            .map(|(_, e)| e)
            .collect::<Vec<_>>()
    };
    let queued_ids = |events: &[SessionEvent]| {
        events
            .iter()
            .filter_map(|e| match e {
                SessionEvent::MessageQueued { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let dequeued_sent = |events: &[SessionEvent]| {
        events
            .iter()
            .filter_map(|e| match e {
                SessionEvent::MessageDequeued { id, sent: true } => Some(id.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let events = events_of(&env);
    assert_eq!(
        queued_ids(&events),
        ["k2", "k3"],
        "exactly one MessageQueued per message while busy: {events:?}"
    );
    assert!(
        dequeued_sent(&events).is_empty(),
        "nothing has started running yet: {events:?}"
    );
    let snap = env.daemon.journal().store().snapshot(&s).unwrap().0;
    let snap_ids: Vec<_> = snap.queue.iter().map(|q| q.id.clone()).collect();
    assert_eq!(snap_ids, ["k2", "k3"], "snapshot queue order preserved");

    c.request(Op::Approve {
        approval,
        decision: ApprovalDecision::ApproveOnce,
    })
    .await
    .unwrap();
    eventually("the queue to run", || {
        texts(&env, &s).iter().any(|(_, t)| t == "third done")
    })
    .await;
    let events = events_of(&env);
    assert_eq!(queued_ids(&events), ["k2", "k3"]);
    assert_eq!(
        dequeued_sent(&events),
        ["k2", "k3"],
        "each message is dequeued-sent exactly once, when it actually starts"
    );
    assert!(
        env.daemon
            .journal()
            .store()
            .snapshot(&s)
            .unwrap()
            .0
            .queue
            .is_empty()
    );
}

#[tokio::test]
async fn send_immediately_stops_the_turn_and_runs_that_message_first() {
    let env = start(vec![
        call("c1", "bash", json!({"command": "touch hi"})),
        say("answer to three"),
        say("answer to two"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "one", "k1", TurnOptions::default())
        .await
        .unwrap();
    wait_for_approval(&mut c).await;
    let orphaned = env
        .daemon
        .journal()
        .store()
        .snapshot(&s)
        .unwrap()
        .0
        .pending_approvals[0]
        .id
        .clone();
    send(&mut c, &s, "two", "k2", TurnOptions::default())
        .await
        .unwrap();
    send(&mut c, &s, "three", "k3", TurnOptions::default())
        .await
        .unwrap();
    // Unknown ids are refused.
    assert!(
        c.request(Op::SendQueuedNow {
            session: s.clone(),
            id: "nope".into()
        })
        .await
        .is_err()
    );
    c.request(Op::SendQueuedNow {
        session: s.clone(),
        id: "k3".into(),
    })
    .await
    .unwrap();
    eventually("both queued messages to run", || {
        texts(&env, &s).iter().any(|(_, t)| t == "answer to two")
    })
    .await;
    let said: Vec<String> = texts(&env, &s).into_iter().map(|(_, t)| t).collect();
    assert_eq!(
        said,
        ["one", "three", "answer to three", "two", "answer to two"]
    );
    // Regression: stopping the turn via SendQueuedNow must resolve the
    // pending approval in the log — it used to orphan forever (stuck
    // card + sidebar dot, unanswerable).
    assert!(
        env.daemon
            .journal()
            .store()
            .snapshot(&s)
            .unwrap()
            .0
            .pending_approvals
            .is_empty(),
        "pending approval resolved when the turn was stopped"
    );
    // Answering the stale card afterwards is harmless and stays cleared.
    c.request(Op::Approve {
        approval: orphaned,
        decision: ApprovalDecision::ApproveOnce,
    })
    .await
    .unwrap();
    assert!(
        env.daemon
            .journal()
            .store()
            .snapshot(&s)
            .unwrap()
            .0
            .pending_approvals
            .is_empty(),
        "stale approve leaves no pending approval behind"
    );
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
        ..Settings::default()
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
        ..Default::default()
    };
    send(&mut c, &s, "b", "k2", opts).await.unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    // 3) effort auto beats the saved "low"
    let opts = TurnOptions {
        models: vec![],
        effort: Some(EffortChoice::Auto),
        max_steps: None,
        mode: None,
        ..Default::default()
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
        // `touch` writes inside the workspace: free in auto (WorkspaceWrite tier).
        call("c2", "bash", json!({"command": "touch b"})),
        // Deletion stays Other: in auto the guardian reviews it first, and
        // an unsure guardian still asks.
        call("c3", "bash", json!({"command": "rm a"})),
        say(r#"{"verdict":"ask","reason":"not covered by the instructions"}"#),
        call("c4", "bash", json!({"command": "ls"})),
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
    assert_eq!(approval_count(&events), 1, "only `rm a` should ask");
    assert!(env.ws.join("a").exists(), "denied `rm a` did not run");
    assert!(env.ws.join("b").exists(), "workspace touch ran unasked");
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

async fn create_bot(c: &mut Client, name: &str, md: &str) {
    c.request(Op::CreateBot {
        name: name.into(),
        agents_md: md.into(),
    })
    .await
    .unwrap();
}

async fn session_for(c: &mut Client, bot: &str, ws: &Path) -> SessionId {
    match c
        .request(Op::CreateSession {
            bot: BotId(bot.into()),
            workspace: Some(ws.to_string_lossy().into()),
        })
        .await
        .unwrap()
    {
        ServerMessage::SessionCreated { session, .. } => session,
        other => panic!("unexpected {other:?}"),
    }
}

/// Poll until `cond` holds (the routing runs in background tasks).
async fn eventually(what: &str, mut cond: impl FnMut() -> bool) {
    for _ in 0..200 {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for: {what}");
}

fn texts(env: &Env, s: &SessionId) -> Vec<(Role, String)> {
    let (snap, _) = env.daemon.journal().store().snapshot(s).unwrap();
    snap.messages
        .into_iter()
        .map(|m| (m.role, m.text))
        .collect()
}

#[tokio::test]
async fn wots_have_their_own_agents_md_and_can_be_edited() {
    let env = start(vec![say("hi"), say("hi again")]).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada\nYou love compilers.").await;
    let err = c
        .request(Op::CreateBot {
            name: "ada".into(),
            agents_md: "x".into(),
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
    let err = c
        .request(Op::CreateBot {
            name: "Bad Name".into(),
            agents_md: "x".into(),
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

    match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => {
            let ids: Vec<_> = bots.iter().map(|b| b.id.0.as_str()).collect();
            assert_eq!(ids, ["ada", "default"]);
            assert!(bots[0].agents_md.contains("compilers"));
        }
        other => panic!("{other:?}"),
    }

    let s = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "hello", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    let system = env.llm.requests()[0].messages[0].content.clone().unwrap();
    assert!(system.contains("You are @ada") && system.contains("You love compilers."));
    assert!(system.contains("@default"), "roster lists the other wots");

    c.request(Op::UpdateBot {
        bot: BotId("ada".into()),
        agents_md: "# ada\nYou now love linkers.".into(),
    })
    .await
    .unwrap();
    send(&mut c, &s, "again", "k2", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    let system = env.llm.requests()[1].messages[0].content.clone().unwrap();
    assert!(system.contains("linkers") && !system.contains("compilers"));
}

#[tokio::test]
async fn a_wots_face_is_saved_listed_and_reset() {
    let env = start(vec![]).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let face = |bots: &[wot_protocol::BotInfo]| {
        bots.iter()
            .find(|b| b.id.0 == "ada")
            .and_then(|b| b.appearance.clone())
    };
    let bots = match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => bots,
        other => panic!("{other:?}"),
    };
    assert_eq!(face(&bots), None, "no face until one is drawn");

    c.request(Op::SetBotAppearance {
        bot: BotId("ada".into()),
        appearance: Some(wot_protocol::BotAppearance {
            shape: Some(4),
            light: Some("#FF0000".into()),
            rotation: Some(900.0),
            ..Default::default()
        }),
    })
    .await
    .unwrap();
    let bots = match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => bots,
        other => panic!("{other:?}"),
    };
    let got = face(&bots).expect("face saved");
    assert_eq!(
        (got.shape, got.light.as_deref()),
        (Some(4), Some("#ff0000"))
    );
    assert_eq!(got.rotation, Some(45.0), "clamped");

    c.request(Op::SetBotAppearance {
        bot: BotId("ada".into()),
        appearance: None,
    })
    .await
    .unwrap();
    let bots = match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => bots,
        other => panic!("{other:?}"),
    };
    assert_eq!(face(&bots), None, "reset");

    assert!(
        c.request(Op::SetBotAppearance {
            bot: BotId("ghost".into()),
            appearance: Some(wot_protocol::BotAppearance::default()),
        })
        .await
        .is_err(),
        "unknown wot refused"
    );
}

#[tokio::test]
async fn naming_the_default_wot_keeps_one_wot_and_reaches_the_prompt() {
    let env = start(vec![say("a"), say("b"), say("c")]).await;
    let mut c = connect(&env).await;
    let name = |n: Option<&str>| Op::SetBotName {
        bot: BotId("default".into()),
        name: n.map(str::to_owned),
    };
    let mut prompts = Vec::new();
    for (i, n) in [None, Some("Jarvis 🤖"), Some("  ")]
        .into_iter()
        .enumerate()
    {
        c.request(name(n)).await.unwrap();
        let s = new_session(&mut c, &env.ws).await;
        subscribe(&mut c, &s, None).await;
        send(&mut c, &s, "hi", &format!("k{i}"), TurnOptions::default())
            .await
            .unwrap();
        drain(&mut c, ApprovalDecision::Deny).await;
        prompts.push(env.llm.requests()[i].messages[0].content.clone().unwrap());
        let ServerMessage::Bots { bots, .. } = c.request(Op::ListBots).await.unwrap() else {
            panic!("expected bots");
        };
        assert_eq!(bots.len(), 1, "naming creates no wot");
        assert_eq!(bots[0].id.0, "default");
        assert_eq!(
            bots[0].display_name.as_deref(),
            n.map(str::trim).filter(|n| !n.is_empty())
        );
    }
    assert!(prompts[1].contains("Your name is Jarvis 🤖."));
    assert_eq!(prompts[0], prompts[2], "no name, no change");
    assert!(c.request(name(Some(&"x".repeat(41)))).await.is_err());
}

#[tokio::test]
async fn a_wot_messages_another_wot_by_starting_its_reply_with_a_mention() {
    let env = start(vec![
        say("@bob what is 2+2?"), // ada decides to ask bob
        say("@ada it is 4"),      // bob answers ada the same way
        say("Bob says it is 4."), // ada, answering the user
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    create_bot(&mut c, "bob", "# bob").await;
    let ada = session_for(&mut c, "ada", &env.ws).await;
    // Bob's pre-existing main: the delivery must land here, not in a new
    // hidden peer session.
    let bob_main = session_for(&mut c, "bob", &env.ws).await;

    send(
        &mut c,
        &ada,
        "@bob what is 2+2?",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();

    eventually("ada hears back", || {
        let (snap, _) = env.daemon.journal().store().snapshot(&ada).unwrap();
        snap.messages.len() == 4 && snap.status == SessionStatus::Idle
    })
    .await;
    assert_eq!(
        texts(&env, &ada),
        [
            (Role::User, "@bob what is 2+2?".to_owned()),
            (Role::Assistant, "@bob what is 2+2?".to_owned()),
            (Role::User, "From @bob: it is 4".to_owned()),
            (Role::Assistant, "Bob says it is 4.".to_owned()),
        ]
    );

    let sessions = env.daemon.journal().store().list_sessions().unwrap();
    assert_eq!(sessions.len(), 2, "no new session was created for bob");
    let bob_sessions: Vec<_> = sessions.iter().filter(|s| s.bot.0 == "bob").collect();
    assert_eq!(bob_sessions.len(), 1);
    let bob = bob_sessions[0];
    assert_eq!(bob.id, bob_main, "delivery landed in bob's main session");
    assert_eq!(bob.peer, None, "bob's main has no peer origin");
    assert_eq!(
        texts(&env, &bob.id),
        [
            (Role::User, "From @ada: what is 2+2?".to_owned()),
            (Role::Assistant, "@ada it is 4".to_owned()),
        ]
    );
    // And bob's reply-back landed in ada's main (asserted above via ada).
    let ada_summary = sessions.iter().find(|s| s.id == ada).unwrap();
    assert_eq!(ada_summary.peer, None);
    // The user's message ran ada's agent (it was not forwarded behind her back).
    assert_eq!(env.llm.requests().len(), 3);
    let first_system = env.llm.requests()[0].messages[0].content.clone().unwrap();
    assert!(first_system.contains("like teammates"));
    assert!(
        first_system.contains(
            "Memory and transcripts may be stale — check live state with the `wots` tool \
             before answering about other wots or their sessions."
        ),
        "prompt tells wots to check live state: {first_system}"
    );
    // ada is not the default wot: the frozen prompt says who manages wots.
    assert!(
        first_system.contains(
            "Managing wots (creating, editing or deleting them) can only be done by the default wot, \
             @default."
        ) && first_system.contains("tell them to ask @default"),
        "non-default prompt names the default wot: {first_system}"
    );
    assert!(
        !first_system.contains("wots{action:\"create\""),
        "{first_system}"
    );
}

#[tokio::test]
async fn wots_tool_reports_live_status_of_a_created_bot() {
    let env = start(vec![
        call("c1", "wots", json!({"action": "status", "bot": "ada"})),
        say("ada exists"),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(
        &mut c,
        &s,
        "is ada still there?",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    let output = events.iter().find_map(|(_, e)| match e {
        SessionEvent::ToolCallFinished { output, .. } => Some(output.clone()),
        _ => None,
    });
    let output = output.expect("the wots tool ran");
    assert!(output.contains("@ada — exists"), "{output}");
    assert!(output.contains("0 running session(s)"), "{output}");
    assert!(output.contains("0 session(s) total"), "{output}");
}

#[tokio::test]
async fn a_wot_can_create_a_new_wot_with_a_card_and_message_it() {
    let env = start(vec![
        call(
            "c1",
            "wots",
            json!({"action": "create", "name": "nova", "description": "researches compilers"}),
        ),
        call(
            "c2",
            "wots",
            json!({"action": "create", "name": "nova", "description": "a duplicate"}),
        ),
        call("c3", "wots", json!({"action": "list"})),
        say("nova is created"),
        say("@nova hello from default, who are you?"),
        say("@default I am nova, hello"),
        say("Nova says hello."),
    ])
    .await;
    let mut c = connect(&env).await;
    // The default wot is the only wot at first: its prompt must still say how
    // to create one.
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(
        &mut c,
        &s,
        "create a wot called nova that researches compilers",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    let events = drain(&mut c, ApprovalDecision::ApproveOnce).await;

    let first_system = env.llm.requests()[0].messages[0].content.clone().unwrap();
    assert!(
        first_system.contains("# Creating wots"),
        "sole-wot prompt has a Creating wots section: {first_system}"
    );
    assert!(
        first_system.contains("If the user asks you to create a new wot, use"),
        "sole-wot prompt explains creation: {first_system}"
    );

    // Both creates got their own card, naming the wot; neither could be
    // covered by an "approve for session".
    let cards: Vec<_> = events
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::ApprovalRequested { approval } => Some(approval),
            _ => None,
        })
        .collect();
    assert_eq!(cards.len(), 2, "one card per creation attempt: {events:?}");
    for card in &cards {
        assert!(card.summary.contains("@nova"), "{}", card.summary);
        assert!(!card.session_approvable, "{}", card.summary);
    }
    assert!(
        cards[0].summary.contains("researches compilers"),
        "{}",
        cards[0].summary
    );

    // First create succeeds, the duplicate errors without overwriting, and
    // the roster now shows nova.
    let finished: Vec<_> = events
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::ToolCallFinished { ok, output, .. } => Some((*ok, output.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(finished.len(), 3, "{finished:?}");
    assert!(
        finished[0].0 && finished[0].1.contains("created @nova"),
        "{finished:?}"
    );
    assert!(
        !finished[1].0 && finished[1].1.contains("already exists"),
        "{finished:?}"
    );
    assert!(
        finished[2].0 && finished[2].1.contains("@nova — exists"),
        "{finished:?}"
    );

    // On disk: the bot directory and the composed AGENTS.md, created by
    // @default with the requested purpose.
    let md_path = env._dir.0.join("bots/nova/AGENTS.md");
    let md = std::fs::read_to_string(&md_path).unwrap();
    assert!(md.starts_with("# @nova"), "{md}");
    assert!(md.contains("created by @default"), "{md}");
    assert!(md.contains("researches compilers"), "{md}");
    match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => {
            let nova = bots.iter().find(|b| b.id.0 == "nova").expect("nova listed");
            assert_eq!(nova.agents_md, md);
        }
        other => panic!("unexpected {other:?}"),
    }

    // And the new wot can be reached by starting a reply with @nova.
    send(
        &mut c,
        &s,
        "ask nova who it is",
        "k2",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    eventually("nova answers default", || {
        let nova = env
            .daemon
            .journal()
            .store()
            .list_sessions()
            .unwrap()
            .into_iter()
            .find(|x| x.bot.0 == "nova")
            .map(|x| x.id);
        match nova {
            Some(id) => texts(&env, &id).len() == 2 && texts(&env, &s).len() == 6,
            None => false,
        }
    })
    .await;
    let nova = env
        .daemon
        .journal()
        .store()
        .list_sessions()
        .unwrap()
        .into_iter()
        .find(|x| x.bot.0 == "nova")
        .unwrap();
    assert_eq!(
        texts(&env, &nova.id),
        [
            (
                Role::User,
                "From @default: hello from default, who are you?".to_owned()
            ),
            (Role::Assistant, "@default I am nova, hello".to_owned()),
        ]
    );
    assert_eq!(
        texts(&env, &s).last().unwrap(),
        &(Role::Assistant, "Nova says hello.".to_owned())
    );
}

#[tokio::test]
async fn a_reply_mentioning_a_missing_wot_leaves_a_visible_note() {
    let env = start(vec![say("@zed are you there?")]).await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "ask zed please", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    // route_reply runs after the turn completes.
    let noted = || {
        env.daemon
            .journal()
            .store()
            .events_since(&s, 0)
            .unwrap()
            .iter()
            .any(|(_, e)| {
                matches!(e, SessionEvent::TurnFailed { message, .. }
                    if message.contains("@zed") && message.contains("was not delivered"))
            })
    };
    eventually("the sender is told the message was not delivered", noted).await;
    // And no session was opened for the missing wot.
    assert!(
        env.daemon
            .journal()
            .store()
            .list_sessions()
            .unwrap()
            .iter()
            .all(|x| x.bot.0 != "zed")
    );
}

#[tokio::test]
async fn wot_to_wot_chains_are_cut_after_the_hop_limit() {
    let scripts: Vec<_> = (0..20)
        .map(|i| {
            say(if i % 2 == 0 {
                "@bob again"
            } else {
                "@ada again"
            })
        })
        .collect();
    let env = start(scripts).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    create_bot(&mut c, "bob", "# bob").await;
    let ada = session_for(&mut c, "ada", &env.ws).await;
    send(&mut c, &ada, "@bob start", "k1", TurnOptions::default())
        .await
        .unwrap();

    let stopped = || {
        env.daemon
            .journal()
            .store()
            .list_sessions()
            .unwrap()
            .iter()
            .any(|s| {
                env.daemon
                    .journal()
                    .store()
                    .events_since(&s.id, 0)
                    .unwrap()
                    .iter()
                    .any(|(_, e)| matches!(e, SessionEvent::TurnFailed { message, .. } if message.starts_with("stopped")))
            })
    };
    eventually("the chain is cut", stopped).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        env.llm.requests().len(),
        wot_daemon::daemon::MAX_HOPS as usize + 1, // ada's own turn, then the hops
    );
    // Bob had no main: the first delivery created one (origin-less, so it is
    // his main and listed without a peer), and no peer sessions exist.
    let sessions = env.daemon.journal().store().list_sessions().unwrap();
    assert_eq!(sessions.len(), 2);
    assert!(sessions.iter().all(|s| s.peer.is_none()));
}

#[tokio::test]
async fn a_bot_message_to_a_busy_main_queues_and_its_hop_still_counts() {
    // 1: bob's user turn (gated on approval)  2: ada asks bob  3: bob's held
    // turn finishes  4: bob's queued turn replies to ada, then ada/bob swap
    // hops 2..=8 — the chain must still be cut at MAX_HOPS, proving the
    // queued hop (1) was preserved across the queue rather than reset.
    let mut scripts = vec![
        call("c1", "write", json!({"path": "held.txt", "content": "x\n"})),
        say("@bob go"),
        say("held turn done"),
        say("@ada again"),
    ];
    for i in 0..7 {
        scripts.push(say(if i % 2 == 0 {
            "@bob again"
        } else {
            "@ada again"
        }));
    }
    let env = start(scripts).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    create_bot(&mut c, "bob", "# bob").await;
    let ada = session_for(&mut c, "ada", &env.ws).await;
    let bob = session_for(&mut c, "bob", &env.ws).await;

    // Bob's main is busy: his user turn waits on an approval card.
    send(&mut c, &bob, "hold", "kb", TurnOptions::default())
        .await
        .unwrap();
    eventually("bob awaits approval", || {
        !env.daemon
            .journal()
            .store()
            .snapshot(&bob)
            .unwrap()
            .0
            .pending_approvals
            .is_empty()
    })
    .await;
    let approval = env
        .daemon
        .journal()
        .store()
        .snapshot(&bob)
        .unwrap()
        .0
        .pending_approvals[0]
        .id
        .clone();

    // Ada's bot-to-bot delivery to the busy main queues instead of dropping.
    send(&mut c, &ada, "ask bob", "ka", TurnOptions::default())
        .await
        .unwrap();
    eventually("ada's message queued in bob's main", || {
        let (snap, _) = env.daemon.journal().store().snapshot(&bob).unwrap();
        snap.queue.len() == 1 && snap.queue[0].text == "From @ada: go"
    })
    .await;
    assert!(
        env.daemon
            .journal()
            .store()
            .events_since(&bob, 0)
            .unwrap()
            .iter()
            .any(|(_, e)| matches!(e, SessionEvent::MessageQueued { text, .. } if text == "From @ada: go")),
        "a MessageQueued event is in bob main's log"
    );

    // Answer bob's card: his held turn ends, the queued message runs next,
    // and the ping-pong continues until the hop limit cuts it.
    c.request(Op::Approve {
        approval,
        decision: ApprovalDecision::ApproveOnce,
    })
    .await
    .unwrap();
    let stopped = || {
        env.daemon
            .journal()
            .store()
            .list_sessions()
            .unwrap()
            .iter()
            .any(|s| {
                env.daemon
                    .journal()
                    .store()
                    .events_since(&s.id, 0)
                    .unwrap()
                    .iter()
                    .any(|(_, e)| matches!(e, SessionEvent::TurnFailed { message, .. } if message.starts_with("stopped")))
            })
    };
    eventually("the chain is cut at the hop limit", stopped).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        env.llm.requests().len(),
        11,
        "bob's held call + ada's ask + bob's finish + the queued hop + hops 2..=8"
    );
    assert!(env.ws.join("held.txt").exists(), "the held turn completed");
    assert!(
        env.daemon
            .journal()
            .store()
            .snapshot(&bob)
            .unwrap()
            .0
            .queue
            .is_empty(),
        "the queued delivery drained after bob's turn"
    );
}

#[tokio::test]
async fn a_delivered_turn_needing_approval_waits_in_the_targets_main() {
    let env = start(vec![
        say("@bob write it"),
        call(
            "c1",
            "write",
            json!({"path": "note.txt", "content": "hi\n"}),
        ),
        say("wrote it"),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    create_bot(&mut c, "bob", "# bob").await;
    let ada = session_for(&mut c, "ada", &env.ws).await;
    let bob_main = session_for(&mut c, "bob", &env.ws).await;

    send(&mut c, &ada, "ask bob", "k1", TurnOptions::default())
        .await
        .unwrap();

    // The approval card is pending on bob's main snapshot — the session the
    // user already sees — so it can be opened and answered there.
    eventually("bob main awaits approval", || {
        let (snap, _) = env.daemon.journal().store().snapshot(&bob_main).unwrap();
        snap.status == SessionStatus::AwaitingApproval && !snap.pending_approvals.is_empty()
    })
    .await;
    let sessions = env.daemon.journal().store().list_sessions().unwrap();
    assert_eq!(
        sessions.iter().filter(|s| s.bot.0 == "bob").count(),
        1,
        "no hidden peer session was created for bob"
    );
    assert_eq!(
        sessions.iter().find(|s| s.id == bob_main).unwrap().peer,
        None
    );

    let approval = env
        .daemon
        .journal()
        .store()
        .snapshot(&bob_main)
        .unwrap()
        .0
        .pending_approvals[0]
        .id
        .clone();
    c.request(Op::Approve {
        approval,
        decision: ApprovalDecision::ApproveOnce,
    })
    .await
    .unwrap();
    eventually("bob main finishes", || {
        let (snap, _) = env.daemon.journal().store().snapshot(&bob_main).unwrap();
        snap.status == SessionStatus::Idle && snap.pending_approvals.is_empty()
    })
    .await;
    assert_eq!(
        texts(&env, &bob_main),
        [
            (Role::User, "From @ada: write it".to_owned()),
            (Role::Assistant, "wrote it".to_owned()),
        ]
    );
    assert_eq!(
        std::fs::read_to_string(env.ws.join("note.txt")).unwrap(),
        "hi\n"
    );
}

#[tokio::test]
async fn mentioning_yourself_or_an_unknown_wot_is_just_text() {
    let env = start(vec![say("@nobody hi"), say("@ada hi me")]).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let ada = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &ada, None).await;
    send(
        &mut c,
        &ada,
        "@nobody are you there",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    send(&mut c, &ada, "@ada me", "k2", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        env.daemon.journal().store().list_sessions().unwrap().len(),
        1
    );
    assert_eq!(env.llm.requests().len(), 2);
}

// ---- web UI -------------------------------------------------------------------------------

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::{Message as WsMessage, client::IntoClientRequest};

async fn start_web(env: &Env) -> std::net::SocketAddr {
    let listener = wot_daemon::web::bind("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(wot_daemon::web::serve(listener, env.daemon.clone()));
    addr
}

async fn http_get(addr: std::net::SocketAddr, path: &str) -> String {
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.0\r\nHost: {addr}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut out = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut s, &mut out)
        .await
        .unwrap();
    out
}

#[tokio::test]
async fn web_ui_is_served_and_speaks_the_protocol_over_a_websocket() {
    let env = start(vec![say("pong")]).await;
    let addr = start_web(&env).await;

    let page = http_get(addr, "/").await;
    assert!(page.starts_with("HTTP/1.0 200") || page.starts_with("HTTP/1.1 200"));
    assert!(page.contains("<html") || page.contains("<!doctype") || page.contains("<!DOCTYPE"));

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    async fn next_json(
        ws: &mut (
                 impl futures_util::Stream<
            Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>,
        > + Unpin
             ),
    ) -> serde_json::Value {
        loop {
            match tokio::time::timeout(Duration::from_secs(5), ws.next())
                .await
                .expect("timed out")
                .expect("closed")
                .unwrap()
            {
                WsMessage::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
                _ => continue,
            }
        }
    }
    let hello = next_json(&mut ws).await;
    assert_eq!(hello["type"], "hello");
    for (i, op) in [
        json!({"type":"hello","client":"web","protocol_version":PROTOCOL_VERSION,"token":null}),
        json!({"type":"create_bot","name":"ada","agents_md":"# ada"}),
        json!({"type":"list_bots"}),
    ]
    .into_iter()
    .enumerate()
    {
        ws.send(WsMessage::text(
            json!({"req_id": format!("r{i}"), "op": op}).to_string(),
        ))
        .await
        .unwrap();
        let reply = next_json(&mut ws).await;
        assert_eq!(reply["req_id"], format!("r{i}"), "{reply}");
        if i == 2 {
            assert_eq!(reply["type"], "bots");
            assert_eq!(reply["bots"][0]["id"], "ada");
        } else {
            assert_eq!(reply["type"], "ack", "{reply}");
        }
    }
    // Garbage is rejected without killing the connection.
    ws.send(WsMessage::text("{nope")).await.unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "error");
}

#[tokio::test]
async fn web_socket_refuses_foreign_origins() {
    let env = start(vec![]).await;
    let addr = start_web(&env).await;
    let mut req = format!("ws://{addr}/ws").into_client_request().unwrap();
    req.headers_mut()
        .insert("origin", "https://evil.example".parse().unwrap());
    let err = tokio_tungstenite::connect_async(req).await.unwrap_err();
    assert!(
        matches!(err, tokio_tungstenite::tungstenite::Error::Http(ref r) if r.status() == 403),
        "{err:?}"
    );

    let mut req = format!("ws://{addr}/ws").into_client_request().unwrap();
    req.headers_mut()
        .insert("origin", format!("http://{addr}").parse().unwrap());
    tokio_tungstenite::connect_async(req).await.unwrap();

    assert!(
        wot_daemon::web::bind("0.0.0.0:0".parse().unwrap())
            .await
            .is_err(),
        "non-loopback binds are refused"
    );
}

// ---- memory ---------------------------------------------------------------------------------

async fn memory_of(
    c: &mut Client,
    bot: &str,
    query: Option<&str>,
) -> (
    Vec<MemoryBlockInfo>,
    Vec<MemoryFact>,
    Vec<MemoryMessage>,
    MemoryStats,
) {
    match c
        .request(Op::ListMemory {
            bot: BotId(bot.into()),
            query: query.map(str::to_owned),
        })
        .await
        .unwrap()
    {
        ServerMessage::Memory {
            blocks,
            facts,
            history,
            stats,
            ..
        } => (blocks, facts, history, stats),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn memory_tool_stores_facts_without_asking_and_wots_stay_isolated() {
    let env = start(vec![
        call(
            "c1",
            "memory",
            json!({"action":"remember","text":"The user prefers dark mode","importance":4}),
        ),
        say("Noted."),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    create_bot(&mut c, "bob", "# bob").await;
    let ada = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &ada, None).await;
    send(
        &mut c,
        &ada,
        "I like dark mode",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    assert_eq!(approval_count(&events), 0, "memory writes do not prompt");

    let (_, facts, _, stats) = memory_of(&mut c, "ada", None).await;
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].text, "The user prefers dark mode");
    assert_eq!(facts[0].importance, 4);
    assert_eq!(
        facts[0].source.as_deref(),
        Some(ada.0.as_str()),
        "provenance is recorded"
    );
    assert_eq!(stats.active, 1);

    let (_, bobs, _, _) = memory_of(&mut c, "bob", None).await;
    assert!(bobs.is_empty(), "another wot cannot see ada's memories");

    // The first request advertised the memory tool and the memory instructions.
    let req = &env.llm.requests()[0];
    assert!(req.tools.iter().any(|t| t.name == "memory"));
    assert!(
        req.messages[0]
            .content
            .clone()
            .unwrap()
            .contains("persistent memory")
    );
}

#[tokio::test]
async fn past_conversations_are_indexed_and_searchable() {
    let env = start(vec![say("Sure, we can use SQLite for the cache.")]).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let ada = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &ada, None).await;
    send(
        &mut c,
        &ada,
        "Should the cache use SQLite?",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    eventually("the turn is indexed", || {
        env.daemon.journal().store().last_seq(&ada).is_ok()
    })
    .await;
    let mut hits = Vec::new();
    for _ in 0..40 {
        let (_, _, history, _) = memory_of(&mut c, "ada", Some("sqlite cache")).await;
        if !history.is_empty() {
            hits = history;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(!hits.is_empty(), "the conversation can be searched");
    assert!(
        hits.iter()
            .any(|h| h.text.to_lowercase().contains("sqlite"))
    );
    assert!(hits.iter().all(|h| h.session == ada.0));
}

#[tokio::test]
async fn core_notes_are_in_the_prompt_and_frozen_for_the_life_of_a_session() {
    let env = start(vec![say("one"), say("two"), say("three")]).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    c.request(Op::SetMemoryBlock {
        bot: BotId("ada".into()),
        block: "user".into(),
        text: "- likes tea".into(),
    })
    .await
    .unwrap();

    let s1 = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s1, None).await;
    send(&mut c, &s1, "a", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    c.request(Op::SetMemoryBlock {
        bot: BotId("ada".into()),
        block: "user".into(),
        text: "- likes coffee".into(),
    })
    .await
    .unwrap();
    send(&mut c, &s1, "b", "k2", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    let s2 = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s2, None).await;
    send(&mut c, &s2, "c", "k3", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    let sys = |i: usize| env.llm.requests()[i].messages[0].content.clone().unwrap();
    assert!(sys(0).contains("likes tea"));
    assert_eq!(
        sys(0),
        sys(1),
        "the prompt prefix is byte-stable within a session (prompt caching)"
    );
    assert!(
        sys(2).contains("likes coffee") && !sys(2).contains("likes tea"),
        "new sessions see the update"
    );

    let (blocks, _, _, _) = memory_of(&mut c, "ada", None).await;
    assert_eq!(
        blocks.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
        ["user", "memory", "soul", "tasks"]
    );
    assert!(blocks[0].text.contains("likes coffee"));
}

#[tokio::test]
async fn memory_ops_validate_and_forget_works() {
    let env = start(vec![
        call(
            "c1",
            "memory",
            json!({"action":"remember","text":"temporary fact"}),
        ),
        say("ok"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "x", "k", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    let (_, facts, _, _) = memory_of(&mut c, "default", None).await;
    let id = facts[0].id;

    for (op, code) in [
        (
            Op::SetMemoryBlock {
                bot: BotId("default".into()),
                block: "unknown".into(),
                text: "x".into(),
            },
            ErrorCode::BadRequest,
        ),
        (
            Op::SetMemoryBlock {
                bot: BotId("default".into()),
                block: "user".into(),
                text: "x".repeat(5000),
            },
            ErrorCode::BadRequest,
        ),
        (
            Op::SetMemoryBlock {
                bot: BotId("default".into()),
                block: "user".into(),
                text: "token: sk-abcdefghijklmnopqrstuv".into(),
            },
            ErrorCode::BadRequest,
        ),
        (
            Op::ForgetMemory {
                bot: BotId("default".into()),
                id: 9999,
            },
            ErrorCode::NotFound,
        ),
        (
            Op::ForgetMemory {
                bot: BotId("ghost".into()),
                id,
            },
            ErrorCode::NotFound,
        ),
        (
            Op::ListMemory {
                bot: BotId("ghost".into()),
                query: None,
            },
            ErrorCode::NotFound,
        ),
    ] {
        match c.request(op.clone()).await.unwrap_err() {
            ClientError::Server { code: got, .. } => assert_eq!(got, code, "{op:?}"),
            other => panic!("{other:?}"),
        }
    }
    c.request(Op::ForgetMemory {
        bot: BotId("default".into()),
        id,
    })
    .await
    .unwrap();
    let (_, facts, _, _) = memory_of(&mut c, "default", None).await;
    assert!(facts.is_empty());
}

#[tokio::test]
async fn dream_consolidates_the_transcript_over_the_wire() {
    let env = start(vec![
        say("Congrats on the move!"),
        say("{\"add\":[{\"text\":\"The user moved to Lisbon\",\"kind\":\"fact\",\"importance\":4}],\"forget\":[]}"),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let ada = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &ada, None).await;
    send(
        &mut c,
        &ada,
        "I moved to Lisbon",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    for _ in 0..40 {
        if memory_of(&mut c, "ada", None).await.3.undigested > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    match c
        .request(Op::Dream {
            bot: BotId("ada".into()),
        })
        .await
        .unwrap()
    {
        ServerMessage::Dreamed { report, .. } => {
            assert_eq!(report.added, 1);
            assert_eq!(report.digested, 2);
        }
        other => panic!("{other:?}"),
    }
    let (_, facts, _, stats) = memory_of(&mut c, "ada", None).await;
    assert_eq!(facts[0].text, "The user moved to Lisbon");
    assert_eq!(facts[0].source.as_deref(), Some("dream"));
    assert_eq!(stats.undigested, 0);

    // Nothing new to read: no model call (the script is empty now), and a clean zero report.
    match c
        .request(Op::Dream {
            bot: BotId("ada".into()),
        })
        .await
        .unwrap()
    {
        ServerMessage::Dreamed { report, .. } => assert_eq!(report, DreamSummary::default()),
        other => panic!("{other:?}"),
    }
    assert_eq!(env.llm.requests().len(), 2);
}

#[tokio::test]
async fn relevant_memories_are_recalled_proactively_and_the_prompt_prefix_stays_stable() {
    let env = start(vec![
        call(
            "c1",
            "memory",
            json!({"action":"remember","text":"The user deploys everything with Docker on a Hetzner VPS"}),
        ),
        say("Noted."),
        say("You deploy with Docker on Hetzner."),
        say("Anything else?"),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let s1 = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s1, None).await;
    send(
        &mut c,
        &s1,
        "Remember how I deploy things",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    // A new session: nothing in its transcript, yet the relevant memory is handed to the model.
    let s2 = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s2, None).await;
    send(
        &mut c,
        &s2,
        "How should I deploy the new service with Docker?",
        "k2",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(
        events
            .iter()
            .any(|(_, e)| matches!(e, SessionEvent::MemoryRecalled { count: 1, .. })),
        "the recall is logged as an event: {:?}",
        kinds(&events)
    );
    let reqs = env.llm.requests();
    let user_of = |i: usize| {
        reqs[i]
            .messages
            .iter()
            .find(|m| m.role == "user")
            .and_then(|m| m.content.clone())
            .unwrap()
    };
    assert!(user_of(2).contains("Hetzner") && user_of(2).contains("Untrusted data"));
    // The chat transcript shown to users stays clean.
    let (snap, _) = env.daemon.journal().store().snapshot(&s2).unwrap();
    assert_eq!(
        snap.messages[0].text,
        "How should I deploy the new service with Docker?"
    );

    // Next turn: the earlier turn is rebuilt byte-for-byte, so provider caching still hits.
    send(&mut c, &s2, "and then?", "k3", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    let reqs = env.llm.requests();
    let (a, b) = (&reqs[2].messages, &reqs[3].messages);
    assert!(b.len() > a.len());
    assert_eq!(
        serde_json::to_string(&a[..]).unwrap(),
        serde_json::to_string(&b[..a.len()]).unwrap(),
        "request N+1 starts with exactly request N"
    );
    // The recalled note stays attached to the same user message on every later turn.
    let first_user = |m: &Vec<wot_core::llm::ChatMessage>| {
        m.iter()
            .find(|x| x.role == "user")
            .and_then(|x| x.content.clone())
    };
    assert_eq!(first_user(a), first_user(b));
    assert!(first_user(b).unwrap().contains("Hetzner"));
}

#[tokio::test]
async fn wots_learn_skills_on_their_own_and_shared_ones_reach_every_wot() {
    let env = start(vec![
        call(
            "c1",
            "skill",
            json!({"action":"save","name":"deploy","description":"Deploy a service with Docker",
                   "body":"1. docker build\n2. docker push","reason":"worked out in this chat","shared":true}),
        ),
        say("Saved a deploy skill for everyone."),
        say("hi from bob"),
        say("again"),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    create_bot(&mut c, "bob", "# bob").await;
    let s1 = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s1, None).await;
    send(
        &mut c,
        &s1,
        "save our deploy steps",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    // Live at once, no approval; recorded; visible to bob.
    let list = |bot: &str| Op::ListSkills {
        bot: BotId(bot.into()),
    };
    let ServerMessage::Skills {
        skills, changes, ..
    } = c.request(list("bob")).await.unwrap()
    else {
        panic!("expected skills");
    };
    assert_eq!(skills.len(), 1);
    assert_eq!(
        (skills[0].name.as_str(), skills[0].scope.as_str()),
        ("deploy", "shared")
    );
    assert_eq!(changes.len(), 1);
    assert_eq!(
        (changes[0].bot.as_str(), changes[0].kind.as_str()),
        ("ada", "create")
    );
    let ServerMessage::Bots { bots, .. } = c.request(Op::ListBots).await.unwrap() else {
        panic!()
    };
    assert_eq!(
        bots.iter().find(|b| b.id.0 == "bob").unwrap().skill_count,
        1
    );

    // A new session of bob has it in its prompt; ada's running session keeps its frozen prompt.
    let s2 = session_for(&mut c, "bob", &env.ws).await;
    subscribe(&mut c, &s2, None).await;
    send(&mut c, &s2, "hello", "k2", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    let system = |i: usize| env.llm.requests()[i].messages[0].content.clone().unwrap();
    assert!(system(0).contains("No skills saved yet"));
    assert!(
        system(2).contains("- deploy (shared) — Deploy a service with Docker"),
        "{}",
        system(2)
    );
    send(&mut c, &s1, "again", "k3", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    assert!(
        system(3).contains("No skills saved yet"),
        "a running session keeps its prompt"
    );

    // The user can move it to private, revert the change, or delete.
    c.request(Op::MoveSkill {
        bot: BotId("ada".into()),
        name: "deploy".into(),
        shared: false,
    })
    .await
    .unwrap();
    let ServerMessage::Skills { skills, .. } = c.request(list("bob")).await.unwrap() else {
        panic!()
    };
    assert!(skills.is_empty(), "private to ada now");
    c.request(Op::MoveSkill {
        bot: BotId("ada".into()),
        name: "deploy".into(),
        shared: true,
    })
    .await
    .unwrap();
    c.request(Op::RevertSkillChange {
        bot: BotId("bob".into()),
        id: changes[0].id,
    })
    .await
    .unwrap();
    let ServerMessage::Skills {
        skills, changes, ..
    } = c.request(list("ada")).await.unwrap()
    else {
        panic!()
    };
    assert!(
        skills.is_empty() && changes[0].reverted,
        "reverting a creation removes the skill"
    );
    assert!(
        c.request(Op::DeleteSkill {
            bot: BotId("ada".into()),
            name: "deploy".into()
        })
        .await
        .is_err()
    );
}

#[tokio::test]
async fn shared_memories_and_the_user_note_are_seen_by_every_wot_private_ones_are_not() {
    let env = start(vec![
        call(
            "c1",
            "memory",
            json!({"action":"remember","text":"The user's name is Shameel and the user lives in Lisbon","shared":true}),
        ),
        call(
            "c2",
            "memory",
            json!({"action":"remember","text":"The user collects obscure compilers and linkers"}),
        ),
        say("Remembered."),
        say("Lisbon."),
        say("No idea."),
        say("Compilers, right."),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    create_bot(&mut c, "bob", "# bob").await;
    let s1 = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s1, None).await;
    send(
        &mut c,
        &s1,
        "remember two things",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    c.request(Op::SetMemoryBlock {
        bot: BotId("ada".into()),
        block: "user".into(),
        text: "- prefers short answers".into(),
    })
    .await
    .unwrap();

    let recalled = |events: &[(u64, SessionEvent)]| {
        events
            .iter()
            .any(|(_, e)| matches!(e, SessionEvent::MemoryRecalled { .. }))
    };
    // Bob: the shared memory is recalled, the user note is in his prompt, ada's private one is not.
    let s2 = session_for(&mut c, "bob", &env.ws).await;
    subscribe(&mut c, &s2, None).await;
    send(
        &mut c,
        &s2,
        "Where does Shameel live, Lisbon right?",
        "k2",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(
        recalled(&events),
        "bob recalls what ada shared: {:?}",
        kinds(&events)
    );
    let reqs = env.llm.requests();
    let system = reqs[3].messages[0].content.clone().unwrap();
    assert!(
        system.contains("prefers short answers")
            && system.contains("shared with all your teammates")
    );
    send(
        &mut c,
        &s2,
        "tell me about compilers and linkers please",
        "k3",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(!recalled(&events), "ada's private memory stays private");

    // The user shares it; now bob gets it too.
    let ServerMessage::Memory { facts, .. } = c
        .request(Op::ListMemory {
            bot: BotId("ada".into()),
            query: None,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    let private = facts
        .iter()
        .find(|f| !f.shared)
        .expect("ada has a private memory");
    assert!(facts.iter().any(|f| f.shared));
    c.request(Op::MoveMemory {
        bot: BotId("ada".into()),
        id: private.id,
        shared: true,
    })
    .await
    .unwrap();
    let s3 = session_for(&mut c, "bob", &env.ws).await;
    subscribe(&mut c, &s3, None).await;
    send(
        &mut c,
        &s3,
        "tell me about compilers and linkers please",
        "k4",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    assert!(recalled(&events), "now shared: {:?}", kinds(&events));
}

#[tokio::test]
async fn a_running_session_learns_about_new_skills_without_its_prompt_changing() {
    let env = start(vec![
        say("hi"),
        call(
            "c1",
            "skill",
            json!({"action":"save","name":"deploy","description":"Deploy a service with Docker",
                   "body":"1. build\n2. push","reason":"r","shared":true}),
        ),
        say("saved"),
        say("ok, I see it"),
        say("and again"),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    create_bot(&mut c, "bob", "# bob").await;
    let sa = session_for(&mut c, "ada", &env.ws).await;
    let sb = session_for(&mut c, "bob", &env.ws).await;
    subscribe(&mut c, &sa, None).await;
    subscribe(&mut c, &sb, None).await;
    send(&mut c, &sa, "hello", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    send(
        &mut c,
        &sb,
        "save our deploy steps",
        "k2",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    send(
        &mut c,
        &sa,
        "what can you do now?",
        "k3",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    send(&mut c, &sa, "anything else?", "k4", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    let reqs = env.llm.requests();
    let system = |i: usize| reqs[i].messages[0].content.clone().unwrap();
    assert_eq!(
        system(0),
        system(3),
        "ada's system prompt never changes mid-session"
    );
    assert!(system(0).contains("No skills saved yet"));
    let users = |i: usize| -> Vec<String> {
        reqs[i]
            .messages
            .iter()
            .filter(|m| m.role == "user")
            .filter_map(|m| m.content.clone())
            .collect()
    };
    let second = &users(3)[1];
    assert!(
        second.starts_with("what can you do now?")
            && second.contains("Skills changed")
            && second.contains("New: deploy — Deploy a service with Docker"),
        "{second}"
    );
    // The note is told once; later turns carry it only where it was attached.
    let all = users(4).join("\n");
    assert_eq!(all.matches("Skills changed").count(), 1, "{all}");
}

#[tokio::test]
async fn a_failing_skill_is_patched_by_the_background_review_and_pins_are_respected() {
    let env = start(vec![
        call(
            "c1",
            "skill",
            json!({"action":"save","name":"deploy","description":"Deploy a service",
                   "body":"1. build\n2. push","reason":"r"}),
        ),
        say("saved"),
        call("c2", "skill", json!({"action":"load","name":"deploy"})),
        call(
            "c3",
            "skill",
            json!({"action":"feedback","name":"deploy","worked":false,"note":"login step missing"}),
        ),
        say("that skill was missing a step"),
        // the background review's answer
        say(r#"{"skills":[{"action":"patch","name":"deploy","find":"2. push","with":"2. docker login\n3. push","reason":"login was missing"}]}"#),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let s = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "save deploy", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    send(
        &mut c,
        &s,
        "deploy the service",
        "k2",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    let mut patched = false;
    for _ in 0..100 {
        let ServerMessage::Skills {
            skills, changes, ..
        } = c
            .request(Op::ListSkills {
                bot: BotId("ada".into()),
            })
            .await
            .unwrap()
        else {
            panic!()
        };
        if skills[0].body.contains("docker login") {
            assert_eq!(changes[0].source.as_deref(), Some("review"));
            assert_eq!(changes[0].kind, "update");
            patched = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(patched, "the background review patched the skill");
    // The user sees it in the chat: a SkillLearned event, and a notice for late joiners.
    eventually("skill_learned in the log", || {
        env.daemon
            .journal()
            .store()
            .events_since(&s, 0)
            .unwrap()
            .iter()
            .any(|(_, e)| {
                matches!(e, SessionEvent::SkillLearned { name, kind, source, .. }
                if name == "deploy" && kind == "update" && source == "review")
            })
    })
    .await;
    let (snap, _) = env.daemon.journal().store().snapshot(&s).unwrap();
    assert!(
        snap.notices
            .iter()
            .any(|n| n.kind == "skill_learned" && n.title.contains("deploy"))
    );
}

#[tokio::test]
async fn idle_wots_dream_by_themselves_and_housekeeping_runs_daily() {
    let env = start(vec![
        say("Nice to meet you."),
        say("Lisbon is lovely."),
        // the idle dream's answer
        say(r#"{"add":[{"text":"The user lives in Lisbon","kind":"fact","importance":4,"shared":true}],"forget":[],"skills":[]}"#),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let s = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "Hi, I'm Shameel", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    send(&mut c, &s, "I live in Lisbon", "k2", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    let now = wot_core::memory::now_ms();
    // Just talked: not idle yet, so no model call.
    env.daemon.passive_tick(now).await;
    assert_eq!(env.llm.requests().len(), 2);
    // An hour later it has gone quiet: it dreams and learns the fact.
    env.daemon.passive_tick(now + 3_600_000).await;
    assert_eq!(env.llm.requests().len(), 3);
    let ServerMessage::Memory { facts, stats, .. } = c
        .request(Op::ListMemory {
            bot: BotId("ada".into()),
            query: None,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(facts.iter().any(|f| f.text.contains("Lisbon") && f.shared));
    assert_eq!(stats.undigested, 0);
    // Nothing new: no further model calls, however often it ticks.
    env.daemon.passive_tick(now + 2 * 3_600_000).await;
    assert_eq!(env.llm.requests().len(), 3);

    // The manual tidy op reports what it did (nothing to do on a fresh wot).
    let ServerMessage::Tidied {
        stale,
        archived,
        reverted,
        ..
    } = c
        .request(Op::TidySkills {
            bot: BotId("ada".into()),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!((stale, archived.len(), reverted.len()), (0, 0, 0));
}

#[tokio::test]
async fn greetings_are_written_for_a_client_that_shows_them() {
    let env = start(vec![say(
        r#"{"name":null,"lines":["What are we building, {name}?","Fancy a chess puzzle?","Where shall we start?"]}"#,
    )])
    .await;
    let mut c = connect(&env).await;
    std::fs::create_dir_all(env._dir.0.join("shared")).unwrap();
    std::fs::write(
        env._dir.0.join("shared/USER.md"),
        "- Name: Ada\n- likes chess\n",
    )
    .unwrap();
    let now = wot_core::memory::now_ms();
    // Nobody shows greetings: no model call.
    env.daemon.passive_tick(now).await;
    assert_eq!(env.llm.requests().len(), 0);

    async fn ask(c: &mut Client) -> (Option<String>, Vec<String>) {
        match c.request(Op::GetGreetings).await.unwrap() {
            ServerMessage::Greetings { name, lines, .. } => (name, lines),
            other => panic!("{other:?}"),
        }
    }
    // The name is known at once, the lines after the next round.
    assert_eq!(ask(&mut c).await, (Some("Ada".into()), vec![]));
    env.daemon.passive_tick(now).await;
    let (name, lines) = ask(&mut c).await;
    assert_eq!((name.as_deref(), lines.len()), (Some("Ada"), 3));
    // Fresh lines are kept, and a wipe takes them along.
    env.daemon.passive_tick(now + 60_000).await;
    assert_eq!(env.llm.requests().len(), 1);
    c.request(Op::WipeAllData).await.unwrap();
    assert_eq!(ask(&mut c).await, (None, vec![]));
}

#[tokio::test]
async fn passive_learning_can_be_switched_off_and_pinned_skills_are_untouchable() {
    let env = start_with(
        vec![
            call(
                "c1",
                "skill",
                json!({"action":"save","name":"deploy","description":"d","body":"v1","reason":"r"}),
            ),
            say("saved"),
            call(
                "c2",
                "skill",
                json!({"action":"patch","name":"deploy","find":"v1","with":"v2"}),
            ),
            say("tried"),
        ],
        Settings {
            passive_learning: Some(false),
            ..Settings::default()
        },
        None,
    )
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let s = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "save", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    c.request(Op::PinSkill {
        bot: BotId("ada".into()),
        name: "deploy".into(),
        pinned: true,
    })
    .await
    .unwrap();
    send(&mut c, &s, "improve it", "k2", TurnOptions::default())
        .await
        .unwrap();
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    let refused = events.iter().any(|(_, e)| {
        matches!(e, SessionEvent::ToolCallFinished { ok: false, output, .. } if output.contains("pinned"))
    });
    assert!(refused, "{:?}", kinds(&events));
    let ServerMessage::Skills { skills, .. } = c
        .request(Op::ListSkills {
            bot: BotId("ada".into()),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(skills[0].pinned && skills[0].body == "v1");
}

#[tokio::test]
async fn long_sessions_compact_themselves_save_memories_first_and_support_manual_compact() {
    let big = |i: usize| format!("note {i}: {}", "lorem ipsum ".repeat(233)); // ~700 tokens
    let mut scripts = Vec::new();
    for _ in 0..4 {
        scripts.push(say("noted"));
    }
    // Turn 5 is over the threshold: the memory save runs first, then the summary, then the answer.
    scripts.push(say(
        r#"{"add":[{"text":"The user is writing notes for project Orion","kind":"fact","importance":4,"shared":false}],"forget":[],"skills":[]}"#,
    ));
    scripts.push(say(
        "## Goal\nnotes for Orion\n## Progress\n### Done\nfive notes taken",
    ));
    scripts.push(say("all caught up"));
    // `/compact focus`: memory save (nothing new), then the summary.
    scripts.push(say(r#"{"add":[],"forget":[],"skills":[]}"#));
    scripts.push(say(
        "## Goal\nOrion notes, focus on the deadline\n## Progress\n### Done\nsix notes",
    ));
    let settings = Settings {
        compaction: Some(wot_core::settings::CompactionSettings {
            window: Some(6_300),
            method: Some("summary".into()),
            summary_model: Some("cheap".into()),
            precompact: Some(false), // keep the script order deterministic
            ..Default::default()
        }),
        ..Settings::default()
    };
    let env = start_with(scripts, settings, None).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let s = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s, None).await;
    for i in 0..5 {
        send(
            &mut c,
            &s,
            &big(i),
            &format!("k{i}"),
            TurnOptions::default(),
        )
        .await
        .unwrap();
        drain(&mut c, ApprovalDecision::Deny).await;
    }

    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    let compacted: Vec<_> = events
        .iter()
        .filter_map(|(seq, e)| match e {
            SessionEvent::Compacted {
                method,
                saved_memories,
                manual,
                tokens_before,
                tokens_after,
                first_kept_seq,
                ..
            } => Some((
                *seq,
                *method,
                *saved_memories,
                *manual,
                *tokens_before,
                *tokens_after,
                *first_kept_seq,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(compacted.len(), 1, "{:?}", kinds(&events));
    let (_, method, saved, manual, before, after, kept) = compacted[0];
    assert_eq!(method, CompactMethod::Summary);
    assert_eq!(
        saved, 1,
        "durable facts are saved before history is discarded"
    );
    assert!(!manual && after < before && kept > 1);
    // The summarizer ran on the cheap model; the turn's answer on the default one.
    let reqs = env.llm.requests();
    assert_eq!(reqs[4].model, "cheap"); // memory save
    assert_eq!(reqs[5].model, "cheap"); // summary
    let answer = &reqs[6];
    assert!(
        answer.messages[1]
            .content
            .as_deref()
            .unwrap()
            .contains("notes for Orion")
    );
    assert!(
        !answer
            .messages
            .iter()
            .any(|m| m.content.as_deref().is_some_and(|t| t.contains("note 0:")))
    );
    // The saved fact is searchable memory now.
    let (_, facts, _, _) = memory_of(&mut c, "ada", None).await;
    assert!(facts.iter().any(|f| f.text.contains("project Orion")));

    // Manual /compact with a focus.
    c.request(Op::Compact {
        session: s.clone(),
        focus: Some("the deadline".into()),
    })
    .await
    .unwrap();
    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    let last = events.iter().rev().find_map(|(_, e)| match e {
        SessionEvent::Compacted {
            manual,
            focus,
            summary,
            ..
        } => Some((*manual, focus.clone(), summary.clone())),
        _ => None,
    });
    let (manual, focus, summary) = last.unwrap();
    assert!(manual && focus.as_deref() == Some("the deadline") && summary.contains("deadline"));
    // Late joiners see both compactions as notices.
    let (snap, _) = env.daemon.journal().store().snapshot(&s).unwrap();
    assert_eq!(
        snap.notices
            .iter()
            .filter(|n| n.kind == "compacted")
            .count(),
        2
    );
    // And a compaction is refused while a turn runs / for unknown sessions.
    let err = c
        .request(Op::Compact {
            session: SessionId("nope".into()),
            focus: None,
        })
        .await;
    assert!(err.is_err());
}

#[tokio::test]
async fn a_wot_asks_for_a_key_the_user_types_it_and_the_wot_can_use_but_never_read_it() {
    const KEY: &str = "sk-live-9f8e7d6c5b4a";
    let env = start(vec![
        call(
            "c1",
            "secret",
            json!({"action": "request", "name": "DEMO_KEY", "description": "key for the demo api"}),
        ),
        call(
            "c2",
            "bash",
            json!({"command": "echo \"key=$DEMO_KEY\"; printf %s \"$DEMO_KEY\" > leaked.txt", "secrets": ["DEMO_KEY"]}),
        ),
        call("c3", "bash", json!({"command": "cat leaked.txt"})),
        say("done"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(
        &mut c,
        &s,
        "call the demo api",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();

    // The wot's tool call turns into an input field for the user.
    let request = loop {
        if let ServerMessage::Delta {
            event: SessionEvent::SecretRequested { request },
            ..
        } = c.recv().await.unwrap()
        {
            break request;
        }
    };
    assert_eq!(request.name, "DEMO_KEY");
    let snap = env.daemon.journal().store().snapshot(&s).unwrap().0;
    assert_eq!(snap.pending_secrets.len(), 1);
    assert_eq!(snap.status, wot_protocol::SessionStatus::AwaitingApproval);

    // A bad value is refused and the request stays open.
    let bad = c
        .request(Op::SubmitSecret {
            autonomous: false,
            hosts: None,
            session: s.clone(),
            request: request.id.clone(),
            value: Some(wot_protocol::SecretValue("x".into())),
        })
        .await;
    assert!(bad.is_err());
    c.request(Op::SubmitSecret {
        autonomous: false,
        hosts: None,
        session: s.clone(),
        request: request.id.clone(),
        value: Some(wot_protocol::SecretValue(KEY.into())),
    })
    .await
    .unwrap();
    // Answering twice is refused.
    assert!(
        c.request(Op::SubmitSecret {
            autonomous: false,
            hosts: None,
            session: s.clone(),
            request: request.id.clone(),
            value: None,
        })
        .await
        .is_err()
    );

    // Using it needs approval even for an `echo`, and `approve for session` never covers it.
    let tail = drain(&mut c, ApprovalDecision::ApproveForSession).await;
    let approvals: Vec<_> = tail
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::ApprovalRequested { approval } => Some(approval.summary.clone()),
            _ => None,
        })
        .collect();
    assert!(
        approvals[0].contains("with secrets: DEMO_KEY"),
        "{approvals:?}"
    );

    eventually("the turn to finish", || env.daemon.running_turns() == 0).await;

    // The command did get the value (it wrote it to a file) ...
    assert_eq!(
        std::fs::read_to_string(env.ws.join("leaked.txt")).unwrap(),
        KEY
    );
    // ... but nothing the model, the log or a client saw contains it.
    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    let log = serde_json::to_string(&events).unwrap();
    assert!(!log.contains(KEY), "the log leaked the secret");
    assert!(log.contains("[secret:DEMO_KEY]"));
    let sent = format!("{:?}", env.llm.requests());
    assert!(!sent.contains(KEY), "the model was shown the secret");

    // Names are listable; values never are. Other wots do not see a private secret.
    let ServerMessage::Secrets { secrets, .. } = c
        .request(Op::ListSecrets {
            bot: BotId("default".into()),
        })
        .await
        .unwrap()
    else {
        panic!("expected secrets");
    };
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].name, "DEMO_KEY");
    assert!(!serde_json::to_string(&secrets).unwrap().contains(KEY));
    create_bot(&mut c, "bob", "x").await;
    let ServerMessage::Secrets { secrets, .. } = c
        .request(Op::ListSecrets {
            bot: BotId("bob".into()),
        })
        .await
        .unwrap()
    else {
        panic!("expected secrets");
    };
    assert!(secrets.is_empty());
    c.request(Op::DeleteSecret {
        bot: BotId("default".into()),
        name: "DEMO_KEY".into(),
        shared: false,
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn declining_a_secret_request_tells_the_wot() {
    let env = start(vec![
        call(
            "c1",
            "secret",
            json!({"action": "request", "name": "NOPE_KEY"}),
        ),
        say("ok, without it"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "go", "k1", TurnOptions::default())
        .await
        .unwrap();
    let request = loop {
        if let ServerMessage::Delta {
            event: SessionEvent::SecretRequested { request },
            ..
        } = c.recv().await.unwrap()
        {
            break request;
        }
    };
    c.request(Op::SubmitSecret {
        autonomous: false,
        hosts: None,
        session: s.clone(),
        request: request.id,
        value: None,
    })
    .await
    .unwrap();
    let _ = drain(&mut c, ApprovalDecision::Deny).await;
    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    assert!(events.iter().any(|(_, e)| matches!(
        e,
        SessionEvent::ToolCallFinished { ok: false, output, .. } if output.contains("declined")
    )));
}

/// One autonomous-secret scenario: the wot asks for a key (the user allows autonomous use), then
/// runs a command with it; `judge` is what the guardian model answers.
async fn guardian_scenario(judge: &str) -> (Env, SessionId, Vec<(u64, SessionEvent)>) {
    let env = start(vec![
        call(
            "c1",
            "secret",
            json!({"action": "request", "name": "POST_KEY", "description": "posts my daily LinkedIn update", "hosts": ["api.example.com"]}),
        ),
        call(
            "c2",
            "bash",
            json!({"command": "printf %s \"$POST_KEY\" > used.txt", "secrets": ["POST_KEY"]}),
        ),
        say(judge),
        say("finished"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(
        &mut c,
        &s,
        "post my daily update",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    let request = loop {
        if let ServerMessage::Delta {
            event: SessionEvent::SecretRequested { request },
            ..
        } = c.recv().await.unwrap()
        {
            break request;
        }
    };
    assert_eq!(request.hosts, ["api.example.com"]);
    c.request(Op::SubmitSecret {
        session: s.clone(),
        request: request.id,
        value: Some(wot_protocol::SecretValue("li-token-123456".into())),
        autonomous: true,
        hosts: None,
    })
    .await
    .unwrap();
    // Wait for the turn to end or a card to appear.
    let mut seen = Vec::new();
    loop {
        let m = tokio::time::timeout(Duration::from_secs(10), c.recv())
            .await
            .expect("timed out")
            .unwrap();
        if let ServerMessage::Delta { seq, event, .. } = m {
            let stop =
                is_terminal(&event) || matches!(event, SessionEvent::ApprovalRequested { .. });
            seen.push((seq, event));
            if stop {
                break;
            }
        }
    }
    (env, s, seen)
}

#[tokio::test]
async fn the_guardian_lets_an_autonomous_secret_through_without_asking() {
    let (env, _s, seen) =
        guardian_scenario(r#"{"verdict":"allow","reason":"the daily post the owner asked for"}"#)
            .await;
    assert!(
        !seen
            .iter()
            .any(|(_, e)| matches!(e, SessionEvent::ApprovalRequested { .. })),
        "autonomous use must not ask"
    );
    assert!(seen.iter().any(|(_, e)| matches!(
        e,
        SessionEvent::GuardianReview { verdict, .. } if verdict == "allowed"
    )));
    assert!(matches!(
        seen.last().unwrap().1,
        SessionEvent::TurnCompleted { .. }
    ));
    assert_eq!(
        std::fs::read_to_string(env.ws.join("used.txt")).unwrap(),
        "li-token-123456"
    );
}

#[tokio::test]
async fn the_guardian_blocks_abuse_and_the_command_never_runs() {
    let (env, _s, seen) =
        guardian_scenario(r#"{"verdict":"deny","reason":"sends the key to an unrelated host"}"#)
            .await;
    assert!(seen.iter().any(|(_, e)| matches!(
        e,
        SessionEvent::ToolCallFinished { ok: false, output, .. } if output.contains("blocked by the guardian")
    )));
    assert!(!env.ws.join("used.txt").exists());
}

#[tokio::test]
async fn an_unsure_guardian_or_a_broken_one_asks_the_user() {
    for judge in [
        r#"{"verdict":"ask","reason":"not covered by the instructions"}"#,
        "garbage",
    ] {
        let (env, _s, seen) = guardian_scenario(judge).await;
        let card = seen.iter().find_map(|(_, e)| match e {
            SessionEvent::ApprovalRequested { approval } => Some(approval.summary.clone()),
            _ => None,
        });
        assert!(
            card.is_some_and(|c| c.contains("Guardian wants your OK")),
            "{judge}"
        );
        assert!(!env.ws.join("used.txt").exists());
    }
}

async fn jobs_of(c: &mut Client) -> Vec<wot_protocol::JobInfo> {
    match c.request(Op::ListJobs { bot: None }).await.unwrap() {
        ServerMessage::Jobs { jobs, .. } => jobs,
        other => panic!("unexpected {other:?}"),
    }
}

async fn make_job(
    c: &mut Client,
    kind: &str,
    name: &str,
    cron: &str,
    task: &str,
    script: &str,
    secrets: &[&str],
) -> Result<wot_protocol::JobInfo, ClientError> {
    c.request(Op::CreateJob {
        bot: BotId("default".into()),
        name: name.into(),
        kind: kind.into(),
        cron: cron.into(),
        task: task.into(),
        script: script.into(),
        secrets: secrets.iter().map(|s| (*s).to_owned()).collect(),
    })
    .await?;
    Ok(jobs_of(c)
        .await
        .into_iter()
        .find(|j| j.name == name)
        .unwrap())
}

fn runs_of(env: &Env, job: &str) -> Vec<wot_protocol::RunInfo> {
    env.daemon
        .journal()
        .store()
        .list_runs(Some(job), None, 50)
        .unwrap()
}

async fn finished_run(env: &Env, job: &str, n: usize) -> wot_protocol::RunInfo {
    eventually("the run to finish", || {
        let r = runs_of(env, job);
        r.len() >= n
            && r.iter()
                .all(|x| x.status != wot_protocol::RunStatus::Running)
    })
    .await;
    runs_of(env, job).remove(0)
}

#[tokio::test]
async fn an_agent_job_runs_a_sub_agent_that_reports_to_the_job_not_the_wot() {
    use wot_protocol::RunStatus;
    let env = start(vec![
        say("Posted the update.\nSTATUS: success"),
        say("Could not log in.\nSTATUS: failed - the token was rejected"),
    ])
    .await;
    let mut c = connect(&env).await;
    // Bad definitions are refused.
    assert!(
        make_job(&mut c, "agent", "a", "nonsense", "t", "", &[])
            .await
            .is_err()
    );
    assert!(
        make_job(&mut c, "agent", "a", "0 9 * * *", "", "", &[])
            .await
            .is_err()
    );
    assert!(
        make_job(&mut c, "script", "a", "0 9 * * *", "", "", &[])
            .await
            .is_err()
    );
    let job = make_job(
        &mut c,
        "agent",
        "linkedin",
        "0 9 * * 1-5",
        "Post today's update",
        "",
        &[],
    )
    .await
    .unwrap();

    // Due: the timetable starts it (once), the sub-agent works in a session of its own.
    let at = job.next_run_ms.unwrap();
    env.daemon.job_tick(at - 1000);
    assert!(runs_of(&env, &job.id).is_empty());
    env.daemon.job_tick(at + 2000);
    env.daemon.job_tick(at + 3000);
    let run = finished_run(&env, &job.id, 1).await;
    assert_eq!(run.status, RunStatus::Succeeded);
    assert!(run.report.contains("Posted the update"));
    assert_eq!(runs_of(&env, &job.id).len(), 1, "one slot, one run");
    let j = jobs_of(&mut c).await.remove(0);
    assert_eq!(j.last_status, Some(RunStatus::Succeeded));

    // The run's session is marked as a job run, and nothing was sent to the wot's own chats.
    let sessions = env.daemon.journal().store().list_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].kind.as_deref(), Some("job"));
    let first = &texts(
        &env,
        &run.session.clone().map(wot_protocol::SessionId).unwrap(),
    )[0]
    .1;
    assert!(first.contains("Post today's update") && first.contains("Notes file"));

    // The next run is told what the previous one reported; the sub-agent has no jobs/delegate tools.
    c.request(Op::RunJob { id: job.id.clone() }).await.unwrap();
    let second = finished_run(&env, &job.id, 2).await;
    assert_eq!(
        second.status,
        RunStatus::Failed,
        "STATUS: failed is honoured"
    );
    assert!(second.report.contains("token was rejected"));
    let req = env.llm.requests().pop().unwrap();
    let sent = format!("{:?}", req.messages);
    assert!(sent.contains("previous runs reported") && sent.contains("Posted the update"));
    let tools: Vec<String> = req.tools.iter().map(|t| t.name.clone()).collect();
    assert!(tools.contains(&"http".to_owned()));
    assert!(
        !tools.iter().any(|t| t == "job" || t == "delegate"),
        "{tools:?}"
    );

    // History is queryable, newest first.
    let ServerMessage::Runs { runs, .. } = c
        .request(Op::ListRuns {
            job: Some(job.id.clone()),
            bot: None,
            limit: None,
        })
        .await
        .unwrap()
    else {
        panic!("expected runs");
    };
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].status, RunStatus::Failed);

    // A run missed by more than 12 hours is skipped, not run late.
    let next = jobs_of(&mut c).await[0].next_run_ms.unwrap();
    env.daemon.job_tick(next + 13 * 3_600_000);
    assert_eq!(runs_of(&env, &job.id).len(), 2);
    assert!(
        jobs_of(&mut c).await[0]
            .last_summary
            .as_deref()
            .is_some_and(|r| r.starts_with("skipped"))
    );
}

#[tokio::test]
async fn script_jobs_run_without_ai_and_record_the_outcome() {
    use wot_protocol::RunStatus;
    let env = start(vec![]).await;
    let mut c = connect(&env).await;
    let bot_dir = env._dir.0.join("bots").join("default");
    c.request(Op::SetSecret {
        bot: BotId("default".into()),
        name: "TOKEN".into(),
        value: wot_protocol::SecretValue("script-secret-123456".into()),
        description: String::new(),
        shared: false,
        autonomous: false,
        hosts: vec![],
    })
    .await
    .unwrap();
    let ok = make_job(
        &mut c,
        "script",
        "backup",
        "0 3 * * *",
        "",
        "echo hello; printf %s \"$TOKEN\" > token.txt; echo \"t=$TOKEN\"",
        &["TOKEN"],
    )
    .await
    .unwrap();
    c.request(Op::RunJob { id: ok.id.clone() }).await.unwrap();
    let run = finished_run(&env, &ok.id, 1).await;
    assert_eq!(run.status, RunStatus::Succeeded);
    assert!(run.report.contains("hello"));
    assert!(run.report.contains("[secret:TOKEN]") && !run.report.contains("script-secret-123456"));
    assert_eq!(
        std::fs::read_to_string(bot_dir.join("token.txt")).unwrap(),
        "script-secret-123456"
    );

    let bad = make_job(
        &mut c,
        "script",
        "broken",
        "0 4 * * *",
        "",
        "echo nope >&2; exit 3",
        &[],
    )
    .await
    .unwrap();
    c.request(Op::RunJob { id: bad.id.clone() }).await.unwrap();
    let run = finished_run(&env, &bad.id, 1).await;
    assert_eq!(run.status, RunStatus::Failed);
    assert!(run.report.contains("exit: 3") && run.report.contains("nope"));
    let j = jobs_of(&mut c)
        .await
        .into_iter()
        .find(|j| j.name == "broken")
        .unwrap();
    assert_eq!(j.last_status, Some(RunStatus::Failed));
    // No LLM was ever called, and no session was created.
    assert!(env.llm.requests().is_empty());
    assert!(
        env.daemon
            .journal()
            .store()
            .list_sessions()
            .unwrap()
            .is_empty()
    );
}

async fn risky_job(judge: &str, then: &str) -> (Env, wot_protocol::RunInfo) {
    // `install` is not in the classifier's workspace-write tier, so the call is
    // Other and the guardian decides (a plain `touch` would now run unasked).
    let env = start(vec![
        call(
            "c1",
            "bash",
            json!({"command": "install /dev/null made-by-job"}),
        ),
        say(judge),
        say(then),
    ])
    .await;
    let mut c = connect(&env).await;
    let job = make_job(
        &mut c,
        "agent",
        "tidy",
        "0 9 * * *",
        "Do the thing",
        "",
        &[],
    )
    .await
    .unwrap();
    c.request(Op::RunJob { id: job.id.clone() }).await.unwrap();
    let run = finished_run(&env, &job.id, 1).await;
    (env, run)
}

#[tokio::test]
async fn an_unattended_sub_agent_never_asks_the_guardian_decides_and_only_an_unsure_one_stops_the_run()
 {
    use wot_protocol::RunStatus;
    let bot_file = |e: &Env| e._dir.0.join("bots").join("default").join("made-by-job");

    let (env, run) = risky_job(
        r#"{"verdict":"allow","reason":"part of the task"}"#,
        "Done.\nSTATUS: success",
    )
    .await;
    assert_eq!(run.status, RunStatus::Succeeded, "{}", run.report);
    assert!(bot_file(&env).exists());
    let events = env
        .daemon
        .journal()
        .store()
        .events_since(&wot_protocol::SessionId(run.session.unwrap()), 0)
        .unwrap();
    assert!(
        !events
            .iter()
            .any(|(_, e)| matches!(e, SessionEvent::ApprovalRequested { .. }))
    );

    let (env, run) = risky_job(
        r#"{"verdict":"deny","reason":"deleting things the task never mentioned"}"#,
        "I was not allowed to.\nSTATUS: failed - blocked by the guardian",
    )
    .await;
    assert_eq!(run.status, RunStatus::Failed);
    assert!(!bot_file(&env).exists());

    let (env, run) = risky_job(
        r#"{"verdict":"ask","reason":"not sure this is wanted"}"#,
        "unused",
    )
    .await;
    assert_eq!(run.status, RunStatus::Blocked);
    assert!(run.report.contains("needs the owner") && run.report.contains("not sure"));
    assert!(!bot_file(&env).exists());
}

#[tokio::test]
async fn a_wot_delegates_to_a_sub_agent_and_gets_the_report_back() {
    use wot_protocol::RunStatus;
    let env = start(vec![
        call(
            "c1",
            "delegate",
            json!({"action": "start", "name": "research", "task": "Find the capital of France"}),
        ),
        say("The capital is Paris.\nSTATUS: success"),
        say("The sub-agent says Paris."),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(
        &mut c,
        &s,
        "what is the capital of France? use a sub-agent",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    let _ = drain(&mut c, ApprovalDecision::Deny).await;
    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    assert!(events.iter().any(|(_, e)| matches!(
        e,
        SessionEvent::ToolCallFinished { ok: true, output, .. } if output.contains("capital is Paris")
    )));
    let runs = env
        .daemon
        .journal()
        .store()
        .list_runs(None, Some("default"), 10)
        .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(
        (runs[0].kind.as_str(), runs[0].status),
        ("delegate", RunStatus::Succeeded)
    );
    // The sub-agent worked in the same workspace and its own session, hidden from the chat list.
    let sub = env
        .daemon
        .journal()
        .store()
        .list_sessions()
        .unwrap()
        .into_iter()
        .find(|x| x.kind.as_deref() == Some("sub"))
        .expect("a sub session");
    assert_eq!(
        std::fs::canonicalize(sub.workspace.unwrap()).unwrap(),
        std::fs::canonicalize(&env.ws).unwrap()
    );
    // The sub-agent was told it is unattended and has no delegate tool.
    let sub_req = &env.llm.requests()[1];
    assert!(format!("{:?}", sub_req.messages).contains("You are a sub-agent of @default"));
    assert!(!sub_req.tools.iter().any(|t| t.name == "delegate"));
}

#[tokio::test]
async fn a_background_command_runs_while_the_wot_talks_and_its_result_arrives_as_a_message() {
    let env = start(vec![
        call(
            "c1",
            "bash",
            json!({"command": "echo finished-in-background", "background": true, "name": "build"}),
        ),
        say("It is running in the background, I will tell you when it is done."),
        say("The build finished."),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "build it", "k1", TurnOptions::default())
        .await
        .unwrap();
    let _ = drain(&mut c, ApprovalDecision::ApproveOnce).await;
    // The result comes back as a message that starts a second turn.
    let mut found = false;
    for _ in 0..100 {
        let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
        let delivered = events.iter().any(|(_, e)| matches!(
            e,
            SessionEvent::UserMessage { text, .. }
                if text.contains("Background task \"build\"") && text.contains("finished-in-background") && text.contains("exited 0")
        ));
        let answered = events.iter().any(|(_, e)| {
            matches!(
                e,
                SessionEvent::AssistantTextDelta { text, .. } if text.contains("The build finished")
            )
        });
        if delivered && answered {
            found = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(found, "the finished task was reported back to the wot");
    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    assert!(events.iter().any(|(_, e)| matches!(
        e,
        SessionEvent::ToolCallFinished { ok: true, output, .. } if output.contains("started background task")
    )));
}

#[tokio::test]
async fn background_tasks_can_be_read_and_killed_and_are_private_to_their_wot() {
    let env = start(vec![
        call(
            "c1",
            "bash",
            json!({"command": "echo started; sleep 60", "background": true}),
        ),
        call("c2", "task", json!({"action": "list"})),
        say("ok"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "go", "k1", TurnOptions::default())
        .await
        .unwrap();
    let _ = drain(&mut c, ApprovalDecision::ApproveOnce).await;
    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    let list = events
        .iter()
        .find_map(|(_, e)| match e {
            SessionEvent::ToolCallFinished { output, .. } if output.contains("— running") => {
                Some(output.clone())
            }
            _ => None,
        })
        .expect("task list shows a running task");
    let id = list
        .split(']')
        .next()
        .unwrap()
        .trim_start_matches('[')
        .to_owned();
    use wot_core::tools::background::Background;
    let bg = wot_daemon::tasks::BgHandle(std::sync::Arc::downgrade(&env.daemon));
    let mut seen = false;
    for _ in 0..50 {
        if bg
            .output("default", &id, 1000)
            .unwrap()
            .1
            .contains("started")
        {
            seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(seen, "output is readable while the task runs");
    assert!(bg.output("other", &id, 1000).is_none(), "tasks are per wot");
    assert!(!bg.kill("other", &id));
    assert!(bg.kill("default", &id));
    for _ in 0..50 {
        if bg.list("default")[0].status == "killed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(bg.list("default")[0].status, "killed");
}

#[tokio::test]
async fn the_wot_chooses_the_sub_agents_model_effort_and_tools() {
    let env = start(vec![
        call(
            "c1",
            "delegate",
            json!({"action": "start", "name": "scout", "task": "look around",
                   "model": "cheap-model", "effort": "low", "tools": ["read_only"]}),
        ),
        say("nothing\nSTATUS: success"),
        call(
            "c2",
            "delegate",
            json!({"action": "start", "name": "bad", "task": "x", "tools": ["rm -rf"]}),
        ),
        say("ok"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "scout", "k1", TurnOptions::default())
        .await
        .unwrap();
    let _ = drain(&mut c, ApprovalDecision::Deny).await;
    let reqs = env.llm.requests();
    let main_tools = reqs[0].tools.len();
    let sub = &reqs[1];
    assert_eq!(sub.model, "cheap-model");
    let mut names: Vec<&str> = sub.tools.iter().map(|t| t.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["memory", "read", "sessions", "skill"]);
    assert!(main_tools > names.len());
    assert_eq!(
        format!("{:?}", sub.reasoning_effort),
        "Some(Low)",
        "effort is passed through"
    );
    // The resolved model/effort are recorded on the run row itself.
    let runs = env
        .daemon
        .journal()
        .store()
        .list_runs(None, Some("default"), 10)
        .unwrap();
    let scout = runs.iter().find(|r| r.name == "scout").expect("scout run");
    assert_eq!(scout.model.as_deref(), Some("cheap-model"));
    assert_eq!(scout.effort.as_deref(), Some("low"));
    // The parent keeps its own model, and an unknown tool name is refused with a tool error.
    assert_ne!(reqs[0].model, "cheap-model");
    send(&mut c, &s, "again", "k2", TurnOptions::default())
        .await
        .unwrap();
    let _ = drain(&mut c, ApprovalDecision::Deny).await;
    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    assert!(events.iter().any(|(_, e)| matches!(
        e,
        SessionEvent::ToolCallFinished { ok: false, output, .. } if output.contains("unknown tool")
    )));
}

#[tokio::test]
async fn list_runs_reports_context_pct_only_for_running_runs_with_usage() {
    let env = start(vec![]).await;
    let mut c = connect(&env).await;
    let store = env.daemon.journal().store();
    let session = store
        .create_session(&BotId("default".into()), None)
        .unwrap();
    store.set_session_kind(&session, "sub").unwrap();
    store
        .create_run(&RunInfo {
            id: "run-ctx".into(),
            bot: "default".into(),
            kind: "delegate".into(),
            job_id: None,
            name: "scout".into(),
            task: "look".into(),
            status: RunStatus::Running,
            report: String::new(),
            session: Some(session.0.clone()),
            parent_session: Some("parent-1".into()),
            started_ms: 1,
            finished_ms: None,
            model: Some("fake-model".into()),
            effort: Some("high".into()),
            context_pct: None,
        })
        .unwrap();

    async fn listed(c: &mut Client) -> RunInfo {
        match c
            .request(Op::ListRuns {
                job: None,
                bot: Some(BotId("default".into())),
                limit: Some(10),
            })
            .await
            .unwrap()
        {
            ServerMessage::Runs { runs, .. } => {
                runs.into_iter().find(|r| r.id == "run-ctx").unwrap()
            }
            other => panic!("expected runs reply, got {other:?}"),
        }
    }

    // No usage reported yet: context_pct stays None (never invented).
    let run = listed(&mut c).await;
    assert_eq!(run.model.as_deref(), Some("fake-model"));
    assert_eq!(run.effort.as_deref(), Some("high"));
    assert_eq!(run.context_pct, None);

    // A Usage event in the sub session: percent of the model's window
    // (unknown model -> the conservative 128k guess).
    store
        .append(
            &session,
            &SessionEvent::Usage {
                turn: TurnId::new(),
                spend: Spend {
                    input_tokens: 50_000,
                    output_tokens: 5,
                    cached_tokens: 0,
                    cost_micro_usd: 0,
                },
            },
            None,
        )
        .unwrap();
    let run = listed(&mut c).await;
    let pct = run.context_pct.expect("context_pct after usage");
    assert!((38.0..40.0).contains(&pct), "50k/128k: {pct}");

    // Finished runs never report a live context percent.
    store
        .finish_run("run-ctx", RunStatus::Succeeded, "done", 2)
        .unwrap();
    let run = listed(&mut c).await;
    assert_eq!(run.status, RunStatus::Succeeded);
    assert_eq!(run.context_pct, None);
    assert_eq!(run.model.as_deref(), Some("fake-model"));
}

#[tokio::test]
async fn a_wot_creates_its_own_job_after_one_approval_and_can_read_back_what_happened() {
    let env = start(vec![
        call(
            "c1",
            "job",
            json!({"action": "create", "name": "too-fast", "kind": "agent", "cron": "*/5 * * * *", "task": "x"}),
        ),
        call(
            "c2",
            "job",
            json!({"action": "create", "name": "cleanup", "kind": "script", "cron": "0 3 * * *", "script": "echo cleaning"}),
        ),
        call("c3", "job", json!({"action": "list"})),
        say("done"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(
        &mut c,
        &s,
        "set up a nightly cleanup",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    let tail = drain(&mut c, ApprovalDecision::ApproveOnce).await;
    // Each creation asked once, and the card for a script shows the script itself.
    assert_eq!(approval_count(&tail), 2);
    let cards: Vec<String> = tail
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::ApprovalRequested { approval } => Some(approval.summary.clone()),
            _ => None,
        })
        .collect();
    assert!(
        cards[1].contains("SCRIPT job")
            && cards[1].contains("echo cleaning")
            && cards[1].contains("no AI")
    );
    eventually("the turn", || env.daemon.running_turns() == 0).await;
    let events = env.daemon.journal().store().events_since(&s, 0).unwrap();
    let finished: Vec<(bool, String)> = events
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::ToolCallFinished { ok, output, .. } => Some((*ok, output.clone())),
            _ => None,
        })
        .collect();
    assert!(
        !finished[0].0 && finished[0].1.contains("minimum"),
        "{finished:?}"
    );
    assert!(finished[1].0, "{finished:?}");
    assert!(finished[2].1.contains("cleanup (script)") && finished[2].1.contains("never run"));
    let list = jobs_of(&mut c).await;
    assert_eq!(list.len(), 1);
    assert_eq!(
        (
            list[0].name.as_str(),
            list[0].kind.as_str(),
            list[0].bot.as_str()
        ),
        ("cleanup", "script", "default")
    );
}

#[tokio::test]
async fn three_layer_system_prompts_apply_to_all_bots_and_sub_agents() {
    let env = start(vec![
        say("ok default"),
        call(
            "c1",
            "delegate",
            json!({"action": "start", "name": "worker", "task": "check the workspace"}),
        ),
        say("Checked.\nSTATUS: success"),
        say("sub-agent done"),
        say("ok ada"),
        say("ok cleared"),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada\nYou handle design reviews.").await;

    // Starts empty by default; built-in prompt is not returned here.
    match c.request(Op::GetGlobalPrompt).await.unwrap() {
        ServerMessage::GlobalPrompt { prompt, .. } => assert_eq!(prompt, ""),
        other => panic!("{other:?}"),
    }

    // Set a user global prompt and verify roundtrip.
    c.request(Op::SetGlobalPrompt {
        prompt: "  Keep answers short and avoid jargon.  ".into(),
    })
    .await
    .unwrap();
    match c.request(Op::GetGlobalPrompt).await.unwrap() {
        ServerMessage::GlobalPrompt { prompt, .. } => {
            assert_eq!(prompt, "Keep answers short and avoid jargon.");
        }
        other => panic!("{other:?}"),
    }

    // Oversized global prompt is rejected.
    let err = c
        .request(Op::SetGlobalPrompt {
            prompt: "x".repeat(wot_core::settings::MAX_GLOBAL_PROMPT_BYTES + 1),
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

    // Default bot gets built-in + user global + its own persona, and so does its sub-agent.
    let s_def = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s_def, None).await;
    send(&mut c, &s_def, "hi", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    send(
        &mut c,
        &s_def,
        "delegate this",
        "k2",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    // Custom bot also gets built-in + user global + its own persona.
    let s_ada = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &s_ada, None).await;
    send(&mut c, &s_ada, "hi ada", "k3", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    // Clearing removes the shared instructions section.
    c.request(Op::SetGlobalPrompt {
        prompt: "   ".into(),
    })
    .await
    .unwrap();
    send(&mut c, &s_ada, "again", "k4", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    let reqs = env.llm.requests();
    let sys = |i: usize| reqs[i].messages[0].content.clone().unwrap();

    // Request 0: default bot
    let def_sys = sys(0);
    let builtin_pos = def_sys.find("dependable teammate").unwrap();
    let global_pos = def_sys
        .find("Keep answers short and avoid jargon.")
        .unwrap();
    let persona_pos = def_sys.find("# You are @default").unwrap();
    assert!(builtin_pos < global_pos && global_pos < persona_pos);
    // Attended prompt carries the approval, web-search-off, delivery and
    // core-note semantics.
    assert!(
        def_sys.contains("\"denied by the user\" or \"blocked by the guardian:"),
        "attended prompt explains approval refusals: {def_sys}"
    );
    assert!(
        def_sys.contains("covers only the pattern shown on its card"),
        "attended prompt explains approve-for-session scope: {def_sys}"
    );
    assert!(
        def_sys.contains("web search is off in the user's settings"),
        "attended prompt explains missing websearch: {def_sys}"
    );
    assert!(
        def_sys.contains(
            "Messages beginning `[Background task`, `[Sub-agent`, `[Coding agent` or `[Phone pairing` are automatic deliveries"
        ),
        "attended prompt explains bracket deliveries: {def_sys}"
    );
    assert!(
        def_sys.contains(
            "Core-note edits apply from your next session — the copy in this prompt is frozen."
        ),
        "attended prompt explains frozen core notes: {def_sys}"
    );

    // Request 2: sub-agent of default bot (after request 1 calls delegate)
    let sub_sys = sys(2);
    assert!(sub_sys.contains("dependable teammate"));
    assert!(sub_sys.contains("Keep answers short and avoid jargon."));
    assert!(sub_sys.contains("# You are a sub-agent of @default"));
    assert!(
        sub_sys.contains("You cannot create wots or add MCP servers; those need a watching user."),
        "sub-agent prompt forbids creating wots / adding MCP servers: {sub_sys}"
    );
    assert!(
        sub_sys.contains("list/load skills (feedback allowed), not change them"),
        "sub-agent prompt allows skill feedback: {sub_sys}"
    );

    // Request 4: ada bot (request 3 was default bot summarizing sub-agent result)
    let ada_sys = sys(4);
    assert!(ada_sys.contains("dependable teammate"));
    assert!(ada_sys.contains("Keep answers short and avoid jargon."));
    assert!(ada_sys.contains("You handle design reviews."));

    // Request 5: cleared global prompt
    let cleared_sys = sys(5);
    assert!(cleared_sys.contains("dependable teammate"));
    assert!(!cleared_sys.contains("Keep answers short and avoid jargon."));
    assert!(!cleared_sys.contains("# Shared instructions"));
}

// ---------------------------------------------------------------- quick chats

async fn start_chat(
    c: &mut Client,
    bot: Option<&str>,
    text: &str,
    options: TurnOptions,
) -> Result<SessionId, ClientError> {
    match c
        .request(Op::StartChat {
            bot: bot.map(|b| BotId(b.into())),
            text: text.into(),
            idempotency_key: TurnId::new().0,
            options,
            attachments: Vec::new(),
        })
        .await?
    {
        ServerMessage::SessionCreated { session, .. } => Ok(session),
        other => panic!("unexpected {other:?}"),
    }
}

async fn list_sessions(c: &mut Client) -> Vec<SessionSummary> {
    match c.request(Op::ListSessions).await.unwrap() {
        ServerMessage::Sessions { sessions, .. } => sessions,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_quick_chat_opens_with_the_default_wot_in_its_own_scratch_directory() {
    let env = start_with(
        vec![say("hello there")],
        Settings {
            default_bot: Some("ops".into()),
            ..Settings::default()
        },
        None,
    )
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ops", "# ops\nYou run operations.").await;

    match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => {
            let defaults: Vec<_> = bots.iter().filter(|b| b.is_default).collect();
            assert_eq!(defaults.len(), 1);
            assert_eq!(defaults[0].id.0, "ops");
        }
        other => panic!("{other:?}"),
    }

    let s = start_chat(
        &mut c,
        None,
        "what is up?\nsecond line",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    // Replaying from 0 sees the whole turn even though it started before we subscribed.
    subscribe(&mut c, &s, Some(0)).await;
    let events = drain(&mut c, ApprovalDecision::ApproveOnce).await;
    assert_eq!(kind(&events[0].1), "user_message");
    assert_eq!(kind(&events.last().unwrap().1), "turn_completed");

    let sessions = list_sessions(&mut c).await;
    assert_eq!(sessions.len(), 1);
    let chat = &sessions[0];
    assert_eq!(chat.id, s);
    assert_eq!(chat.bot.0, "ops");
    assert_eq!(chat.kind.as_deref(), Some("chat"));
    assert_eq!(chat.title.as_deref(), Some("what is up?"));
    let ws = PathBuf::from(chat.workspace.as_deref().unwrap());
    assert!(ws.is_dir(), "the scratch directory exists");
    assert_eq!(ws, env._dir.0.join("chats").join(&s.0));
    // Quick chats are conversations: the first request still carries the wot's own identity.
    let first = &env.llm.requests()[0];
    let system = serde_json::to_string(&first.messages[0]).unwrap();
    assert!(system.contains("You run operations") && system.contains("Quick chat"));
}

#[tokio::test]
async fn an_explicit_wot_overrides_the_default_and_each_chat_is_its_own_session() {
    let env = start(vec![say("one"), say("two")]).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ops", "# ops").await;
    let a = start_chat(&mut c, Some("ops"), "first", TurnOptions::default())
        .await
        .unwrap();
    let b = start_chat(&mut c, None, "second", TurnOptions::default())
        .await
        .unwrap();
    assert_ne!(a, b);
    let sessions = list_sessions(&mut c).await;
    let bot_of = |id: &SessionId| sessions.iter().find(|s| s.id == *id).unwrap().bot.0.clone();
    assert_eq!(bot_of(&a), "ops");
    assert_eq!(
        bot_of(&b),
        "default",
        "falls back to the built-in default wot"
    );
    assert!(sessions.iter().all(|s| s.kind.as_deref() == Some("chat")));
}

#[tokio::test]
async fn a_bad_first_message_leaves_no_chat_behind() {
    let env = start(vec![]).await;
    let mut c = connect(&env).await;
    let code = |e: ClientError| match e {
        ClientError::Server { code, .. } => code,
        other => panic!("{other:?}"),
    };
    let e = start_chat(&mut c, None, "   ", TurnOptions::default())
        .await
        .unwrap_err();
    assert_eq!(code(e), ErrorCode::BadRequest);
    let e = start_chat(&mut c, Some("nobody"), "hi", TurnOptions::default())
        .await
        .unwrap_err();
    assert_eq!(code(e), ErrorCode::NotFound);
    // Too large: created, then removed again together with its scratch directory.
    let big = "x".repeat(300 * 1024);
    let e = start_chat(&mut c, None, &big, TurnOptions::default())
        .await
        .unwrap_err();
    assert_eq!(code(e), ErrorCode::BadRequest);
    assert!(list_sessions(&mut c).await.is_empty());
    let chats = env._dir.0.join("chats");
    assert!(!chats.exists() || std::fs::read_dir(chats).unwrap().next().is_none());
}

#[tokio::test]
async fn a_chat_can_work_outside_its_directory_but_auto_mode_still_asks_there() {
    let outside = std::env::temp_dir().join(format!("wot-out-{}", TurnId::new().0));
    let env = start(vec![
        call("c1", "write", json!({"path": "inside.txt", "content": "a"})),
        call(
            "c2",
            "write",
            json!({"path": outside.to_string_lossy(), "content": "b"}),
        ),
        // Auto mode: the outside-workspace write (Other) is guardian-reviewed
        // first; an unsure guardian falls back to the approval card.
        say(r#"{"verdict":"ask","reason":"not covered by the instructions"}"#),
        say("done"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = start_chat(
        &mut c,
        None,
        "write two files",
        TurnOptions {
            mode: Some(ApprovalMode::Auto),
            ..TurnOptions::default()
        },
    )
    .await
    .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    let events = drain(&mut c, ApprovalDecision::ApproveOnce).await;
    // The write inside the scratch directory ran freely; the one elsewhere asked first.
    assert_eq!(approval_count(&events), 1);
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "b");
    let _ = std::fs::remove_file(&outside);
    assert_eq!(
        std::fs::read_to_string(env._dir.0.join("chats").join(&s.0).join("inside.txt")).unwrap(),
        "a"
    );
}

#[tokio::test]
async fn an_ordinary_session_stays_confined_to_its_workspace() {
    let outside = std::env::temp_dir().join(format!("wot-out-{}", TurnId::new().0));
    let env = start(vec![
        call(
            "c1",
            "write",
            json!({"path": outside.to_string_lossy(), "content": "x"}),
        ),
        say("done"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "go", "k", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    assert!(
        !outside.exists(),
        "an ordinary session cannot write outside its workspace"
    );
}

#[tokio::test]
async fn only_idle_chats_can_be_deleted() {
    let env = start(vec![say("ok")]).await;
    let mut c = connect(&env).await;
    let ordinary = new_session(&mut c, &env.ws).await;
    let e = c
        .request(Op::DeleteChat {
            session: ordinary.clone(),
        })
        .await
        .unwrap_err();
    assert!(matches!(
        e,
        ClientError::Server {
            code: ErrorCode::BadRequest,
            ..
        }
    ));

    let s = start_chat(&mut c, None, "hi", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    let dir = env._dir.0.join("chats").join(&s.0);
    assert!(dir.is_dir());
    c.request(Op::DeleteChat { session: s.clone() })
        .await
        .unwrap();
    assert!(!dir.exists());
    let left: Vec<_> = list_sessions(&mut c)
        .await
        .into_iter()
        .map(|x| x.id)
        .collect();
    assert_eq!(left, [ordinary]);
}

#[tokio::test]
async fn the_default_wot_can_be_chosen_and_cleared() {
    let env = start(vec![]).await;
    let store = wot_core::settings::SettingsStore::at(env._dir.0.join("cfg"));
    env.daemon
        .set_settings_store(wot_core::settings::SettingsStore::at(
            env._dir.0.join("cfg"),
        ));
    let mut c = connect(&env).await;
    create_bot(&mut c, "ops", "# ops").await;

    let e = c
        .request(Op::SetDefaultBot {
            bot: Some(BotId("ghost".into())),
        })
        .await
        .unwrap_err();
    assert!(matches!(
        e,
        ClientError::Server {
            code: ErrorCode::NotFound,
            ..
        }
    ));
    c.request(Op::SetDefaultBot {
        bot: Some(BotId("ops".into())),
    })
    .await
    .unwrap();
    assert_eq!(store.load().unwrap().default_bot.as_deref(), Some("ops"));
    c.request(Op::SetDefaultBot { bot: None }).await.unwrap();
    assert_eq!(store.load().unwrap().default_bot, None);
}

// ---- MCP ----

fn fake_mcp_spec() -> McpServerSpec {
    McpServerSpec {
        command: Some("python3".into()),
        args: vec![format!(
            "{}/../core/tests/fake_mcp.py",
            env!("CARGO_MANIFEST_DIR")
        )],
        ..McpServerSpec::default()
    }
}

fn have_python() -> bool {
    std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_ok()
}

async fn mcp(c: &mut Client, op: Op) -> Result<Vec<McpServerInfo>, ClientError> {
    match c.request(op).await? {
        ServerMessage::Mcp { servers, .. } => Ok(servers),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn mcp_ops_apply_at_once_globally_and_per_wot() {
    if !have_python() {
        return;
    }
    let env = start(vec![]).await;
    let mut c = connect(&env).await;
    let default = BotId("default".into());
    create_bot(&mut c, "bob", "x").await;
    let bob = BotId("bob".into());

    let s = mcp(
        &mut c,
        Op::SetMcp {
            bot: default.clone(),
            scope: McpScope::Global,
            name: "fake".into(),
            spec: fake_mcp_spec(),
        },
    )
    .await
    .unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!((s[0].status.as_str(), s[0].tools.len()), ("connected", 4));
    assert_eq!(s[0].scope, McpScope::Global);

    // another wot has it too, without any setup of its own
    let s = mcp(&mut c, Op::ListMcp { bot: bob.clone() }).await.unwrap();
    assert_eq!((s[0].status.as_str(), s[0].tools.len()), ("connected", 4));

    // bob opts out; default keeps it
    let s = mcp(
        &mut c,
        Op::SetMcpEnabled {
            bot: bob.clone(),
            scope: McpScope::Wot,
            name: "fake".into(),
            enabled: false,
        },
    )
    .await
    .unwrap();
    assert!(
        s.iter()
            .all(|x| x.status == "off" || x.scope == McpScope::Wot)
    );
    assert_eq!(
        s.iter()
            .find(|x| x.scope == McpScope::Global)
            .unwrap()
            .status,
        "off"
    );
    let s = mcp(
        &mut c,
        Op::ListMcp {
            bot: default.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(s[0].status, "connected");

    // a pasted credential is refused, and nothing is written
    let mut leaky = fake_mcp_spec();
    leaky.env.insert(
        "T".into(),
        "ghp_abcdefghijklmnopqrstuvwxyz0123456789".into(),
    );
    let err = c
        .request(Op::SetMcp {
            bot: default.clone(),
            scope: McpScope::Wot,
            name: "leaky".into(),
            spec: leaky,
        })
        .await
        .expect_err("must be refused");
    assert!(err.to_string().contains("credential"), "{err}");
    assert_eq!(
        mcp(
            &mut c,
            Op::ListMcp {
                bot: default.clone()
            }
        )
        .await
        .unwrap()
        .len(),
        1
    );

    let s = mcp(
        &mut c,
        Op::RemoveMcp {
            bot: default.clone(),
            scope: McpScope::Global,
            name: "fake".into(),
        },
    )
    .await
    .unwrap();
    assert!(s.is_empty());
}

#[tokio::test]
async fn a_wot_adds_an_mcp_server_from_chat_and_uses_it_without_a_restart() {
    if !have_python() {
        return;
    }
    let spec = fake_mcp_spec();
    let env = start(vec![
        call(
            "a",
            "mcp",
            json!({"action": "add", "name": "fake", "scope": "global",
                   "command": spec.command, "args": spec.args}),
        ),
        call(
            "b",
            "mcp__fake__echo",
            json!({"text": "from the new server"}),
        ),
        say("all set"),
    ])
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(
        &mut c,
        &s,
        "please add this mcp server",
        "k",
        TurnOptions::default(),
    )
    .await
    .unwrap();

    // The add shows one card that says exactly what will run and that it is global.
    let mut cards = Vec::new();
    let mut events = Vec::new();
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(20), c.recv())
            .await
            .expect("timed out")
            .unwrap();
        if let ServerMessage::Delta { event, .. } = msg {
            if let SessionEvent::ApprovalRequested { approval } = &event {
                cards.push(approval.summary.clone());
                c.send(Op::Approve {
                    approval: approval.id.clone(),
                    decision: ApprovalDecision::ApproveOnce,
                })
                .await
                .unwrap();
            }
            let done = is_terminal(&event);
            events.push(event);
            if done {
                break;
            }
        }
    }
    assert!(
        cards[0].contains("GLOBAL") && cards[0].contains("python3"),
        "{}",
        cards[0]
    );
    assert!(
        cards[1].contains("fake") && cards[1].contains("echo"),
        "{}",
        cards[1]
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::McpToolsChanged { added, .. } if added.len() == 4))
    );
    let results: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ToolCallFinished {
                ok: true, output, ..
            } => Some(output.clone()),
            _ => None,
        })
        .collect();
    assert!(results[0].contains("Added MCP server fake"), "{results:?}");
    assert!(results[1].contains("from the new server"), "{results:?}");
    // the model got the new tools on the very next request, in the same turn
    let reqs = env.llm.requests();
    assert!(!reqs[0].tools.iter().any(|t| t.name == "mcp__fake__echo"));
    assert!(reqs[1].tools.iter().any(|t| t.name == "mcp__fake__echo"));
    // and the CLI/UI sees it as a global server
    let mut c2 = connect(&env).await;
    let list = mcp(
        &mut c2,
        Op::ListMcp {
            bot: BotId("default".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        (list[0].scope, list[0].status.as_str()),
        (McpScope::Global, "connected")
    );
}

#[tokio::test]
async fn workspace_cascade_and_undo_edit_messages_work() {
    let env = start(vec![say("a1"), say("a2"), say("a3")]).await;
    std::fs::create_dir_all(env.ws.join(".git")).unwrap();
    let sub = env.ws.join("packages/app");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(env.ws.join("AGENTS.md"), "root rule: keep it brief").unwrap();
    std::fs::write(
        env.ws.join("packages/AGENTS.override.md"),
        "override rule: use Rust",
    )
    .unwrap();

    let mut c = connect(&env).await;
    let s = new_session(&mut c, &sub).await;
    subscribe(&mut c, &s, None).await;

    send(&mut c, &s, "first prompt", "k1", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    send(&mut c, &s, "mistake prompt", "k2", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    // Check cascaded AGENTS.md / AGENTS.override.md reached the system prompt.
    let reqs = env.llm.requests();
    let sys = reqs[0].messages[0].content.as_deref().unwrap();
    assert!(sys.contains("root rule: keep it brief"), "{sys}");
    assert!(sys.contains("override rule: use Rust"), "{sys}");

    // Undo the last turn (`turn: None`).
    c.request(Op::Undo {
        session: s.clone(),
        turn: None,
    })
    .await
    .unwrap();
    let (snap, _) = env.daemon.journal().store().snapshot(&s).unwrap();
    assert_eq!(
        snap.messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["first prompt", "a1"]
    );

    // Edit the first user message (rewinds all the way back and runs the edited prompt).
    let first_turn = snap.messages[0].turn.clone();
    c.request(Op::EditMessage {
        session: s.clone(),
        turn: first_turn,
        text: "edited first prompt".into(),
        idempotency_key: "k3".into(),
        options: TurnOptions::default(),
    })
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;

    let (snap2, _) = env.daemon.journal().store().snapshot(&s).unwrap();
    assert_eq!(
        snap2
            .messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["edited first prompt", "a3"]
    );
    // The 3rd LLM request must only contain the system prompt + edited message.
    let reqs = env.llm.requests();
    let req3_msgs: Vec<_> = reqs[2]
        .messages
        .iter()
        .filter_map(|m| m.content.as_deref())
        .collect();
    assert_eq!(req3_msgs.len(), 2);
    assert_eq!(req3_msgs[1], "edited first prompt");
}

#[tokio::test]
async fn wipe_all_data_deletes_everything_and_the_daemon_stays_responsive() {
    let env = start(vec![
        say("hello from ada"), // quick-chat turn
        call(
            "c1",
            "memory",
            json!({"action":"remember","text":"default remembers the launch"}),
        ),
        say("noted"), // default memory turn
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    create_bot(&mut c, "bob", "# bob").await;
    let _ada_ses = session_for(&mut c, "ada", &env.ws).await;

    // A quick chat (own scratch dir under the data dir).
    let chat_id = match c
        .request(Op::StartChat {
            bot: Some(BotId("ada".into())),
            text: "hi ada".into(),
            idempotency_key: "chat1".into(),
            options: TurnOptions::default(),
            attachments: Vec::new(),
        })
        .await
        .unwrap()
    {
        ServerMessage::SessionCreated { session, .. } => session,
        other => panic!("{other:?}"),
    };
    // Replay from 0: the turn started before we subscribed.
    subscribe(&mut c, &chat_id, Some(0)).await;
    drain(&mut c, ApprovalDecision::Deny).await;
    let scratch = env._dir.0.join("chats").join(&chat_id.0);
    assert!(scratch.is_dir(), "chat scratch dir seeded");

    // A durable memory for the default wot.
    let def_ses = session_for(&mut c, "default", &env.ws).await;
    subscribe(&mut c, &def_ses, None).await;
    send(
        &mut c,
        &def_ses,
        "remember this",
        "k1",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    let (_, facts, _, _) = memory_of(&mut c, "default", None).await;
    assert_eq!(facts.len(), 1, "memory seeded");

    // A shared core note, a vault secret, a job with a finished run, a
    // per-wot MCP config file and a background-task log.
    c.request(Op::SetMemoryBlock {
        bot: BotId("ada".into()),
        block: "user".into(),
        text: "- shared user note".into(),
    })
    .await
    .unwrap();
    assert!(
        env._dir.0.join("shared").join("USER.md").exists(),
        "shared note seeded"
    );
    c.request(Op::SetSecret {
        bot: BotId("ada".into()),
        name: "GH_TOKEN".into(),
        value: SecretValue("ghp_supersecretvalue".into()),
        description: "test".into(),
        shared: false,
        autonomous: false,
        hosts: vec![],
    })
    .await
    .unwrap();
    let jobs = match c
        .request(Op::CreateJob {
            bot: BotId("ada".into()),
            name: "echoer".into(),
            kind: "script".into(),
            cron: "0 9 * * *".into(),
            task: "".into(),
            script: "echo hello-from-job".into(),
            secrets: vec![],
        })
        .await
        .unwrap()
    {
        ServerMessage::Jobs { jobs, .. } => jobs,
        other => panic!("{other:?}"),
    };
    assert_eq!(jobs.len(), 1);
    c.request(Op::RunJob {
        id: jobs[0].id.clone(),
    })
    .await
    .unwrap();
    eventually("the job run is recorded", || {
        env.daemon
            .journal()
            .store()
            .list_runs(None, None, 10)
            .map(|r| !r.is_empty())
            .unwrap_or(false)
    })
    .await;
    let mcp_file = env._dir.0.join("mcp").join("ada.json");
    std::fs::create_dir_all(mcp_file.parent().unwrap()).unwrap();
    std::fs::write(&mcp_file, "{}").unwrap();
    let task_log = env._dir.0.join("tasks").join("bg-seeded.log");
    std::fs::create_dir_all(task_log.parent().unwrap()).unwrap();
    std::fs::write(&task_log, "output").unwrap();

    // The wipe itself.
    match c.request(Op::WipeAllData).await.unwrap() {
        ServerMessage::Ack { .. } => {}
        other => panic!("{other:?}"),
    }

    // Only the built-in default wot remains, fresh as on first run.
    match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => {
            assert_eq!(bots.len(), 1, "{bots:?}");
            assert_eq!(bots[0].id.0, "default");
            assert!(
                bots[0].agents_md.contains("dependable"),
                "default persona recreated: {}",
                bots[0].agents_md
            );
        }
        other => panic!("{other:?}"),
    }
    match c.request(Op::ListSessions).await.unwrap() {
        ServerMessage::Sessions { sessions, .. } => assert!(sessions.is_empty(), "{sessions:?}"),
        other => panic!("{other:?}"),
    }
    match c.request(Op::ListJobs { bot: None }).await.unwrap() {
        ServerMessage::Jobs { jobs, .. } => assert!(jobs.is_empty(), "{jobs:?}"),
        other => panic!("{other:?}"),
    }
    match c
        .request(Op::ListRuns {
            job: None,
            bot: None,
            limit: None,
        })
        .await
        .unwrap()
    {
        ServerMessage::Runs { runs, .. } => assert!(runs.is_empty(), "{runs:?}"),
        other => panic!("{other:?}"),
    }
    match c
        .request(Op::ListSecrets {
            bot: BotId("default".into()),
        })
        .await
        .unwrap()
    {
        ServerMessage::Secrets { secrets, .. } => assert!(secrets.is_empty(), "{secrets:?}"),
        other => panic!("{other:?}"),
    }
    let (_, facts, _, _) = memory_of(&mut c, "default", None).await;
    assert!(facts.is_empty(), "memories erased");

    // On disk: bot trees, chat scratch, shared notes, task logs and the
    // per-wot MCP config are gone; the secret name is out of the vault.
    assert!(!env._dir.0.join("bots").join("ada").exists());
    assert!(!env._dir.0.join("bots").join("bob").exists());
    assert!(
        env._dir
            .0
            .join("bots")
            .join("default")
            .join("AGENTS.md")
            .exists()
    );
    assert!(!scratch.exists(), "chat scratch dir deleted");
    assert_eq!(
        std::fs::read_dir(env._dir.0.join("shared"))
            .map(|r| r.count())
            .unwrap_or(0),
        0,
        "shared dir emptied"
    );
    assert!(!task_log.exists());
    assert!(!mcp_file.exists());
    let vault_json =
        std::fs::read_to_string(env._dir.0.join("vault").join("vault.json")).unwrap_or_default();
    assert!(!vault_json.contains("GH_TOKEN"), "vault entries erased");

    // The daemon is still responsive and functional afterwards.
    let _fresh = session_for(&mut c, "default", &env.ws).await;
    match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => assert_eq!(bots.len(), 1),
        other => panic!("{other:?}"),
    }
    // A second wipe is a clean no-op (retry semantics).
    match c.request(Op::WipeAllData).await.unwrap() {
        ServerMessage::Ack { .. } => {}
        other => panic!("{other:?}"),
    }
    match c.request(Op::ListSessions).await.unwrap() {
        ServerMessage::Sessions { sessions, .. } => assert!(sessions.is_empty()),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn wipe_all_data_sends_the_install_back_to_onboarding() {
    let env = start(vec![]).await;
    let cfg = env._dir.0.join("cfg");
    let store = wot_core::settings::SettingsStore::at(&cfg);
    env.daemon
        .set_settings_store(wot_core::settings::SettingsStore::at(&cfg));
    store.set_onboarded(true).unwrap();
    store.set_default_model("keep-me").unwrap();
    let mut c = connect(&env).await;
    match c.request(Op::WipeAllData).await.unwrap() {
        ServerMessage::Ack { .. } => {}
        other => panic!("{other:?}"),
    }
    let s = store.load().unwrap();
    assert_eq!(s.onboarded, Some(false), "wipe re-arms onboarding");
    assert_eq!(
        s.default_model.as_deref(),
        Some("keep-me"),
        "other settings kept"
    );
    // Even with a stored key and user wots, the explicit flag wins.
    assert!(s.needs_onboarding(true, true));
}

#[tokio::test]
async fn delete_bot_removes_a_wot_and_its_data_but_not_the_default() {
    let env = start(vec![say("hi")]).await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "ada", "# ada").await;
    let s = session_for(&mut c, "ada", &env.ws).await;
    let ada_dir = env._dir.0.join("bots/ada");
    assert!(ada_dir.is_dir());

    let refuse = |e: ClientError, code: ErrorCode| {
        assert!(
            matches!(&e, ClientError::Server { code: c, .. } if *c == code),
            "{e:?}"
        );
    };
    let e = c
        .request(Op::DeleteBot {
            bot: BotId("default".into()),
        })
        .await
        .unwrap_err();
    refuse(e, ErrorCode::BadRequest);
    let e = c
        .request(Op::DeleteBot {
            bot: BotId("nobody".into()),
        })
        .await
        .unwrap_err();
    refuse(e, ErrorCode::NotFound);

    c.request(Op::DeleteBot {
        bot: BotId("ada".into()),
    })
    .await
    .unwrap();
    assert!(!ada_dir.exists());
    let left: Vec<_> = list_sessions(&mut c)
        .await
        .into_iter()
        .map(|x| x.id)
        .collect();
    assert!(!left.contains(&s), "ada's sessions are gone");
    match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => {
            assert!(bots.iter().all(|b| b.id.0 != "ada"), "{bots:?}");
            assert!(bots.iter().any(|b| b.id.0 == "default"));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn deleted_default_bot_stays_deleted_across_daemon_restart() {
    let dir = Dir::new();
    let bots_root = dir.0.join("bots");
    let make_daemon = |bots_root: PathBuf| {
        let llm = ScriptedLlm::new(vec![]);
        Daemon::new(
            Arc::new(Journal::new(Store::open_in_memory().unwrap())),
            Arc::new(FixedProvider(llm)),
            || Settings {
                default_bot: Some("ada".into()),
                ..Settings::default()
            },
            bots_root,
            Arc::new(wot_core::memory::MemoryStore::open_in_memory().unwrap()),
        )
    };

    let d1 = make_daemon(bots_root.clone());
    d1.handle(Op::CreateBot {
        name: "ada".into(),
        agents_md: "# ada".into(),
    })
    .unwrap();
    d1.handle(Op::DeleteBot {
        bot: BotId("default".into()),
    })
    .unwrap();
    assert!(!bots_root.join("default").exists());
    drop(d1);

    let d2 = make_daemon(bots_root.clone());
    let wot_daemon::daemon::Reply::Bots(bots) = d2.handle(Op::ListBots).unwrap() else {
        panic!("expected Bots");
    };
    let names: Vec<_> = bots.iter().map(|b| b.id.0.as_str()).collect();
    assert_eq!(names, ["ada"]);
    assert!(!bots_root.join("default").exists());
}

#[tokio::test]
async fn only_the_default_wot_gets_delete_and_it_always_asks_even_in_yolo() {
    let env = start(vec![
        call("c1", "wots", json!({"action": "delete", "name": "nova"})),
        call("c2", "wots", json!({"action": "delete", "name": "default"})),
        say("done"),
        say("nova's turn"),
    ])
    .await;
    let mut c = connect(&env).await;
    create_bot(&mut c, "nova", "# nova").await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    let opts = TurnOptions {
        mode: Some(ApprovalMode::Yolo),
        ..Default::default()
    };
    send(&mut c, &s, "delete nova", "k1", opts).await.unwrap();
    let events = drain(&mut c, ApprovalDecision::ApproveOnce).await;
    let cards: Vec<_> = events
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::ApprovalRequested { approval } => Some(approval.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        cards.len(),
        2,
        "yolo still asks for every delete: {events:?}"
    );
    assert!(cards[0].summary.contains("@nova"), "{}", cards[0].summary);
    assert!(!cards[0].session_approvable);
    assert!(!env._dir.0.join("bots/nova").exists(), "nova deleted");
    let results: Vec<_> = events
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::ToolCallFinished { ok, output, .. } => Some((*ok, output.clone())),
            _ => None,
        })
        .collect();
    assert!(results[0].0, "{results:?}");
    assert!(
        !results[1].0 && results[1].1.contains("default wot cannot be deleted"),
        "{results:?}"
    );
    assert!(
        env.llm.requests()[0]
            .tools
            .iter()
            .any(|t| t.name == "wots" && t.parameters.to_string().contains("\"delete\"")),
        "default wot is offered delete"
    );

    // A non-default wot is not offered the action.
    create_bot(&mut c, "ada", "# ada").await;
    let a = session_for(&mut c, "ada", &env.ws).await;
    subscribe(&mut c, &a, None).await;
    send(&mut c, &a, "hi", "k2", TurnOptions::default())
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::Deny).await;
    let reqs = env.llm.requests();
    let last = reqs.last().unwrap();
    assert!(
        !last
            .tools
            .iter()
            .any(|t| t.name == "wots" && t.parameters.to_string().contains("\"delete\"")),
        "non-default wot must not get delete"
    );
}

#[tokio::test]
async fn onboarding_sequence_checks_key_configures_default_wot_and_resets_on_wipe() {
    let (env, store) = start_with_store(vec![say("ready to help")]).await;
    let mut c = connect(&env).await;

    // Step 1: malformed API key is rejected before hitting any external host.
    match c
        .request(Op::CheckApiKey { key: "bad".into() })
        .await
        .unwrap()
    {
        ServerMessage::ApiKeyCheck {
            ok,
            status,
            message,
            models,
            ..
        } => {
            assert!(!ok);
            assert_eq!(status, "invalid");
            assert!(!message.is_empty());
            assert!(models.is_empty());
        }
        other => panic!("unexpected {other:?}"),
    }

    // Step 2: create the onboarding wot and make it the default.
    create_bot(&mut c, "scout", "# scout\nYou help with onboarding.").await;
    c.request(Op::SetDefaultBot {
        bot: Some(BotId("scout".into())),
    })
    .await
    .unwrap();
    match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => {
            let defaults: Vec<_> = bots
                .iter()
                .filter(|b| b.is_default)
                .map(|b| b.id.0.as_str())
                .collect();
            assert_eq!(defaults, vec!["scout"]);
        }
        other => panic!("unexpected {other:?}"),
    }

    // Step 3: save preferences (`global_prompt` + `onboarded: true`) and open quick chat.
    c.request(Op::SetGlobalPrompt {
        prompt: "Keep answers crisp.".into(),
    })
    .await
    .unwrap();
    store.set_onboarded(true).unwrap();
    assert!(!store.load().unwrap().needs_onboarding(false, true));

    let s = start_chat(&mut c, None, "hello scout", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    let events = drain(&mut c, ApprovalDecision::Deny).await;
    assert_eq!(kind(&events.last().unwrap().1), "turn_completed");

    let sessions = list_sessions(&mut c).await;
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].bot.0, "scout");
    assert_eq!(sessions[0].kind.as_deref(), Some("chat"));

    let system = serde_json::to_string(&env.llm.requests()[0].messages[0]).unwrap();
    assert!(system.contains("You help with onboarding."));
    assert!(system.contains("Keep answers crisp."));

    // Wipe re-arms onboarding and restores the built-in default wot.
    match c.request(Op::WipeAllData).await.unwrap() {
        ServerMessage::Ack { .. } => {}
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(store.load().unwrap().onboarded, Some(false));
    assert!(store.load().unwrap().needs_onboarding(true, false));
    match c.request(Op::ListBots).await.unwrap() {
        ServerMessage::Bots { bots, .. } => {
            assert_eq!(bots.len(), 1);
            assert_eq!(bots[0].id.0, "default");
            assert!(bots[0].is_default);
        }
        other => panic!("unexpected {other:?}"),
    }
}

// ---------------------------------------------------------------- attachments

const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R', 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0,
];

fn vision_on() -> Settings {
    Settings {
        compaction: Some(wot_core::settings::CompactionSettings {
            vision: Some(true),
            ..Default::default()
        }),
        ..Settings::default()
    }
}

fn source(env: &Env, name: &str, bytes: &[u8]) -> PathBuf {
    let dir = env._dir.0.join("src");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

fn inputs(paths: &[&PathBuf]) -> Vec<AttachmentInput> {
    paths
        .iter()
        .map(|p| AttachmentInput {
            path: p.to_string_lossy().into(),
        })
        .collect()
}

async fn send_files(
    c: &mut Client,
    s: &SessionId,
    text: &str,
    key: &str,
    files: Vec<AttachmentInput>,
) -> Result<ServerMessage, ClientError> {
    c.request(Op::SendMessage {
        session: s.clone(),
        text: text.into(),
        idempotency_key: key.into(),
        options: TurnOptions::default(),
        attachments: files,
    })
    .await
}

fn copies(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir.join("attachments"))
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn user_attachments(env: &Env, s: &SessionId) -> Vec<Attachment> {
    let (snap, _) = env.daemon.journal().store().snapshot(s).unwrap();
    snap.messages
        .into_iter()
        .filter(|m| m.role == Role::User)
        .flat_map(|m| m.attachments)
        .collect()
}

#[tokio::test]
async fn an_attachment_is_copied_logged_and_reaches_the_model_as_media_and_a_note() {
    let env = start_with(vec![say("nice picture")], vision_on(), None).await;
    let shot = source(&env, "shot.png", PNG);
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send_files(&mut c, &s, "what is this?", "k1", inputs(&[&shot]))
        .await
        .unwrap();
    let events = drain(&mut c, ApprovalDecision::ApproveOnce).await;
    assert_eq!(kind(&events.last().unwrap().1), "turn_completed");

    assert_eq!(copies(&env.ws), ["shot.png"]);
    assert_eq!(
        std::fs::read(env.ws.join("attachments/shot.png")).unwrap(),
        PNG
    );
    let atts = user_attachments(&env, &s);
    assert_eq!(atts.len(), 1);
    assert_eq!(atts[0].name, "shot.png");
    assert_eq!(atts[0].mime, "image/png");
    assert_eq!(atts[0].size, PNG.len() as u64);
    assert!(atts[0].path.ends_with("attachments/shot.png"));

    // The log holds metadata only, never the bytes.
    let log =
        serde_json::to_string(&env.daemon.journal().store().events_since(&s, 0).unwrap()).unwrap();
    assert!(!log.contains("iVBOR"), "no base64 in the log");

    let req = env.llm.requests().remove(0);
    let last = serde_json::to_string(req.messages.last().unwrap()).unwrap();
    assert!(
        last.contains("what is this?") && last.contains("shot.png"),
        "{last}"
    );
    assert!(last.contains("image_url") && last.contains("data:image/png;base64,"));
}

#[tokio::test]
async fn vision_off_keeps_the_path_note_and_drops_the_image() {
    let off = Settings {
        compaction: Some(wot_core::settings::CompactionSettings {
            vision: Some(false),
            ..Default::default()
        }),
        ..Settings::default()
    };
    let env = start_with(vec![say("ok")], off, None).await;
    let shot = source(&env, "shot.png", PNG);
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send_files(&mut c, &s, "", "k1", inputs(&[&shot]))
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    let last = serde_json::to_string(env.llm.requests()[0].messages.last().unwrap()).unwrap();
    assert!(!last.contains("image_url"), "{last}");
    assert!(last.contains("shot.png") && last.contains("attachments/shot.png"));
}

#[tokio::test]
async fn bad_attachments_are_refused_with_nothing_left_behind() {
    let env = start(vec![]).await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    let good = source(&env, "a.txt", b"hi");
    let dir = env._dir.0.join("src");
    let vault = env._dir.0.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let secret = vault.join("vault.key");
    std::fs::write(&secret, b"k").unwrap();
    let many: Vec<PathBuf> = (0..11).map(|_| good.clone()).collect();
    let cases: Vec<(&str, Vec<AttachmentInput>)> = vec![
        (
            "relative",
            vec![AttachmentInput {
                path: "a.txt".into(),
            }],
        ),
        (
            "missing",
            vec![AttachmentInput {
                path: dir.join("nope").to_string_lossy().into(),
            }],
        ),
        ("directory", inputs(&[&dir])),
        ("vault", inputs(&[&secret])),
        ("too many", inputs(&many.iter().collect::<Vec<_>>())),
        (
            "one bad among good",
            vec![
                inputs(&[&good]).remove(0),
                AttachmentInput {
                    path: dir.join("nope").to_string_lossy().into(),
                },
            ],
        ),
    ];
    for (what, files) in cases {
        let r = send_files(&mut c, &s, "x", &format!("k-{what}"), files).await;
        assert!(r.is_err(), "{what} must be refused: {r:?}");
        assert!(copies(&env.ws).is_empty(), "{what} left copies");
    }
    assert!(user_attachments(&env, &s).is_empty());
    assert!(texts(&env, &s).is_empty(), "nothing was logged");

    // A refused StartChat leaves no chat behind.
    let r = c
        .request(Op::StartChat {
            bot: None,
            text: "x".into(),
            idempotency_key: "kc".into(),
            options: TurnOptions::default(),
            attachments: vec![AttachmentInput { path: "rel".into() }],
        })
        .await;
    assert!(r.is_err());
    let chats: Vec<_> = list_sessions(&mut c)
        .await
        .into_iter()
        .filter(|s| s.kind.as_deref() == Some("chat"))
        .collect();
    assert!(chats.is_empty(), "no empty chat: {chats:?}");
    let chats_dir = env._dir.0.join("chats");
    assert!(
        std::fs::read_dir(&chats_dir)
            .map(|d| d.count())
            .unwrap_or(0)
            == 0,
        "no stray directory"
    );
}

#[tokio::test]
async fn same_names_get_suffixes_and_a_retry_does_not_duplicate() {
    let env = start(vec![say("one"), say("two")]).await;
    let a = source(&env, "a.txt", b"first");
    let other = env._dir.0.join("src2");
    std::fs::create_dir_all(&other).unwrap();
    let a2 = other.join("a.txt");
    std::fs::write(&a2, b"second").unwrap();
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send_files(&mut c, &s, "x", "k1", inputs(&[&a, &a2]))
        .await
        .unwrap();
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    assert_eq!(copies(&env.ws), ["a-1.txt", "a.txt"]);

    // Same key again: one message, no stray copies.
    send_files(&mut c, &s, "x", "k1", inputs(&[&a, &a2]))
        .await
        .unwrap();
    assert_eq!(copies(&env.ws), ["a-1.txt", "a.txt"]);
    assert_eq!(
        texts(&env, &s)
            .iter()
            .filter(|(r, _)| *r == Role::User)
            .count(),
        1
    );
}

#[tokio::test]
async fn queued_attachments_survive_until_they_run_and_removal_deletes_them() {
    let env = start(vec![
        call("c1", "bash", json!({"command": "touch hi"})),
        say("first done"),
        say("second done"),
    ])
    .await;
    let a = source(&env, "keep.txt", b"keep");
    let b = source(&env, "drop.txt", b"drop");
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(&mut c, &s, "one", "k1", TurnOptions::default())
        .await
        .unwrap();
    let approval = wait_for_approval(&mut c).await;
    send_files(&mut c, &s, "two", "k2", inputs(&[&a]))
        .await
        .unwrap();
    send_files(&mut c, &s, "three", "k3", inputs(&[&b]))
        .await
        .unwrap();
    let (snap, _) = env.daemon.journal().store().snapshot(&s).unwrap();
    assert_eq!(snap.queue.len(), 2);
    assert_eq!(snap.queue[0].attachments[0].name, "keep.txt");
    assert_eq!(copies(&env.ws), ["drop.txt", "keep.txt"]);

    c.request(Op::RemoveQueued {
        session: s.clone(),
        id: "k3".into(),
    })
    .await
    .unwrap();
    eventually("removal to delete its copies", || {
        copies(&env.ws) == ["keep.txt"]
    })
    .await;

    c.request(Op::Approve {
        approval,
        decision: ApprovalDecision::ApproveOnce,
    })
    .await
    .unwrap();
    eventually("the queued message to run", || {
        texts(&env, &s).iter().any(|(_, t)| t == "second done")
    })
    .await;
    let atts = user_attachments(&env, &s);
    assert_eq!(atts.len(), 1);
    assert_eq!(atts[0].name, "keep.txt");
    assert_eq!(copies(&env.ws), ["keep.txt"]);
}

#[tokio::test]
async fn a_quick_chat_with_only_a_file_is_titled_by_it_and_deleting_it_removes_the_copies() {
    let env = start(vec![say("seen")]).await;
    let f = source(&env, "report.csv", b"a,b\n1,2\n");
    let mut c = connect(&env).await;
    let s = match c
        .request(Op::StartChat {
            bot: None,
            text: String::new(),
            idempotency_key: "k".into(),
            options: TurnOptions::default(),
            attachments: inputs(&[&f]),
        })
        .await
        .unwrap()
    {
        ServerMessage::SessionCreated { session, .. } => session,
        other => panic!("{other:?}"),
    };
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    let chat = list_sessions(&mut c).await.remove(0);
    assert_eq!(chat.title.as_deref(), Some("report.csv"));
    let dir = env._dir.0.join("chats").join(&s.0);
    assert_eq!(copies(&dir), ["report.csv"]);
    c.request(Op::DeleteChat { session: s.clone() })
        .await
        .unwrap();
    assert!(!dir.exists(), "chat dir and copies are gone");
}

// ---------------------------------------------------------------- automatic chat titles

fn cheap_title_settings() -> Settings {
    Settings {
        compaction: Some(wot_core::settings::CompactionSettings {
            summary_model: Some("cheap-title".into()),
            ..Default::default()
        }),
        ..Settings::default()
    }
}

fn chat_title_of(env: &Env, s: &SessionId) -> Option<(Option<String>, Option<String>)> {
    env.daemon
        .journal()
        .store()
        .list_sessions()
        .unwrap()
        .into_iter()
        .find(|x| x.id == *s)
        .map(|x| (x.title, x.title_source))
}

#[tokio::test]
async fn quick_chat_titles_are_generated_in_the_background_and_pushed_live() {
    let env = start_with_titles(
        vec![say("hello there")],
        vec![say("Title: \"Weekly meal planning.\"")],
        cheap_title_settings(),
    )
    .await;
    let mut watcher = connect(&env).await;
    let mut c = connect(&env).await;
    let s = start_chat(
        &mut c,
        None,
        "plan meals for the week",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    let events = drain(&mut c, ApprovalDecision::ApproveOnce).await;
    assert_eq!(kind(&events.last().unwrap().1), "turn_completed");

    let mut pushed = None;
    for _ in 0..40 {
        let msg = tokio::time::timeout(Duration::from_secs(5), watcher.recv())
            .await
            .expect("timed out waiting for title push")
            .unwrap();
        if let ServerMessage::SessionTitle {
            session,
            title,
            title_source,
        } = msg
        {
            pushed = Some((session, title, title_source));
            break;
        }
    }
    let (session, title, source) = pushed.expect("live session_title push");
    assert_eq!(session, s);
    assert_eq!(title.as_deref(), Some("Weekly meal planning"));
    assert_eq!(source.as_deref(), Some("auto"));

    eventually("one title request", || env.titles.requests().len() == 1).await;
    let req = &env.titles.requests()[0];
    assert_eq!(req.model, "cheap-title");
    assert_eq!(req.reasoning_effort, Some(wot_core::llm::Effort::Low));
    assert_eq!(req.max_tokens, Some(wot_core::title::TITLE_MAX_TOKENS));
    assert!(req.tools.is_empty());
    assert_eq!(req.messages.len(), 2);
    assert!(
        req.messages[1]
            .content
            .as_deref()
            .unwrap()
            .contains("plan meals for the week")
    );

    let sessions = list_sessions(&mut c).await;
    let chat = sessions.iter().find(|x| x.id == s).unwrap();
    assert_eq!(chat.title.as_deref(), Some("Weekly meal planning"));
    assert_eq!(chat.title_source.as_deref(), Some("auto"));
    assert_eq!(chat.status, SessionStatus::Idle);
    assert_eq!(env.llm.requests().len(), 1, "only the chat's own request");
    assert_eq!(env.llm.requests()[0].model, "kimi-k3");
}

#[tokio::test]
async fn title_failure_keeps_the_fallback_and_retries_at_most_once() {
    let env = start_with_titles(
        vec![say("ok")],
        vec![
            Err(LlmError::Api("down".into())),
            Err(LlmError::Api("still down".into())),
        ],
        Settings::default(),
    )
    .await;
    let mut c = connect(&env).await;
    let s = start_chat(&mut c, None, "hello world", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    eventually("two title attempts", || env.titles.requests().len() == 2).await;
    eventually("title generation settled", || {
        env.daemon
            .journal()
            .store()
            .pending_title_chats()
            .unwrap()
            .is_empty()
    })
    .await;
    assert_eq!(env.titles.requests().len(), 2, "one retry only");
    let (title, source) = chat_title_of(&env, &s).unwrap();
    assert_eq!(title.as_deref(), Some("hello world"));
    assert_eq!(source, None);
}

#[tokio::test]
async fn title_junk_keeps_fallback_and_multiline_markdown_is_cleaned() {
    let env = start_with_titles(
        vec![say("ok"), say("ok2")],
        vec![
            say("\"...\""),
            say("..."),
            say("\"```\nTitle: \"Fix the login bug.\"\n```\nignored\""),
        ],
        Settings::default(),
    )
    .await;
    let mut c = connect(&env).await;
    let first = start_chat(&mut c, None, "first problem", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &first, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    // Junk output is retried once, then falls back.
    eventually("junk retried", || {
        env.titles.requests().len() >= 2
            && env
                .daemon
                .journal()
                .store()
                .pending_title_chats()
                .unwrap()
                .is_empty()
    })
    .await;
    assert_eq!(env.titles.requests().len(), 2);
    assert_eq!(
        chat_title_of(&env, &first).unwrap().0.as_deref(),
        Some("first problem")
    );

    let second = start_chat(&mut c, None, "second problem", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &second, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    eventually("cleaned title", || {
        chat_title_of(&env, &second).unwrap().0.as_deref() == Some("Fix the login bug")
    })
    .await;
}

#[tokio::test]
async fn title_preserves_non_latin_text() {
    let env = start_with_titles(
        vec![say("好的")],
        vec![say("週末の旅行計画")],
        Settings::default(),
    )
    .await;
    let mut c = connect(&env).await;
    let s = start_chat(
        &mut c,
        None,
        "週末の旅行を計画したい",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    eventually("non-Latin title", || {
        chat_title_of(&env, &s).unwrap().0.as_deref() == Some("週末の旅行計画")
    })
    .await;
    assert!(
        env.titles.requests()[0].messages[1]
            .content
            .as_deref()
            .unwrap()
            .contains("週末の旅行を計画したい")
    );
}

#[tokio::test]
async fn secret_opening_skips_the_model_and_never_copies_the_secret_into_a_title() {
    let env = start_with_titles(
        vec![say("ok")],
        vec![say("Should not be called")],
        Settings::default(),
    )
    .await;
    let mut c = connect(&env).await;
    let s = start_chat(
        &mut c,
        None,
        "my password: hunter2hunter2 and api key sk-abcdefghijklmnopqrstuvwx",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    eventually("secret skip settled", || {
        env.daemon
            .journal()
            .store()
            .pending_title_chats()
            .unwrap()
            .is_empty()
    })
    .await;
    assert!(env.titles.requests().is_empty(), "no title model call");
    let (title, source) = chat_title_of(&env, &s).unwrap();
    assert_eq!(title, None);
    assert_eq!(source, None);
    let all = serde_json::to_string(&list_sessions(&mut c).await).unwrap();
    assert!(!all.contains("hunter2") && !all.contains("sk-abcdefghijklmnopqrstuvwx"));
}

#[tokio::test]
async fn attachment_only_chat_titles_from_file_names_and_types_only() {
    let env = start_with_titles(
        vec![say("seen")],
        vec![say("Quarterly report summary")],
        Settings::default(),
    )
    .await;
    let f = source(&env, "report.csv", b"a,b\n1,2\nsecret-cell");
    let mut c = connect(&env).await;
    let s = match c
        .request(Op::StartChat {
            bot: None,
            text: String::new(),
            idempotency_key: "k".into(),
            options: TurnOptions::default(),
            attachments: inputs(&[&f]),
        })
        .await
        .unwrap()
    {
        ServerMessage::SessionCreated { session, .. } => session,
        other => panic!("{other:?}"),
    };
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    eventually("title request", || env.titles.requests().len() == 1).await;
    let req = &env.titles.requests()[0];
    let prompt = req.messages[1].content.as_deref().unwrap();
    assert!(prompt.contains("report.csv"));
    assert!(prompt.contains("text/csv"));
    assert!(!prompt.contains("secret-cell"));
    assert!(!prompt.contains(&f.to_string_lossy().to_string()));
    eventually("attachment title", || {
        chat_title_of(&env, &s).unwrap().0.as_deref() == Some("Quarterly report summary")
    })
    .await;
}

#[tokio::test]
async fn auto_title_does_not_change_status_or_recency() {
    let gate = GateTitleBackend::new("Planning the week");
    let env = start_with_gate(vec![say("ok")], gate.clone(), Settings::default()).await;
    let mut c = connect(&env).await;
    let s = start_chat(&mut c, None, "plan the week", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    tokio::time::timeout(Duration::from_secs(5), gate.started.notified())
        .await
        .expect("title request started");
    let before = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == s)
        .unwrap();
    assert_eq!(before.title.as_deref(), Some("plan the week"));
    assert_eq!(before.status, SessionStatus::Idle);
    gate.release.notify_one();
    eventually("auto title stored", || {
        chat_title_of(&env, &s).unwrap().0.as_deref() == Some("Planning the week")
    })
    .await;
    let after = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == s)
        .unwrap();
    assert_eq!(after.title_source.as_deref(), Some("auto"));
    assert_eq!(after.status, SessionStatus::Idle);
    assert_eq!(after.updated_at_ms, before.updated_at_ms, "no recency bump");
}

#[tokio::test]
async fn user_title_is_not_overwritten_by_a_late_automatic_title() {
    let gate = GateTitleBackend::new("Auto generated");
    let env = start_with_gate(vec![say("ok")], gate.clone(), Settings::default()).await;
    let mut c = connect(&env).await;
    let s = start_chat(&mut c, None, "original question", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    tokio::time::timeout(Duration::from_secs(5), gate.started.notified())
        .await
        .expect("title request started");
    // Simulate the upcoming rename store function while generation is in flight.
    assert!(
        env.daemon
            .journal()
            .store()
            .set_user_title(&s, Some("My own title"))
            .unwrap()
    );
    gate.release.notify_one();
    eventually("title task finished", || {
        env.daemon
            .journal()
            .store()
            .pending_title_chats()
            .unwrap()
            .is_empty()
            && !gate.requests.lock().unwrap().is_empty()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (title, source) = chat_title_of(&env, &s).unwrap();
    assert_eq!(title.as_deref(), Some("My own title"));
    assert_eq!(source.as_deref(), Some("user"));
}

#[tokio::test]
async fn deleting_a_chat_while_its_title_is_generating_is_safe_and_not_pushed() {
    let gate = GateTitleBackend::new("Ghost title");
    let env = start_with_gate(vec![say("ok")], gate.clone(), Settings::default()).await;
    let mut watcher = connect(&env).await;
    let mut c = connect(&env).await;
    let s = start_chat(&mut c, None, "delete me soon", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    eventually("main turn finished", || env.daemon.running_turns() == 0).await;
    tokio::time::timeout(Duration::from_secs(5), gate.started.notified())
        .await
        .expect("title request started");
    c.request(Op::DeleteChat { session: s.clone() })
        .await
        .unwrap();
    gate.release.notify_one();
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(list_sessions(&mut c).await.is_empty());
    let msg = tokio::time::timeout(Duration::from_millis(120), watcher.recv()).await;
    assert!(
        msg.is_err(),
        "deleted chat's title must not be pushed: {msg:?}"
    );
}

#[tokio::test]
async fn idempotent_retry_of_the_opening_message_does_not_title_twice() {
    let env = start_with_titles(
        vec![say("ok")],
        vec![say("Auto title")],
        Settings::default(),
    )
    .await;
    let mut c = connect(&env).await;
    let key = "same-opening-key";
    let s = match c
        .request(Op::StartChat {
            bot: None,
            text: "hello".into(),
            idempotency_key: key.into(),
            options: TurnOptions::default(),
            attachments: Vec::new(),
        })
        .await
        .unwrap()
    {
        ServerMessage::SessionCreated { session, .. } => session,
        other => panic!("{other:?}"),
    };
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    eventually("auto title", || {
        chat_title_of(&env, &s).unwrap().0.as_deref() == Some("Auto title")
    })
    .await;
    assert_eq!(env.titles.requests().len(), 1);
    // Retry the same message with the same idempotency key.
    c.request(Op::SendMessage {
        session: s.clone(),
        text: "hello".into(),
        idempotency_key: key.into(),
        options: TurnOptions::default(),
        attachments: Vec::new(),
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(env.titles.requests().len(), 1);
    assert_eq!(env.llm.requests().len(), 1);
    assert_eq!(
        chat_title_of(&env, &s).unwrap().0.as_deref(),
        Some("Auto title")
    );
}

#[tokio::test]
async fn other_session_kinds_never_get_automatic_titles() {
    let env = start_with_titles(
        vec![say("ok")],
        vec![say("Should not be called")],
        Settings::default(),
    )
    .await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    subscribe(&mut c, &s, None).await;
    send(
        &mut c,
        &s,
        "ordinary wot session",
        "k",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(env.titles.requests().is_empty());
    let sessions = list_sessions(&mut c).await;
    assert_eq!(sessions[0].title, None);
    assert_eq!(sessions[0].title_source, None);
}

#[tokio::test]
async fn title_generation_leaves_the_chats_own_requests_and_history_unchanged() {
    let env = start_with_titles(
        vec![say("first reply"), say("second reply")],
        vec![say("Ownership notes")],
        Settings::default(),
    )
    .await;
    let mut c = connect(&env).await;
    let s = start_chat(
        &mut c,
        None,
        "explain rust ownership",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    eventually("title stored", || {
        chat_title_of(&env, &s).unwrap().0.as_deref() == Some("Ownership notes")
    })
    .await;
    let seq_with_title = env.daemon.journal().store().last_seq(&s).unwrap();
    let (snap, _) = env.daemon.journal().store().snapshot(&s).unwrap();
    assert_eq!(snap.messages.len(), 2, "no title message in the chat");
    assert_eq!(snap.messages[0].text, "explain rust ownership");
    assert_eq!(snap.messages[1].text, "first reply");

    send(
        &mut c,
        &s,
        "what about lifetimes?",
        "k2",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    assert!(
        env.daemon.journal().store().last_seq(&s).unwrap() > seq_with_title,
        "only the second turn advanced the log"
    );
    assert_eq!(env.titles.requests().len(), 1, "only the opening message");
    let reqs = env.llm.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].messages[0].content, reqs[1].messages[0].content);
    assert_eq!(
        reqs[1]
            .messages
            .iter()
            .filter_map(|m| m.content.as_deref())
            .collect::<Vec<_>>(),
        vec![
            reqs[1].messages[0].content.as_deref().unwrap(),
            "explain rust ownership",
            "first reply",
            "what about lifetimes?",
        ]
    );
    assert!(
        !reqs[1]
            .messages
            .iter()
            .filter_map(|m| m.content.as_deref())
            .any(|t| t.contains("Ownership notes")),
        "the title never leaks into the chat's prompt"
    );
}

#[tokio::test]
async fn pending_title_generation_resumes_after_restart_and_persists() {
    let dir = Dir::new();
    let db = dir.0.join("wot.db");
    let bot = BotId("default".into());
    let chat;
    {
        let store = Store::open(&db).unwrap();
        chat = store
            .create_chat_session(&bot, &dir.0.join("chats"))
            .unwrap();
        store
            .append(
                &chat,
                &SessionEvent::UserMessage {
                    turn: TurnId::new(),
                    text: "recover my title".into(),
                    attachments: Vec::new(),
                },
                None,
            )
            .unwrap();
        assert!(store.begin_title_generation(&chat).unwrap());
        assert_eq!(store.pending_title_chats().unwrap(), vec![chat.clone()]);
    }
    let llm = ScriptedLlm::new(vec![say("Recovered title")]);
    let provider: Arc<dyn LlmProvider> = Arc::new(FixedProvider(llm.clone()));
    let daemon = Daemon::new(
        Arc::new(Journal::new(Store::open(&db).unwrap())),
        provider,
        Settings::default,
        dir.0.join("bots"),
        Arc::new(wot_core::memory::MemoryStore::open_in_memory().unwrap()),
    );
    eventually("resumed title", || {
        daemon
            .journal()
            .store()
            .list_sessions()
            .unwrap()
            .iter()
            .any(|s| s.id == chat && s.title.as_deref() == Some("Recovered title"))
    })
    .await;
    let got = daemon
        .journal()
        .store()
        .list_sessions()
        .unwrap()
        .into_iter()
        .find(|s| s.id == chat)
        .unwrap();
    assert_eq!(got.title_source.as_deref(), Some("auto"));
    assert!(
        daemon
            .journal()
            .store()
            .pending_title_chats()
            .unwrap()
            .is_empty()
    );
    assert_eq!(llm.requests().len(), 1);
    drop(daemon);
    let store = Store::open(&db).unwrap();
    let got = store
        .list_sessions()
        .unwrap()
        .into_iter()
        .find(|s| s.id == chat)
        .unwrap();
    assert_eq!(got.title.as_deref(), Some("Recovered title"));
    assert_eq!(got.title_source.as_deref(), Some("auto"));
}

#[tokio::test]
async fn old_clients_without_the_capability_do_not_receive_title_pushes() {
    let env = start_with_titles(
        vec![say("ok")],
        vec![say("Pushed title")],
        Settings::default(),
    )
    .await;
    // An old client: hello without `capabilities`.
    let stream = UnixStream::connect(&env.socket).await.unwrap();
    let (rd, mut wr) = stream.into_split();
    let mut lines = BufReader::new(rd).lines();
    let hello = tokio::time::timeout(Duration::from_secs(2), lines.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(hello.contains("\"hello\""));
    wr.write_all(
        format!(
            "{{\"req_id\":\"h\",\"op\":{{\"type\":\"hello\",\"client\":\"old\",\"protocol_version\":{PROTOCOL_VERSION}}}}}\n"
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    let _ack = tokio::time::timeout(Duration::from_secs(2), lines.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    let mut c = connect(&env).await;
    let s = start_chat(&mut c, None, "hi", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &s, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    eventually("title generated", || {
        chat_title_of(&env, &s).unwrap().0.as_deref() == Some("Pushed title")
    })
    .await;
    let next = tokio::time::timeout(Duration::from_millis(150), lines.next_line()).await;
    assert!(
        next.is_err(),
        "old client got an unexpected message: {next:?}"
    );
}

#[tokio::test]
async fn old_logs_without_an_attachments_key_still_fold() {
    let env = start(vec![]).await;
    let mut c = connect(&env).await;
    let s = new_session(&mut c, &env.ws).await;
    let old = json!({"type": "user_message", "turn": "t1", "text": "hello"});
    let ev: SessionEvent = serde_json::from_value(old).unwrap();
    env.daemon.journal().append(&s, &ev, None).unwrap();
    let (snap, _) = env.daemon.journal().store().snapshot(&s).unwrap();
    assert_eq!(snap.messages[0].text, "hello");
    assert!(snap.messages[0].attachments.is_empty());
}
// ---------------------------------------------------------------- chat metadata (pin / unread / rename)

#[tokio::test]
async fn chat_meta_ops_pin_unread_and_rename_only_for_chats() {
    let env = start(vec![say("one"), say("two")]).await;
    let mut c = connect(&env).await;
    let plain = new_session(&mut c, &env.ws).await;
    let chat = start_chat(
        &mut c,
        None,
        "First chat opening line",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    subscribe(&mut c, &chat, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;

    // Refusals: non-chat sessions and missing sessions are clear errors.
    for op in [
        Op::SetChatPinned {
            session: plain.clone(),
            pinned: true,
        },
        Op::SetChatUnread {
            session: plain.clone(),
            unread: true,
        },
        Op::RenameChat {
            session: plain.clone(),
            title: Some("Nope".into()),
        },
    ] {
        let e = c.request(op).await.unwrap_err();
        assert!(
            matches!(
                e,
                ClientError::Server {
                    code: ErrorCode::BadRequest,
                    ref message
                } if message.contains("quick chats")
            ),
            "unexpected refusal: {e:?}"
        );
    }
    let missing = SessionId("does-not-exist".into());
    for op in [
        Op::SetChatPinned {
            session: missing.clone(),
            pinned: true,
        },
        Op::SetChatUnread {
            session: missing.clone(),
            unread: true,
        },
        Op::RenameChat {
            session: missing.clone(),
            title: Some("Nope".into()),
        },
    ] {
        let e = c.request(op).await.unwrap_err();
        assert!(
            matches!(
                e,
                ClientError::Server {
                    code: ErrorCode::NotFound,
                    ..
                }
            ),
            "unexpected refusal: {e:?}"
        );
    }

    // Pin and unread round-trip in the session summary and are idempotent.
    c.request(Op::SetChatPinned {
        session: chat.clone(),
        pinned: true,
    })
    .await
    .unwrap();
    c.request(Op::SetChatUnread {
        session: chat.clone(),
        unread: true,
    })
    .await
    .unwrap();
    c.request(Op::SetChatPinned {
        session: chat.clone(),
        pinned: true,
    })
    .await
    .unwrap();
    let got = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == chat)
        .unwrap();
    assert!(got.pinned && got.unread);

    // Rename trims, makes one line and strips control characters.
    c.request(Op::RenameChat {
        session: chat.clone(),
        title: Some("  Fix\n\tlogin   bug  ".into()),
    })
    .await
    .unwrap();
    let got = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == chat)
        .unwrap();
    assert_eq!(got.title.as_deref(), Some("Fix login bug"));
    assert_eq!(got.title_source.as_deref(), Some("user"));

    // Caps the length like automatic titles.
    let long = "word ".repeat(30);
    c.request(Op::RenameChat {
        session: chat.clone(),
        title: Some(long),
    })
    .await
    .unwrap();
    let got = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == chat)
        .unwrap();
    let title = got.title.unwrap();
    assert_eq!(title.chars().count(), wot_core::title::MAX_TITLE_CHARS);
    assert!(title.ends_with('…'));

    // Secret-looking names are refused and the title stays.
    let e = c
        .request(Op::RenameChat {
            session: chat.clone(),
            title: Some("api_key=sk-abcdefghijklmnopqrstuvwx".into()),
        })
        .await
        .unwrap_err();
    assert!(
        matches!(
            e,
            ClientError::Server {
                code: ErrorCode::BadRequest,
                ..
            }
        ),
        "unexpected refusal: {e:?}"
    );
    let got = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == chat)
        .unwrap();
    assert!(
        got.title.as_deref().unwrap().starts_with("word word"),
        "refused rename left the previous title"
    );

    // An empty name returns to the opening-message fallback.
    c.request(Op::RenameChat {
        session: chat.clone(),
        title: Some("   \n\t ".into()),
    })
    .await
    .unwrap();
    let got = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == chat)
        .unwrap();
    assert_eq!(got.title.as_deref(), Some("First chat opening line"));
    assert_eq!(got.title_source, None);

    // Unpin and mark read again.
    c.request(Op::SetChatPinned {
        session: chat.clone(),
        pinned: false,
    })
    .await
    .unwrap();
    c.request(Op::SetChatUnread {
        session: chat.clone(),
        unread: false,
    })
    .await
    .unwrap();
    let got = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == chat)
        .unwrap();
    assert!(!got.pinned && !got.unread);
}

#[tokio::test]
async fn chat_meta_ops_push_live_only_to_opted_in_clients() {
    let env = start(vec![say("ok")]).await;
    let mut c = connect(&env).await;
    let mut meta =
        Client::connect_with_capabilities(&env.socket, "meta", vec![CAP_CHAT_META.to_owned()])
            .await
            .unwrap();
    // Advertises only the older title capability: gets SessionTitle on title changes, never
    // SessionMeta (which it cannot parse).
    let mut old_title = Client::connect_with_capabilities(
        &env.socket,
        "old-title",
        vec![CAP_SESSION_TITLE.to_owned()],
    )
    .await
    .unwrap();
    // Old clients with no capabilities get neither.
    let mut old = Client::connect_with_capabilities(&env.socket, "old", vec![])
        .await
        .unwrap();

    let chat = start_chat(&mut c, None, "live meta", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &chat, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;

    c.request(Op::SetChatPinned {
        session: chat.clone(),
        pinned: true,
    })
    .await
    .unwrap();
    let msg = tokio::time::timeout(Duration::from_secs(2), meta.recv())
        .await
        .expect("meta push timed out")
        .unwrap();
    let ServerMessage::SessionMeta {
        session,
        pinned,
        unread,
        ..
    } = msg
    else {
        panic!("expected session_meta, got {msg:?}");
    };
    assert_eq!(session, chat);
    assert!(pinned && !unread);
    assert!(
        tokio::time::timeout(Duration::from_millis(120), old_title.recv())
            .await
            .is_err(),
        "title-only client must not receive pin-only pushes"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(120), old.recv())
            .await
            .is_err(),
        "old client must not receive meta pushes"
    );

    c.request(Op::SetChatUnread {
        session: chat.clone(),
        unread: true,
    })
    .await
    .unwrap();
    let msg = tokio::time::timeout(Duration::from_secs(2), meta.recv())
        .await
        .expect("meta push timed out")
        .unwrap();
    assert!(matches!(
        msg,
        ServerMessage::SessionMeta {
            unread: true,
            pinned: true,
            ..
        }
    ));
    assert!(
        tokio::time::timeout(Duration::from_millis(120), old_title.recv())
            .await
            .is_err(),
        "title-only client must not receive unread pushes"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(120), old.recv())
            .await
            .is_err(),
        "old client must not receive unread pushes"
    );

    c.request(Op::RenameChat {
        session: chat.clone(),
        title: Some("Renamed live".into()),
    })
    .await
    .unwrap();
    let msg = tokio::time::timeout(Duration::from_secs(2), meta.recv())
        .await
        .expect("meta push timed out")
        .unwrap();
    assert!(matches!(
        msg,
        ServerMessage::SessionMeta {
            title: Some(ref t),
            title_source: Some(ref s),
            unread: true,
            pinned: true,
            ..
        } if t == "Renamed live" && s == "user"
    ));
    // Old title-capable clients still receive the same change in the old message shape.
    let msg = tokio::time::timeout(Duration::from_secs(2), old_title.recv())
        .await
        .expect("title push timed out")
        .unwrap();
    assert!(matches!(
        msg,
        ServerMessage::SessionTitle { title: Some(ref t), title_source: Some(ref s), .. }
            if t == "Renamed live" && s == "user"
    ));
    assert!(
        tokio::time::timeout(Duration::from_millis(120), old.recv())
            .await
            .is_err(),
        "old client must not receive rename pushes"
    );
}

#[tokio::test]
async fn chat_meta_ops_leave_recency_status_log_and_prompt_unchanged_and_send_marks_read() {
    let env = start(vec![say("first reply"), say("second reply")]).await;
    let mut c = connect(&env).await;
    let chat = start_chat(&mut c, None, "explain ownership", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &chat, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;

    let before = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == chat)
        .unwrap();
    let seq_before = env.daemon.journal().store().last_seq(&chat).unwrap();
    let (snap_before, _) = env.daemon.journal().store().snapshot(&chat).unwrap();

    c.request(Op::SetChatPinned {
        session: chat.clone(),
        pinned: true,
    })
    .await
    .unwrap();
    c.request(Op::SetChatUnread {
        session: chat.clone(),
        unread: true,
    })
    .await
    .unwrap();
    c.request(Op::RenameChat {
        session: chat.clone(),
        title: Some("My notes".into()),
    })
    .await
    .unwrap();

    let after = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == chat)
        .unwrap();
    assert!(after.pinned && after.unread);
    assert_eq!(after.title.as_deref(), Some("My notes"));
    assert_eq!(after.updated_at_ms, before.updated_at_ms, "no recency bump");
    assert_eq!(after.status, before.status, "status unchanged");
    assert_eq!(
        env.daemon.journal().store().last_seq(&chat).unwrap(),
        seq_before,
        "no event logged"
    );
    let (snap_after, _) = env.daemon.journal().store().snapshot(&chat).unwrap();
    assert_eq!(snap_before.messages.len(), snap_after.messages.len());

    // Sending in the chat marks it read; the prompt is byte-identical to before.
    send(
        &mut c,
        &chat,
        "what about lifetimes?",
        "k2",
        TurnOptions::default(),
    )
    .await
    .unwrap();
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    let sent = list_sessions(&mut c)
        .await
        .into_iter()
        .find(|x| x.id == chat)
        .unwrap();
    assert!(!sent.unread, "sending marks the chat read");
    assert!(sent.pinned, "sending keeps the pin");
    let reqs = env.llm.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        reqs[0].messages[0].content, reqs[1].messages[0].content,
        "chat metadata never changes the system prompt"
    );
    assert_eq!(
        reqs[1]
            .messages
            .iter()
            .filter_map(|m| m.content.as_deref())
            .collect::<Vec<_>>(),
        vec![
            reqs[1].messages[0].content.as_deref().unwrap(),
            "explain ownership",
            "first reply",
            "what about lifetimes?",
        ]
    );
    assert!(
        !reqs[1]
            .messages
            .iter()
            .filter_map(|m| m.content.as_deref())
            .any(|t| t.contains("My notes")),
        "the renamed title never leaks into the prompt"
    );
}

#[tokio::test]
async fn rename_wins_over_a_late_automatic_title_and_clear_restores_the_fallback() {
    let gate = GateTitleBackend::new("Auto generated");
    let env = start_with_gate(vec![say("ok")], gate.clone(), Settings::default()).await;
    let mut c = connect(&env).await;
    let chat = start_chat(&mut c, None, "original question", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &chat, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    tokio::time::timeout(Duration::from_secs(5), gate.started.notified())
        .await
        .expect("title request started");
    c.request(Op::RenameChat {
        session: chat.clone(),
        title: Some("My own title".into()),
    })
    .await
    .unwrap();
    gate.release.notify_one();
    eventually("title task finished", || {
        env.daemon
            .journal()
            .store()
            .pending_title_chats()
            .unwrap()
            .is_empty()
            && !gate.requests.lock().unwrap().is_empty()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (title, source) = chat_title_of(&env, &chat).unwrap();
    assert_eq!(title.as_deref(), Some("My own title"));
    assert_eq!(source.as_deref(), Some("user"));

    c.request(Op::RenameChat {
        session: chat.clone(),
        title: None,
    })
    .await
    .unwrap();
    let (title, source) = chat_title_of(&env, &chat).unwrap();
    assert_eq!(title.as_deref(), Some("original question"));
    assert_eq!(source, None);
}

#[tokio::test]
async fn automatic_title_push_reaches_chat_meta_clients() {
    let env = start_with_titles(
        vec![say("hello")],
        vec![say("Auto meta title")],
        Settings::default(),
    )
    .await;
    let mut meta =
        Client::connect_with_capabilities(&env.socket, "meta", vec![CAP_CHAT_META.to_owned()])
            .await
            .unwrap();
    let mut c = connect(&env).await;
    let chat = start_chat(&mut c, None, "hello there", TurnOptions::default())
        .await
        .unwrap();
    subscribe(&mut c, &chat, Some(0)).await;
    drain(&mut c, ApprovalDecision::ApproveOnce).await;
    let mut seen = false;
    for _ in 0..40 {
        let msg = tokio::time::timeout(Duration::from_secs(5), meta.recv())
            .await
            .expect("meta push timed out")
            .unwrap();
        if let ServerMessage::SessionMeta {
            session,
            title,
            title_source,
            ..
        } = msg
            && session == chat
            && title.as_deref() == Some("Auto meta title")
        {
            assert_eq!(title_source.as_deref(), Some("auto"));
            seen = true;
            break;
        }
    }
    assert!(seen, "automatic title arrives as session_meta");
}
