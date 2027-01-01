//! The adapter against a fake `opencode` that replays event streams recorded from OpenCode 2.7.0
//! (trimmed, ids and paths replaced). The live test at the end uses the real one.

use std::os::unix::fs::PermissionsExt;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

use super::*;
use crate::llm::cli_process::TempDir;

type Request = (String, String, Value);

#[derive(Default)]
struct Script {
    events: Vec<String>,
    /// The stream ends after the events, as a crashing server's would.
    crash: bool,
}

struct Shared {
    script: Script,
    log: Mutex<Vec<Request>>,
    /// One permit per answered request; the replay waits at each question for one.
    go: Semaphore,
    sse: Mutex<Option<mpsc::UnboundedSender<String>>>,
    replaying: AtomicBool,
}

struct Fake {
    shared: Arc<Shared>,
    dir: TempDir,
}

impl Fake {
    async fn new(version: &str, script: Script) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            script,
            log: Mutex::default(),
            go: Semaphore::new(0),
            sse: Mutex::default(),
            replaying: AtomicBool::new(false),
        });
        let dir = TempDir::new("wot-fake-opencode").unwrap();
        let bin = dir.path().join("opencode");
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'opencode {version}'; exit; fi\n\
             echo '{{\"url\":\"http://127.0.0.1:{port}\"}}'\nexec cat >/dev/null\n"
        );
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let served = shared.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve_one(served.clone(), stream));
            }
        });
        Self { shared, dir }
    }

    fn spec(&self, mode: ApprovalMode) -> OpenSpec {
        OpenSpec {
            command: self.dir.path().join("opencode").display().to_string(),
            cwd: self.dir.path().to_owned(),
            options: AgentOptions {
                model: None,
                effort: None,
                mode,
            },
            resume: None,
            instructions: "Be a good wot.".into(),
            mcp: Some(McpCommand {
                name: "wot".into(),
                command: "/bin/wot".into(),
                args: vec!["work-mcp".into()],
                env: vec![("WOT_TOKEN".into(), "t0k".into())],
            }),
        }
    }

    /// Bodies of the requests with this method whose path ends in `end`.
    fn sent(&self, method: &str, end: &str) -> Vec<(String, Value)> {
        let log = lock(&self.shared.log);
        let hit = |r: &&Request| r.0 == method && r.1.split('?').next().unwrap().ends_with(end);
        log.iter()
            .filter(hit)
            .map(|r| (r.1.clone(), r.2.clone()))
            .collect()
    }
}

async fn replay(shared: Arc<Shared>) {
    for line in &shared.script.events {
        let Some(sse) = lock(&shared.sse).clone() else {
            return;
        };
        let _ = sse.send(line.clone());
        let event: Value = serde_json::from_str(line).unwrap();
        if event["type"] == "permission.asked" || event["type"] == "form.created" {
            shared.go.acquire().await.unwrap().forget();
        }
    }
    if shared.script.crash {
        lock(&shared.sse).take();
    }
}

async fn serve_one(shared: Arc<Shared>, mut stream: TcpStream) {
    let mut buf = Vec::new();
    let (head, body) = loop {
        let mut chunk = [0u8; 4096];
        let n = stream.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let head = head.to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .and_then(|l| l.parse::<usize>().ok())
                .unwrap_or(0);
            if body.len() >= length {
                let first = text.lines().next().unwrap().to_owned();
                let authed = head.contains("authorization: basic");
                break ((first, authed), body.to_owned());
            }
        }
    };
    let mut words = head.0.split(' ');
    let method = words.next().unwrap().to_owned();
    let path = words.next().unwrap().trim_start_matches("/api").to_owned();
    let bare = path.split('?').next().unwrap().to_owned();
    let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    lock(&shared.log).push((method.clone(), path.clone(), body));

    if bare == "/event" {
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        *lock(&shared.sse) = Some(tx);
        let head =
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
        let _ = stream.write_all(head.as_bytes()).await;
        while let Some(event) = rx.recv().await {
            let frame = format!("data: {event}\n\n");
            if stream.write_all(frame.as_bytes()).await.is_err() {
                return;
            }
        }
        return;
    }

    let session = json!({"data": {"id": "ses_root"}});
    let (status, reply) = match (method.as_str(), bare.as_str()) {
        ("GET", "/info") if !head.1 => (401, Value::Null),
        ("POST", "/session") | ("GET", "/session/ses_root") => (200, session),
        ("GET", p) if p.starts_with("/session/") => (404, json!({"message": "not found"})),
        ("GET", "/agent") => (
            200,
            json!({"data": [{"id": "build", "permissions": [
                {"action": "*", "resource": "*", "effect": "allow"},
                {"action": "read", "resource": "*.env", "effect": "ask"},
            ]}]}),
        ),
        ("GET", "/mcp") => {
            let log = lock(&shared.log);
            let added = log
                .iter()
                .find_map(|r| r.1.strip_prefix("/experimental/mcp/"));
            let name = added.and_then(|p| p.split('?').next()).unwrap_or("");
            (
                200,
                json!({"data": [{"name": name, "status": {"status": "connected"}}]}),
            )
        }
        ("POST", p) if p.ends_with("/prompt") => {
            if !shared.replaying.swap(true, Ordering::SeqCst) {
                tokio::spawn(replay(shared.clone()));
            }
            (200, json!({"data": {}}))
        }
        ("POST", p) if p.ends_with("/reply") => {
            shared.go.add_permits(1);
            (204, Value::Null)
        }
        ("POST", p) if p.ends_with("/interrupt") => {
            shared.go.add_permits(100);
            (200, json!({"interrupted": true}))
        }
        _ => (200, Value::Null),
    };
    let text = reply.to_string();
    let response = format!(
        "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

fn script(name: &str) -> Script {
    let all = match name {
        "turn" => include_str!("fixtures/turn.jsonl"),
        "edit" => include_str!("fixtures/edit.jsonl"),
        "deny" => include_str!("fixtures/deny.jsonl"),
        "question" => include_str!("fixtures/question.jsonl"),
        "subagent" => include_str!("fixtures/subagent.jsonl"),
        "steer" => include_str!("fixtures/steer.jsonl"),
        "interrupt" => include_str!("fixtures/interrupt.jsonl"),
        other => panic!("no fixture {other}"),
    };
    Script {
        events: all.lines().map(str::to_owned).collect(),
        crash: false,
    }
}

async fn next(events: &mut mpsc::Receiver<AgentEvent>) -> AgentEvent {
    let event = tokio::time::timeout(Duration::from_secs(10), events.recv()).await;
    event
        .expect("an event in time")
        .expect("the stream is open")
}

fn ends_turn(event: &AgentEvent) -> bool {
    matches!(
        event,
        AgentEvent::TurnCompleted
            | AgentEvent::TurnInterrupted
            | AgentEvent::TurnFailed(_)
            | AgentEvent::Exited(_)
    )
}

/// Run a turn to its end, answering what is asked.
async fn run(
    fake: &Fake,
    mode: ApprovalMode,
    decision: ApprovalDecision,
    answers: Option<Vec<Vec<String>>>,
) -> Vec<AgentEvent> {
    let (session, mut events) = OpenCode {}.open(fake.spec(mode)).await.unwrap();
    session.send("go", &[], Delivery::Turn).await.unwrap();
    let mut seen = Vec::new();
    loop {
        let event = next(&mut events).await;
        match &event {
            AgentEvent::Permission { id, .. } => {
                session.answer_permission(id, decision).await.unwrap();
            }
            AgentEvent::Question(q) => {
                session
                    .answer_question(&q.id, answers.clone())
                    .await
                    .unwrap();
            }
            _ => {}
        }
        let done = ends_turn(&event);
        seen.push(event);
        if done {
            session.close().await;
            return seen;
        }
    }
}

fn text_of(events: &[AgentEvent]) -> String {
    let parts = events.iter().filter_map(|e| match e {
        AgentEvent::Text(t) => Some(t.as_str()),
        _ => None,
    });
    parts.collect()
}

fn asked(events: &[AgentEvent]) -> Vec<&str> {
    let asked = events.iter().filter_map(|e| match e {
        AgentEvent::Permission { summary, .. } => Some(summary.as_str()),
        _ => None,
    });
    asked.collect()
}

#[tokio::test]
async fn a_turn_with_tools_sets_the_session_up_and_maps_everything() {
    let fake = Fake::new("v2.7.0", script("turn")).await;
    let seen = run(
        &fake,
        ApprovalMode::Ask,
        ApprovalDecision::ApproveOnce,
        None,
    )
    .await;

    assert_eq!(seen[0], AgentEvent::NativeId("ses_root".into()));
    assert!(seen.iter().any(|e| matches!(e,
        AgentEvent::ToolStarted { tool, args, .. }
            if tool == "bash" && args["command"] == "echo token=[$WOT_TOKEN]")));
    assert!(seen.iter().any(|e| matches!(e,
        AgentEvent::ToolFinished { ok: true, output, .. } if output == "token=[]\n")));
    assert!(text_of(&seen).contains("Both calls ran"));
    assert!(seen.contains(&AgentEvent::TextDone));
    assert!(
        seen.iter()
            .any(|e| matches!(e, AgentEvent::Usage(u) if u.cached_tokens == 768))
    );
    assert_eq!(seen.last(), Some(&AgentEvent::TurnCompleted));

    // wot's MCP server got its environment under a name only this session may use.
    let (path, mcp) = fake
        .sent("PUT", "")
        .into_iter()
        .find(|(p, _)| p.contains("/mcp/"))
        .unwrap();
    assert!(path.starts_with("/experimental/mcp/wot-"), "{path}");
    assert_eq!(mcp["config"]["environment"]["WOT_TOKEN"], "t0k");
    let own = path.split('?').next().unwrap().rsplit('/').next().unwrap();
    let rules = fake.sent("PATCH", "/ses_root")[0].1["permissions"].clone();
    let rules = rules.as_array().unwrap();
    assert_eq!(rules[rules.len() - 2], rule("wot-*", "deny"));
    assert_eq!(rules[rules.len() - 1], rule(&format!("{own}_*"), "allow"));
    let instructions = fake.sent("PUT", "/instructions/entries/wot");
    assert_eq!(instructions[0].1["value"], "Be a good wot.");
    assert_eq!(fake.sent("DELETE", own).len(), 1, "removed on close");
    assert!(
        fake.sent("DELETE", "/ses_root").is_empty(),
        "kept for resume"
    );
}

#[tokio::test]
async fn an_edit_asks_with_its_diff_and_reports_it() {
    let fake = Fake::new("v2.7.0", script("edit")).await;
    let seen = run(
        &fake,
        ApprovalMode::Ask,
        ApprovalDecision::ApproveOnce,
        None,
    )
    .await;

    assert_eq!(asked(&seen)[1], "a.txt\n@@ -1,1 +1,1 @@\n-one\n+two");
    assert!(seen.iter().any(|e| matches!(e,
        AgentEvent::ToolStarted { tool, args, .. }
            if tool == "edit" && args["old_string"] == "one" && args["path"] == "/work/repo/a.txt")));
    assert!(seen.iter().any(|e| matches!(e,
        AgentEvent::ToolFinished { diff, .. } if diff == "@@ -1,1 +1,1 @@\n-one\n+two\n")));
    assert_eq!(seen.last(), Some(&AgentEvent::TurnCompleted));
}

#[tokio::test]
async fn a_refusal_lets_the_agent_go_on_and_yolo_never_asks() {
    let fake = Fake::new("v2.7.0", script("deny")).await;
    let seen = run(&fake, ApprovalMode::Ask, ApprovalDecision::Deny, None).await;
    // `echo` is read-only for wot's own bash, so it is allowed without a card.
    assert!(asked(&seen).is_empty());

    let fake = Fake::new("v2.7.0", script("edit")).await;
    let seen = run(&fake, ApprovalMode::Ask, ApprovalDecision::Deny, None).await;
    let replies = fake.sent("POST", "/reply");
    assert_eq!(replies[0].1["decision"], "reject");
    assert_eq!(replies[0].1["message"], DENIED);
    assert_eq!(seen.last(), Some(&AgentEvent::TurnCompleted));

    let fake = Fake::new("v2.7.0", script("edit")).await;
    let seen = run(&fake, ApprovalMode::Yolo, ApprovalDecision::Deny, None).await;
    assert!(asked(&seen).is_empty());
    assert_eq!(fake.sent("POST", "/reply")[0].1["decision"], "once");
}

#[tokio::test]
async fn a_question_is_answered_or_declined_in_words() {
    for (answers, expected) in [
        (Some(vec![vec!["Red".to_owned()]]), "Red"),
        (None, "The user declined to answer."),
    ] {
        let fake = Fake::new("v2.7.0", script("question")).await;
        let seen = run(
            &fake,
            ApprovalMode::Ask,
            ApprovalDecision::ApproveOnce,
            answers,
        )
        .await;
        let question = seen.iter().find_map(|e| match e {
            AgentEvent::Question(q) => Some(q),
            _ => None,
        });
        let prompt = &question.unwrap().prompts[0];
        assert_eq!(prompt.question, "Which color do you prefer?");
        assert_eq!(prompt.options[1].label, "Blue");
        assert_eq!(fake.sent("POST", "/reply")[0].1["answer"]["q0"], expected);
        assert_eq!(seen.last(), Some(&AgentEvent::TurnCompleted));
    }
}

#[tokio::test]
async fn the_turn_waits_for_its_sub_agent() {
    let fake = Fake::new("v2.7.0", script("subagent")).await;
    let seen = run(
        &fake,
        ApprovalMode::Auto,
        ApprovalDecision::ApproveOnce,
        None,
    )
    .await;

    let child_done = seen.iter().position(|e| {
        matches!(e, AgentEvent::Child { child, parent: None, event, .. }
            if child == "ses_child" && **event == AgentEvent::TurnCompleted)
    });
    let relayed = seen
        .iter()
        .position(|e| matches!(e, AgentEvent::Text(t) if t.contains("Sub-agent result")));
    assert!(child_done.unwrap() < relayed.unwrap());
    assert_eq!(seen.iter().filter(|e| ends_turn(e)).count(), 1);
    assert_eq!(seen.last(), Some(&AgentEvent::TurnCompleted));
}

#[tokio::test]
async fn steered_messages_stay_in_the_same_turn() {
    let fake = Fake::new("v2.7.0", script("steer")).await;
    let (session, mut events) = OpenCode {}
        .open(fake.spec(ApprovalMode::Ask))
        .await
        .unwrap();
    assert!(
        session.send("early", &[], Delivery::Steer).await.is_err(),
        "no turn to steer"
    );
    session.send("go", &[], Delivery::Turn).await.unwrap();
    assert!(session.send("again", &[], Delivery::Turn).await.is_err());
    let mut ends = 0;
    let mut steered = false;
    let mut text = String::new();
    while ends == 0 {
        match next(&mut events).await {
            AgentEvent::Permission { id, .. } => {
                if !std::mem::replace(&mut steered, true) {
                    session.send("more", &[], Delivery::Steer).await.unwrap();
                }
                session
                    .answer_permission(&id, ApprovalDecision::ApproveOnce)
                    .await
                    .unwrap();
            }
            AgentEvent::Text(t) => text.push_str(&t),
            e if ends_turn(&e) => {
                assert_eq!(e, AgentEvent::TurnCompleted);
                ends += 1;
            }
            _ => {}
        }
    }
    assert!(text.contains("PINEAPPLE"), "ended before the last answer");
    let prompts = fake.sent("POST", "/prompt");
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[1].1["delivery"], "steer");
}

#[tokio::test]
async fn interrupting_stops_sub_agents_and_drops_late_events() {
    let mut late = script("interrupt");
    for (kind, session) in [
        ("session.text.delta", "ses_root"),
        ("session.text.delta", "ses_child"),
        ("session.execution.succeeded", "ses_root"),
    ] {
        let event = json!({"type": kind, "data": {"sessionID": session, "delta": "late"}});
        late.events.push(event.to_string());
    }
    let fake = Fake::new("v2.7.0", late).await;
    let (session, mut events) = OpenCode {}
        .open(fake.spec(ApprovalMode::Ask))
        .await
        .unwrap();
    session.send("go", &[], Delivery::Turn).await.unwrap();
    let mut seen = Vec::new();
    let mut cards = 0;
    loop {
        let event = next(&mut events).await;
        if let AgentEvent::Permission { id, .. } = &event {
            cards += 1;
            if cards == 1 {
                // "For the session" also covers the sub-agent's same command.
                session
                    .answer_permission(id, ApprovalDecision::ApproveForSession)
                    .await
                    .unwrap();
            }
        }
        let started_in_child = matches!(&event, AgentEvent::Child { event, .. }
            if matches!(**event, AgentEvent::ToolStarted { .. }));
        seen.push(event);
        if started_in_child {
            break;
        }
    }
    session.interrupt().await.unwrap();
    while !ends_turn(seen.last().unwrap()) {
        seen.push(next(&mut events).await);
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(events.try_recv().is_err(), "late events are dropped");

    assert_eq!(cards, 1);
    assert_eq!(seen.last(), Some(&AgentEvent::TurnInterrupted));
    assert_eq!(seen.iter().filter(|e| ends_turn(e)).count(), 1);
    assert!(
        seen.iter()
            .any(|e| matches!(e, AgentEvent::Child { event, .. }
        if matches!(**event, AgentEvent::ToolFinished { ok: false, .. })))
    );
    assert!(
        seen.iter()
            .any(|e| matches!(e, AgentEvent::Child { event, .. }
        if **event == AgentEvent::TurnInterrupted))
    );
    let stopped = fake.sent("POST", "/interrupt");
    assert!(stopped.iter().any(|(p, _)| p.contains("ses_root")));
    assert!(stopped.iter().any(|(p, _)| p.contains("ses_child")));
}

#[tokio::test]
async fn a_server_that_dies_ends_the_session() {
    let mut script = script("edit");
    // Up to the first card.
    let card = script
        .events
        .iter()
        .position(|l| l.contains("permission.asked"));
    script.events.truncate(card.unwrap() + 1);
    script.crash = true;
    let fake = Fake::new("v2.7.0", script).await;
    let seen = run(
        &fake,
        ApprovalMode::Ask,
        ApprovalDecision::ApproveOnce,
        None,
    )
    .await;

    assert!(matches!(seen.last(), Some(AgentEvent::Exited(_))));
    assert!(
        seen.iter()
            .any(|e| matches!(e, AgentEvent::ToolFinished { ok: false, .. })),
        "open calls are closed first"
    );
}

#[tokio::test]
async fn a_lost_conversation_and_an_old_cli_are_named() {
    let fake = Fake::new("v2.7.0", Script::default()).await;
    let mut spec = fake.spec(ApprovalMode::Ask);
    spec.resume = Some("ses_gone".into());
    let error = OpenCode {}.open(spec).await.err().unwrap();
    assert_eq!(error, WorkError::ResumeLost);

    let mut spec = fake.spec(ApprovalMode::Ask);
    spec.resume = Some("ses_root".into());
    let (session, mut events) = OpenCode {}.open(spec).await.unwrap();
    assert_eq!(
        next(&mut events).await,
        AgentEvent::NativeId("ses_root".into())
    );
    assert!(fake.sent("POST", "/session").is_empty(), "nothing created");
    session.close().await;

    let old = Fake::new("1.4.3", Script::default()).await;
    let error = OpenCode {}.open(old.spec(ApprovalMode::Ask)).await.err();
    assert!(
        error.unwrap().to_string().contains("version 2"),
        "refuses v1"
    );
}

#[test]
fn rules_keep_what_the_user_denies() {
    let deny = json!({"action": "shell", "resource": "rm *", "effect": "deny"});
    let agent = [rule("*", "allow"), deny.clone()];
    let ask = rules(ApprovalMode::Ask, &agent, None);
    assert_eq!(ask[0], rule("*", "ask"));
    assert_eq!(ask.last(), Some(&deny));
    assert!(!ask.contains(&rule("edit", "allow")));
    assert!(rules(ApprovalMode::Auto, &agent, None).contains(&rule("edit", "allow")));
    assert!(rules(ApprovalMode::Yolo, &agent, None).is_empty());
}

#[test]
fn attachments_go_along_or_are_named() {
    let file = |mime: &str, path: &str| Attachment {
        name: "f".into(),
        mime: mime.into(),
        size: 1,
        path: path.into(),
    };
    let body = prompt(
        "look",
        &[
            file("image/png", "/w/a b.png"),
            file("application/zip", "/w/x.zip"),
        ],
    );
    assert_eq!(body["files"][0]["uri"], "file:///w/a%20b.png");
    assert_eq!(body["text"], "look\n\nAttached file: /w/x.zip");
}

/// `WOT_LIVE_AGENTS=1 cargo test -p wot-core live_opencode -- --ignored --nocapture`: one real
/// turn on the user's OpenCode and sign-in, in a temporary directory. `WOT_LIVE_MODEL` picks the
/// model (`provider/id`).
#[tokio::test]
#[ignore = "uses the real OpenCode and spends tokens"]
async fn live_opencode() {
    if std::env::var_os("WOT_LIVE_AGENTS").is_none() {
        return;
    }
    let dir = TempDir::new("wot-live-opencode").unwrap();
    let model = std::env::var("WOT_LIVE_MODEL").ok();
    let spec = OpenSpec {
        command: "opencode".into(),
        cwd: dir.path().canonicalize().unwrap(),
        options: AgentOptions {
            model,
            effort: Some(EffortChoice::Low),
            mode: ApprovalMode::Ask,
        },
        resume: None,
        instructions: "End every final answer with the word BANANA.".into(),
        mcp: None,
    };
    let (session, mut events) = OpenCode {}.open(spec.clone()).await.unwrap();
    session
        .send(
            "Create a.txt containing `one` with your write tool, then stop.",
            &[],
            Delivery::Turn,
        )
        .await
        .unwrap();
    let mut id = String::new();
    let mut text = String::new();
    let mut cards = 0;
    loop {
        let event = tokio::time::timeout(Duration::from_secs(120), events.recv()).await;
        let event = event.expect("in time").expect("open");
        println!("{event:?}");
        match &event {
            AgentEvent::NativeId(n) => id.clone_from(n),
            AgentEvent::Text(t) => text.push_str(t),
            AgentEvent::Permission { id, .. } => {
                cards += 1;
                session
                    .answer_permission(id, ApprovalDecision::ApproveOnce)
                    .await
                    .unwrap();
            }
            e if ends_turn(e) => {
                assert_eq!(event, AgentEvent::TurnCompleted);
                break;
            }
            _ => {}
        }
    }
    assert!(cards >= 1, "ask mode shows a card for a write");
    assert!(dir.path().join("a.txt").exists());
    assert!(text.contains("BANANA"), "{text}");
    session.close().await;
    drop(session);

    // The same conversation, picked up again.
    let spec = OpenSpec {
        resume: Some(id),
        ..spec
    };
    let (session, mut events) = OpenCode {}.open(spec).await.unwrap();
    session
        .send(
            "Which file did you just create? No tools.",
            &[],
            Delivery::Turn,
        )
        .await
        .unwrap();
    let mut text = String::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(120), events.recv()).await;
        match event.expect("in time").expect("open") {
            AgentEvent::Text(t) => text.push_str(&t),
            e if ends_turn(&e) => break,
            _ => {}
        }
    }
    assert!(text.contains("a.txt"), "{text}");
    session.close().await;
}
