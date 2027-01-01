#![cfg(unix)]
//! Work end to end: real socket, real event log, a scripted coding-agent CLI and a fake git.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use serde_json::json;
use tokio::sync::mpsc;
use wot_client::Client;
use wot_core::settings::Settings;
use wot_core::testing::{ScriptedLlm, say};
use wot_core::work::git::{Checkout, Repo, Worktree};
use wot_core::work::tools::{Caller, MAX_CHILDREN, MAX_RUNNING, StartRequest};
use wot_core::work::{
    Adapter, AgentEvent, AgentOptions, AgentSession, Delivery, OpenSpec, Opened, WorkError,
};
use wot_core::{journal::Journal, memory::MemoryStore, store::Store};
use wot_daemon::work::runtime::Drivers;
use wot_daemon::{Daemon, FixedProvider, recover, server, socket};
use wot_protocol::*;

const WAIT: Duration = Duration::from_secs(5);

// ---- the fake CLI ----

#[derive(Debug, Clone, PartialEq)]
enum Did {
    Send(String, Delivery),
    Configure(AgentOptions),
    Interrupt,
    Permission(String, ApprovalDecision),
    Answer(String, Option<Vec<Vec<String>>>),
    Close,
}

#[derive(Default)]
struct Behaviour {
    open_errors: Vec<WorkError>,
    send_errors: Vec<WorkError>,
    steer_fails: bool,
    configure_unsupported: bool,
}

/// One opened session, as the test sees it.
struct Cli {
    spec: OpenSpec,
    did: Mutex<Vec<Did>>,
    events: mpsc::Sender<AgentEvent>,
    closed: AtomicBool,
    behaviour: Arc<Mutex<Behaviour>>,
}

impl Cli {
    async fn emit(&self, events: impl IntoIterator<Item = AgentEvent>) {
        for e in events {
            self.events.send(e).await.unwrap();
        }
    }

    fn did(&self) -> Vec<Did> {
        self.did.lock().unwrap().clone()
    }

    fn sends(&self) -> Vec<(String, Delivery)> {
        self.did()
            .into_iter()
            .filter_map(|d| match d {
                Did::Send(t, how) => Some((t, how)),
                _ => None,
            })
            .collect()
    }

    fn record(&self, d: Did) {
        self.did.lock().unwrap().push(d);
    }
}

struct Session(Arc<Cli>);

#[async_trait]
impl AgentSession for Session {
    async fn send(&self, text: &str, _: &[Attachment], how: Delivery) -> Result<(), WorkError> {
        let refused = {
            let mut b = self.0.behaviour.lock().unwrap();
            if how == Delivery::Steer && b.steer_fails {
                Some(WorkError::Unsupported("steering".into()))
            } else {
                (!b.send_errors.is_empty()).then(|| b.send_errors.remove(0))
            }
        };
        match refused {
            Some(e) => Err(e),
            None => {
                self.0.record(Did::Send(text.into(), how));
                Ok(())
            }
        }
    }

    async fn configure(&self, options: &AgentOptions) -> Result<(), WorkError> {
        if self.0.behaviour.lock().unwrap().configure_unsupported {
            return Err(WorkError::Unsupported("switching".into()));
        }
        self.0.record(Did::Configure(options.clone()));
        Ok(())
    }

    async fn interrupt(&self) -> Result<(), WorkError> {
        self.0.record(Did::Interrupt);
        let _ = self.0.events.send(AgentEvent::TurnInterrupted).await;
        Ok(())
    }

    async fn answer_permission(&self, id: &str, d: ApprovalDecision) -> Result<(), WorkError> {
        self.0.record(Did::Permission(id.into(), d));
        Ok(())
    }

    async fn answer_question(
        &self,
        id: &str,
        answers: Option<Vec<Vec<String>>>,
    ) -> Result<(), WorkError> {
        self.0.record(Did::Answer(id.into(), answers));
        Ok(())
    }

    async fn close(&self) {
        self.0.record(Did::Close);
        self.0.closed.store(true, Ordering::SeqCst);
    }
}

// ---- the drivers ----

#[derive(Default)]
struct Fake {
    clis: Mutex<Vec<Arc<Cli>>>,
    behaviour: Arc<Mutex<Behaviour>>,
    idle: Mutex<Option<Duration>>,
    at_risk: Mutex<Vec<String>>,
    removed: Mutex<Vec<PathBuf>>,
    worktrees: Mutex<u32>,
}

struct FakeAdapter(Arc<Fake>);

#[async_trait]
impl Adapter for FakeAdapter {
    async fn open(&self, spec: OpenSpec) -> Result<Opened, WorkError> {
        {
            let mut b = self.0.behaviour.lock().unwrap();
            if !b.open_errors.is_empty() {
                return Err(b.open_errors.remove(0));
            }
        }
        let (events, rx) = mpsc::channel(32);
        let cli = Arc::new(Cli {
            spec,
            did: Mutex::default(),
            events,
            closed: AtomicBool::new(false),
            behaviour: self.0.behaviour.clone(),
        });
        self.0.clis.lock().unwrap().push(cli.clone());
        Ok((Arc::new(Session(cli)), rx))
    }
}

struct TestDrivers(Arc<Fake>);

impl Drivers for TestDrivers {
    fn adapter(&self, provider: &str) -> Option<Arc<dyn Adapter>> {
        (provider == "opencode").then(|| Arc::new(FakeAdapter(self.0.clone())) as Arc<dyn Adapter>)
    }
    fn command(&self, _: &str, _: &Settings) -> Result<String, String> {
        Ok("fake-cli".into())
    }
    fn providers(&self) -> Option<Vec<(String, Vec<String>)>> {
        Some(vec![("opencode".into(), vec!["m1".into()])])
    }
    fn wot_binary(&self) -> Option<PathBuf> {
        Some("/bin/wot".into())
    }
    fn idle(&self) -> Duration {
        self.0
            .idle
            .lock()
            .unwrap()
            .unwrap_or(Duration::from_secs(300))
    }
    fn inspect<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Repo>, String>> {
        let repo = path.join(".git").exists().then(|| Repo {
            root: path.into(),
            default_base: Some("origin/main".into()),
            branch: Some("main".into()),
        });
        Box::pin(async move { Ok(repo) })
    }
    fn branches<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Result<Vec<String>, String>> {
        Box::pin(async { Ok(vec!["main".into(), "dev".into()]) })
    }
    fn add_worktree<'a>(
        &'a self,
        _: &'a Path,
        root: &'a Path,
        checkout: Checkout,
    ) -> BoxFuture<'a, Result<Worktree, String>> {
        let n = {
            let mut n = self.0.worktrees.lock().unwrap();
            *n += 1;
            *n
        };
        let path = root.join(format!("wt{n}"));
        std::fs::create_dir_all(&path).unwrap();
        let (branch, base) = match checkout {
            Checkout::New { branch, base } => (branch, base),
            Checkout::Existing { branch } => (branch, "abc123".into()),
        };
        Box::pin(async move { Ok(Worktree { path, branch, base }) })
    }
    fn at_risk<'a>(&'a self, _: &'a Path) -> BoxFuture<'a, Vec<String>> {
        let w = self.0.at_risk.lock().unwrap().clone();
        Box::pin(async move { w })
    }
    fn remove_worktree<'a>(
        &'a self,
        path: &'a Path,
        _: &'a Path,
    ) -> BoxFuture<'a, Result<(), String>> {
        self.0.removed.lock().unwrap().push(path.into());
        let _ = std::fs::remove_dir_all(path);
        Box::pin(async { Ok(()) })
    }
}

// ---- the daemon ----

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Env {
    daemon: Arc<Daemon>,
    fake: Arc<Fake>,
    llm: Arc<ScriptedLlm>,
    socket: PathBuf,
    /// A git project folder.
    repo: PathBuf,
    dir: Arc<Dir>,
}

fn boot(dir: Arc<Dir>, fake: Arc<Fake>, replies: Vec<&str>) -> Env {
    let root = &dir.0;
    let llm = ScriptedLlm::new(replies.into_iter().map(say).collect());
    let journal = Arc::new(Journal::new(Store::open(root.join("wot.db")).unwrap()));
    recover::recover_interrupted(&journal).unwrap();
    let daemon = Daemon::new(
        journal,
        Arc::new(FixedProvider(llm.clone())),
        Settings::default,
        root.join("data/bots"),
        Arc::new(MemoryStore::open_in_memory().unwrap()),
    );
    daemon.set_work_drivers(Arc::new(TestDrivers(fake.clone())));
    let tail: String = TurnId::new().0.chars().rev().take(8).collect();
    let socket_path = root.join(format!("{tail}.sock"));
    let repo = root.join("repo");
    Env {
        daemon,
        fake,
        llm,
        socket: socket_path,
        repo,
        dir,
    }
}

async fn serve(env: &Env) {
    env.daemon.start_background();
    let listener = socket::bind(&env.socket).await.unwrap();
    tokio::spawn(server::serve(listener, env.daemon.clone()));
}

async fn start_env(replies: Vec<&str>) -> Env {
    let tail: String = TurnId::new().0.chars().rev().take(8).collect();
    let root = std::env::temp_dir().join(format!("ww-{tail}"));
    std::fs::create_dir_all(root.join("repo/.git")).unwrap();
    let root = root.canonicalize().unwrap();
    let env = boot(Arc::new(Dir(root)), Arc::default(), replies);
    serve(&env).await;
    env
}

async fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

impl Env {
    async fn connect(&self) -> Client {
        Client::connect(&self.socket, "test").await.unwrap()
    }

    fn store(&self) -> &Store {
        self.daemon.journal().store()
    }

    fn events(&self, s: &SessionId) -> Vec<SessionEvent> {
        self.store()
            .events_since(s, 0)
            .unwrap()
            .into_iter()
            .map(|(_, e)| e)
            .collect()
    }

    fn snap(&self, s: &SessionId) -> SessionSnapshot {
        self.store().snapshot(s).unwrap().0
    }

    /// The `n`th CLI process opened, once it got its first message.
    async fn cli(&self, n: usize) -> Arc<Cli> {
        until("a CLI with a message", || {
            let cli = self.fake.clis.lock().unwrap().get(n).cloned()?;
            (!cli.sends().is_empty()).then_some(cli)
        })
        .await
    }

    async fn status(&self, s: &SessionId, want: SessionStatus) {
        until(&format!("{want:?}"), || {
            (self.store().session_status(s).unwrap() == want).then_some(())
        })
        .await;
    }

    async fn project(&self, c: &mut Client) -> String {
        let path = self.repo.to_string_lossy().into_owned();
        match c.request(Op::AddProject { path }).await.unwrap() {
            ServerMessage::Work { projects, .. } => projects[0].id.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// A project with one agent working on `text` in the folder itself.
    async fn agent(&self, c: &mut Client, text: &str) -> SessionId {
        let project = self.project(c).await;
        let (_, agent) = start(c, &project, WorkPlacement::Local, Some(spec(text)))
            .await
            .unwrap();
        agent.unwrap().session
    }
}

fn spec(text: &str) -> WorkAgentSpec {
    WorkAgentSpec {
        provider: "opencode".into(),
        model: Some("m1".into()),
        effort: None,
        mode: ApprovalMode::Ask,
        text: text.into(),
        title: None,
        attachments: Vec::new(),
    }
}

async fn start(
    c: &mut Client,
    project: &str,
    placement: WorkPlacement,
    agent: Option<WorkAgentSpec>,
) -> Result<(WorkspaceInfo, Option<WorkAgentInfo>), String> {
    let op = Op::StartWork {
        project: project.into(),
        placement,
        title: None,
        agent,
        idempotency_key: TurnId::new().0,
    };
    match c.request(op).await {
        Ok(ServerMessage::WorkStarted {
            workspace, agent, ..
        }) => Ok((workspace, agent)),
        Ok(other) => panic!("{other:?}"),
        Err(e) => Err(e.to_string()),
    }
}

fn send(session: &SessionId, text: &str, key: &str) -> Op {
    Op::SendMessage {
        session: session.clone(),
        text: text.into(),
        idempotency_key: key.into(),
        options: TurnOptions::default(),
        attachments: Vec::new(),
    }
}

async fn refused(c: &mut Client, op: Op) -> String {
    let what = format!("{op:?}");
    match c.request(op).await {
        Err(e) => e.to_string(),
        Ok(r) => panic!("{what} was not refused: {r:?}"),
    }
}

fn text(s: &str) -> AgentEvent {
    AgentEvent::Text(s.into())
}

fn assistant_text(events: &[SessionEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::AssistantTextDelta { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn user_texts(events: &[SessionEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::UserMessage { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn failures(events: &[SessionEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::TurnFailed { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

// ---- tests ----

#[tokio::test]
async fn projects_and_workspaces() {
    let env = start_env(vec![]).await;
    let mut c = env.connect().await;
    let project = env.project(&mut c).await;
    assert_eq!(
        env.project(&mut c).await,
        project,
        "same folder, same project"
    );
    let listed = env.store().projects().unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].is_git);
    assert_eq!(listed[0].default_base.as_deref(), Some("origin/main"));

    for path in ["relative", "/does/not/exist"] {
        refused(&mut c, Op::AddProject { path: path.into() }).await;
    }
    for own in ["data", "data/bots"] {
        let path = env.dir.0.join(own).to_string_lossy().into_owned();
        assert!(
            refused(&mut c, Op::AddProject { path })
                .await
                .contains("wot itself")
        );
    }
    match c
        .request(Op::ListBranches {
            project: project.clone(),
        })
        .await
        .unwrap()
    {
        ServerMessage::Branches { branches, .. } => assert_eq!(branches, ["main", "dev"]),
        other => panic!("{other:?}"),
    }

    let (local, none) = start(&mut c, &project, WorkPlacement::Local, None)
        .await
        .unwrap();
    assert!(none.is_none());
    assert_eq!(local.kind, WorkspaceKind::Local);
    let (again, _) = start(&mut c, &project, WorkPlacement::Local, None)
        .await
        .unwrap();
    assert_eq!(again.id, local.id, "the folder has one workspace");

    let new = WorkPlacement::NewWorktree {
        base: None,
        branch: None,
    };
    let (wt, _) = start(&mut c, &project, new, None).await.unwrap();
    assert_eq!(wt.kind, WorkspaceKind::Worktree);
    assert_eq!(wt.base.as_deref(), Some("origin/main"));
    assert!(wt.branch.as_deref().unwrap().starts_with("wot/"));
    assert!(
        wt.path
            .starts_with(env.dir.0.join("data/worktrees").to_str().unwrap())
    );
    let existing = WorkPlacement::ExistingBranch {
        branch: "dev".into(),
    };
    let (dev, _) = start(&mut c, &project, existing, None).await.unwrap();
    assert_eq!(dev.branch.as_deref(), Some("dev"));
    let reuse = WorkPlacement::Workspace { id: dev.id.clone() };
    assert_eq!(
        start(&mut c, &project, reuse, None).await.unwrap().0.id,
        dev.id
    );
    let option = WorkPlacement::ExistingBranch {
        branch: "--upload-pack=x".into(),
    };
    assert!(start(&mut c, &project, option, None).await.is_err());

    // A retried start makes nothing new.
    let op = Op::StartWork {
        project: project.clone(),
        placement: WorkPlacement::NewWorktree {
            base: Some("main".into()),
            branch: Some("topic".into()),
        },
        title: Some("Topic".into()),
        agent: Some(spec("hi")),
        idempotency_key: "once".into(),
    };
    let first = c.request(op.clone()).await.unwrap();
    let second = c.request(op).await.unwrap();
    let ids = |m: ServerMessage| match m {
        ServerMessage::WorkStarted {
            workspace, agent, ..
        } => (workspace.id, agent.unwrap().session),
        other => panic!("{other:?}"),
    };
    assert_eq!(ids(first), ids(second));
    let cli = env.cli(0).await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(cli.sends().len(), 1);

    // A later step failing removes the worktree it made.
    let mut bad = spec("look");
    bad.attachments = vec![AttachmentInput {
        path: "/does/not/exist".into(),
    }];
    let before = env.store().workspaces().unwrap().len();
    let sessions = env.store().list_sessions().unwrap().len();
    let new = WorkPlacement::NewWorktree {
        base: None,
        branch: None,
    };
    assert!(start(&mut c, &project, new, Some(bad)).await.is_err());
    assert_eq!(env.store().workspaces().unwrap().len(), before);
    assert_eq!(env.store().list_sessions().unwrap().len(), sessions);
    assert_eq!(env.fake.removed.lock().unwrap().len(), 1);

    assert!(
        refused(
            &mut c,
            Op::RemoveProject {
                project: project.clone()
            }
        )
        .await
        .contains("archive")
    );
    c.request(Op::RenameWorkspace {
        workspace: local.id.clone(),
        title: "Main line".into(),
    })
    .await
    .unwrap();
    assert_eq!(
        env.store().workspace(&local.id).unwrap().unwrap().title,
        "Main line"
    );
}

#[tokio::test]
async fn a_new_agent_can_start_with_attachments() {
    let env = start_env(vec![]).await;
    let mut c = env.connect().await;
    let project = env.project(&mut c).await;
    let file = env.repo.join("shot.png");
    std::fs::write(&file, "png").unwrap();
    let mut with_file = spec("look");
    with_file.attachments = vec![AttachmentInput {
        path: file.to_str().unwrap().into(),
    }];
    let started = start(&mut c, &project, WorkPlacement::Local, Some(with_file)).await;
    assert!(started.is_ok(), "{started:?}");
}

#[tokio::test]
async fn a_turn_is_logged_like_any_chat() {
    let env = start_env(vec![]).await;
    env.daemon
        .secret_vault()
        .set(
            "default",
            "TOKEN",
            "s3cr3t-value-123",
            &Default::default(),
            0,
        )
        .unwrap();
    let mut c = env.connect().await;
    let s = env.agent(&mut c, "Fix the build\nplease").await;
    let cli = env.cli(0).await;
    assert_eq!(cli.spec.command, "fake-cli");
    assert_eq!(cli.spec.cwd, env.repo);
    assert_eq!(cli.spec.resume, None);
    assert_eq!(cli.spec.options.model.as_deref(), Some("m1"));
    let mcp = cli.spec.mcp.clone().unwrap();
    assert_eq!(mcp.args, ["work-mcp"]);
    let token = &mcp
        .env
        .iter()
        .find(|(k, _)| k == "WOT_WORK_TOKEN")
        .unwrap()
        .1;
    let caller = env.daemon.caller_for_token(token).unwrap();
    assert_eq!((caller.session.clone(), caller.depth), (s.clone(), 1));
    assert!(env.daemon.caller_for_token("nonsense").is_none());

    let snap = env.snap(&s);
    assert_eq!(snap.status, SessionStatus::Running);
    let info = env.store().work_agent(&s).unwrap().unwrap();
    assert_eq!(info.title, "Fix the build");

    cli.emit([
        AgentEvent::NativeId("native-1".into()),
        text("The key is s3cr3t-"),
        text("value-123 ok. "),
        AgentEvent::TextDone,
        AgentEvent::ToolStarted {
            call: "c1".into(),
            tool: "bash".into(),
            args: json!({"command": "echo s3cr3t-value-123"}),
        },
        AgentEvent::ToolFinished {
            call: "c1".into(),
            ok: true,
            output: "s3cr3t-value-123\n".into(),
            diff: String::new(),
        },
        AgentEvent::Todos(vec![TodoItem {
            text: "build".into(),
            status: TodoStatus::InProgress,
        }]),
        AgentEvent::Usage(Spend {
            input_tokens: 7,
            ..Spend::default()
        }),
        AgentEvent::ToolStarted {
            call: "c2".into(),
            tool: "read".into(),
            args: json!({"path": "a"}),
        },
        text("Done."),
        AgentEvent::TurnCompleted,
        // Late events of an ended turn are dropped.
        text("ghost"),
        AgentEvent::TurnFailed("ghost".into()),
    ])
    .await;
    env.status(&s, SessionStatus::Idle).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let events = env.events(&s);
    let all = serde_json::to_string(&events).unwrap();
    assert!(
        !all.contains("s3cr3t-value-123") && !all.contains("ghost"),
        "{all}"
    );
    assert_eq!(
        assistant_text(&events),
        "The key is [secret:TOKEN] ok. Done."
    );
    let finished: Vec<bool> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ToolCallFinished { ok, .. } => Some(*ok),
            _ => None,
        })
        .collect();
    assert_eq!(finished, [true, false], "the open call is closed");
    let snap = env.snap(&s);
    assert_eq!(snap.todos.len(), 1);
    assert_eq!(snap.spend.input_tokens, 7);
    assert_eq!(
        env.store()
            .work_agent(&s)
            .unwrap()
            .unwrap()
            .native_id
            .as_deref(),
        Some("native-1")
    );
    // wot's own model never saw any of it.
    assert!(env.llm.requests().is_empty());
}

#[tokio::test]
async fn cards_are_answered_and_withdrawn() {
    let env = start_env(vec![]).await;
    let mut c = env.connect().await;
    let s = env.agent(&mut c, "go").await;
    let cli = env.cli(0).await;
    let permission = |id: &str| AgentEvent::Permission {
        id: id.into(),
        call: None,
        tool: "bash".into(),
        summary: "rm -rf build".into(),
        session_approvable: true,
    };
    let question = |id: &str| {
        AgentEvent::Question(WorkQuestion {
            id: id.into(),
            prompts: vec![WorkPrompt {
                header: String::new(),
                question: "Which?".into(),
                options: Vec::new(),
                multiple: false,
            }],
        })
    };
    cli.emit([permission("p1"), question("q1")]).await;
    env.status(&s, SessionStatus::AwaitingApproval).await;
    let approval = until("cards", || {
        let snap = env.snap(&s);
        (!snap.pending_questions.is_empty()).then(|| snap.pending_approvals[0].id.clone())
    })
    .await;
    c.request(Op::Approve {
        approval,
        decision: ApprovalDecision::ApproveForSession,
    })
    .await
    .unwrap();
    let answers = Some(vec![vec!["this".to_owned()]]);
    let answer = |answers| Op::AnswerQuestion {
        session: s.clone(),
        question: "q1".into(),
        answers,
    };
    c.request(answer(answers.clone())).await.unwrap();
    refused(&mut c, answer(None)).await;
    until("both answers reach the CLI", || {
        let did = cli.did();
        (did.contains(&Did::Permission(
            "p1".into(),
            ApprovalDecision::ApproveForSession,
        )) && did.contains(&Did::Answer("q1".into(), answers.clone())))
        .then_some(())
    })
    .await;

    // Withdrawn by the CLI, and closed by the end of the turn.
    cli.emit([
        permission("p2"),
        AgentEvent::Withdrawn { id: "p2".into() },
        permission("p3"),
        question("q3"),
        AgentEvent::TurnCompleted,
    ])
    .await;
    env.status(&s, SessionStatus::Idle).await;
    let snap = env.snap(&s);
    assert!(snap.pending_approvals.is_empty() && snap.pending_questions.is_empty());
}

#[tokio::test]
async fn queue_steer_cancel_and_options() {
    let env = start_env(vec![]).await;
    let mut c = env.connect().await;
    let s = env.agent(&mut c, "one").await;
    let cli = env.cli(0).await;

    c.request(send(&s, "two", "k2")).await.unwrap();
    c.request(send(&s, "three", "k3")).await.unwrap();
    c.request(send(&s, "three", "k3")).await.unwrap();
    c.request(send(&s, "four", "k4")).await.unwrap();
    assert_eq!(env.snap(&s).queue.len(), 3);
    assert_eq!(cli.sends().len(), 1, "queued, not sent");

    c.request(Op::RemoveQueued {
        session: s.clone(),
        id: "k4".into(),
    })
    .await
    .unwrap();
    c.request(Op::SendQueuedNow {
        session: s.clone(),
        id: "k3".into(),
    })
    .await
    .unwrap();
    until("steered", || {
        (user_texts(&env.events(&s)) == ["one", "three"]).then_some(())
    })
    .await;
    assert_eq!(cli.sends()[1], ("three".into(), Delivery::Steer));
    assert_eq!(env.snap(&s).queue.len(), 1);

    // A CLI that cannot steer keeps the message queued.
    env.fake.behaviour.lock().unwrap().steer_fails = true;
    c.request(Op::SendQueuedNow {
        session: s.clone(),
        id: "k2".into(),
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(env.snap(&s).queue.len(), 1);

    // It runs after the turn.
    cli.emit([AgentEvent::TurnCompleted]).await;
    until("drained", || (cli.sends().len() == 3).then_some(())).await;
    assert_eq!(cli.sends()[2], ("two".into(), Delivery::Turn));
    assert!(env.snap(&s).queue.is_empty());
    // A message that already ran is never run again.
    c.request(send(&s, "two", "k2")).await.unwrap();
    assert!(env.snap(&s).queue.is_empty());

    // Stopping keeps what waits.
    c.request(send(&s, "five", "k5")).await.unwrap();
    c.request(Op::Cancel { session: s.clone() }).await.unwrap();
    env.status(&s, SessionStatus::Idle).await;
    assert!(cli.did().contains(&Did::Interrupt));
    assert_eq!(failures(&env.events(&s)), ["cancelled"]);
    assert_eq!(env.snap(&s).queue.len(), 1);
    refused(&mut c, Op::Cancel { session: s.clone() }).await;
    c.request(Op::SendQueuedNow {
        session: s.clone(),
        id: "k5".into(),
    })
    .await
    .unwrap();
    until("runs on request", || (cli.sends().len() == 4).then_some(())).await;
    cli.emit([AgentEvent::TurnCompleted]).await;
    env.status(&s, SessionStatus::Idle).await;

    // A mode switch on an idle agent configures the open CLI.
    let with_mode = |text: &str, mode| Op::SendMessage {
        session: s.clone(),
        text: text.into(),
        idempotency_key: text.into(),
        options: TurnOptions {
            mode: Some(mode),
            ..TurnOptions::default()
        },
        attachments: Vec::new(),
    };
    c.request(with_mode("six", ApprovalMode::Yolo))
        .await
        .unwrap();
    until("configured", || (cli.sends().len() == 5).then_some(())).await;
    assert!(cli.did().iter().any(
        |d| matches!(d, Did::Configure(o) if o.mode == ApprovalMode::Yolo && o.model.as_deref() == Some("m1"))
    ));
    cli.emit([AgentEvent::NativeId("n".into()), AgentEvent::TurnCompleted])
        .await;
    env.status(&s, SessionStatus::Idle).await;

    // One that cannot is reopened on the same conversation.
    env.fake.behaviour.lock().unwrap().configure_unsupported = true;
    c.request(with_mode("seven", ApprovalMode::Auto))
        .await
        .unwrap();
    let second = env.cli(1).await;
    assert_eq!(second.spec.resume.as_deref(), Some("n"));
    assert_eq!(second.spec.options.mode, ApprovalMode::Auto);
    assert!(cli.closed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn processes_end_and_conversations_go_on() {
    let env = start_env(vec![]).await;
    *env.fake.idle.lock().unwrap() = Some(Duration::from_millis(40));
    let mut c = env.connect().await;
    let s = env.agent(&mut c, "one").await;
    let first = env.cli(0).await;
    let token = first.spec.mcp.clone().unwrap().env[0].1.clone();
    first
        .emit([AgentEvent::NativeId("n1".into()), AgentEvent::TurnCompleted])
        .await;
    until("idle close", || {
        first.closed.load(Ordering::SeqCst).then_some(())
    })
    .await;
    assert!(
        env.daemon.caller_for_token(&token).is_none(),
        "token revoked"
    );

    c.request(send(&s, "two", "k2")).await.unwrap();
    let second = env.cli(1).await;
    assert_eq!(second.spec.resume.as_deref(), Some("n1"));

    // The process dies mid-turn.
    second.emit([AgentEvent::Exited("it crashed".into())]).await;
    env.status(&s, SessionStatus::Idle).await;
    assert_eq!(failures(&env.events(&s)), ["it crashed"]);
    assert_eq!(
        env.store()
            .work_agent(&s)
            .unwrap()
            .unwrap()
            .error
            .as_deref(),
        Some("it crashed")
    );

    // The conversation is gone: said so, and started fresh.
    env.fake.behaviour.lock().unwrap().open_errors = vec![WorkError::ResumeLost];
    c.request(send(&s, "three", "k3")).await.unwrap();
    let third = env.cli(2).await;
    assert_eq!(third.spec.resume, None);
    assert!(assistant_text(&env.events(&s)).contains("no longer exists"));
    assert!(env.store().work_agent(&s).unwrap().unwrap().error.is_none());
    third.emit([AgentEvent::TurnCompleted]).await;
    env.status(&s, SessionStatus::Idle).await;
    until("closed", || {
        third.closed.load(Ordering::SeqCst).then_some(())
    })
    .await;

    // A CLI that cannot start fails the turn and keeps the message.
    env.fake.behaviour.lock().unwrap().open_errors =
        vec![WorkError::Failed("sign in first".into())];
    c.request(send(&s, "four", "k4")).await.unwrap();
    env.status(&s, SessionStatus::Idle).await;
    assert_eq!(failures(&env.events(&s)).last().unwrap(), "sign in first");
    assert_eq!(user_texts(&env.events(&s)).last().unwrap(), "four");
}

#[tokio::test]
async fn sub_agents_are_read_only_sessions() {
    let env = start_env(vec![]).await;
    let mut c = env.connect().await;
    let s = env.agent(&mut c, "go").await;
    let cli = env.cli(0).await;
    let child = |id: &str, parent: Option<&str>, event| AgentEvent::Child {
        child: id.into(),
        parent: parent.map(str::to_owned),
        title: format!("look into {id}"),
        event: Box::new(event),
    };
    cli.emit([
        child("a", None, text("found it")),
        child("b", Some("a"), text("deeper")),
        child("a", None, AgentEvent::TurnCompleted),
        AgentEvent::TurnCompleted,
    ])
    .await;
    env.status(&s, SessionStatus::Idle).await;
    let agents = env.store().work_agents().unwrap();
    let by = |title: &str| agents.iter().find(|a| a.title == title).unwrap().clone();
    let (a, b) = (by("look into a"), by("look into b"));
    assert!(a.native && b.native);
    assert_eq!(a.parent, Some(s.clone()));
    assert_eq!(b.parent, Some(a.session.clone()));
    assert_eq!(assistant_text(&env.events(&a.session)), "found it");
    assert_eq!(a.status, SessionStatus::Idle);
    assert_eq!(failures(&env.events(&b.session)), Vec::<String>::new());
    assert!(
        refused(&mut c, send(&a.session, "hi", "k"))
            .await
            .contains("sub-agent")
    );
    // Archiving the agent takes its sub-agents along.
    c.request(Op::ArchiveWorkAgent { session: s.clone() })
        .await
        .unwrap();
    assert!(env.store().work_agents().unwrap().is_empty());
    assert!(cli.closed.load(Ordering::SeqCst));
    assert!(
        refused(&mut c, send(&s, "hi", "k2"))
            .await
            .contains("archived")
    );
}

#[tokio::test]
async fn wot_never_runs_rewrites_or_learns_from_a_work_session() {
    let env = start_env(vec![]).await;
    let mut c = env.connect().await;
    let s = env.agent(&mut c, "remember that my dog is Rex").await;
    let cli = env.cli(0).await;
    cli.emit([text("Noted, Rex."), AgentEvent::TurnCompleted])
        .await;
    env.status(&s, SessionStatus::Idle).await;
    let turn = env.snap(&s).messages[0].turn.clone();
    let before = env.events(&s).len();

    let session = || s.clone();
    for op in [
        Op::Compact {
            session: session(),
            focus: None,
        },
        Op::Resume { session: session() },
        Op::Undo {
            session: session(),
            turn: None,
        },
        Op::EditMessage {
            session: session(),
            turn: turn.clone(),
            text: "other".into(),
            idempotency_key: "e".into(),
            options: TurnOptions::default(),
        },
        Op::SubmitSecret {
            session: session(),
            request: "r".into(),
            value: None,
            autonomous: false,
            hosts: None,
        },
        Op::DeleteChat { session: session() },
        Op::SetChatPinned {
            session: session(),
            pinned: true,
        },
        Op::SetChatUnread {
            session: session(),
            unread: true,
        },
        Op::RenameChat {
            session: session(),
            title: Some("x".into()),
        },
    ] {
        refused(&mut c, op).await;
    }
    assert_eq!(env.events(&s).len(), before);
    // Subscribing shows it like any session, without estimating a prompt of wot's.
    let mut watcher = env.connect().await;
    watcher
        .send(Op::Subscribe {
            session: s.clone(),
            since_seq: None,
        })
        .await
        .unwrap();
    loop {
        if let ServerMessage::Snapshot { session, .. } = watcher.recv().await.unwrap() {
            assert!(session.usage.and_then(|u| u.context_tokens).is_none());
            break;
        }
    }
    // Nothing was indexed for memory, titled or reviewed, and the model was never called.
    match c
        .request(Op::ListMemory {
            bot: BotId("default".into()),
            query: Some("Rex".into()),
        })
        .await
        .unwrap()
    {
        ServerMessage::Memory { history, stats, .. } => {
            assert!(history.is_empty());
            assert_eq!(stats.messages, 0);
        }
        other => panic!("{other:?}"),
    }
    assert!(env.llm.requests().is_empty());

    // The default wot moving on does not take the agent with it.
    c.request(Op::CreateBot {
        name: "other".into(),
        agents_md: String::new(),
    })
    .await
    .unwrap();
    assert!(
        refused(
            &mut c,
            Op::DeleteBot {
                bot: BotId("default".into())
            }
        )
        .await
        .contains("default")
    );
}

#[tokio::test]
async fn archiving_warns_first_and_only_removes_wots_worktrees() {
    let env = start_env(vec![]).await;
    let mut c = env.connect().await;
    let project = env.project(&mut c).await;
    let new = WorkPlacement::NewWorktree {
        base: None,
        branch: None,
    };
    let (wt, agent) = start(&mut c, &project, new, Some(spec("go")))
        .await
        .unwrap();
    let s = agent.unwrap().session;
    let cli = env.cli(0).await;
    *env.fake.at_risk.lock().unwrap() = vec!["2 uncommitted files".into()];
    let archive = |workspace: &str, force| Op::ArchiveWorkspace {
        workspace: workspace.into(),
        force,
    };
    match c.request(archive(&wt.id, false)).await.unwrap() {
        ServerMessage::WorkArchive {
            archived, warnings, ..
        } => {
            assert!(!archived);
            assert_eq!(warnings.len(), 2, "{warnings:?}");
        }
        other => panic!("{other:?}"),
    }
    assert!(!cli.closed.load(Ordering::SeqCst));
    assert!(Path::new(&wt.path).exists());
    c.request(archive(&wt.id, true)).await.unwrap();
    assert!(cli.closed.load(Ordering::SeqCst));
    assert_eq!(*env.fake.removed.lock().unwrap(), [PathBuf::from(&wt.path)]);
    assert!(env.store().workspace(&wt.id).unwrap().is_none());
    assert!(env.store().work_agents().unwrap().is_empty());
    assert_eq!(env.store().session_status(&s).unwrap(), SessionStatus::Idle);

    // The project folder is never removed.
    let (local, _) = start(&mut c, &project, WorkPlacement::Local, None)
        .await
        .unwrap();
    c.request(archive(&local.id, false)).await.unwrap();
    assert!(env.repo.is_dir());
    assert_eq!(env.fake.removed.lock().unwrap().len(), 1);
    c.request(Op::RemoveProject { project }).await.unwrap();
}

#[tokio::test]
async fn wiping_clears_work_and_leaves_projects_alone() {
    let env = start_env(vec![]).await;
    let mut c = env.connect().await;
    let project = env.project(&mut c).await;
    let new = WorkPlacement::NewWorktree {
        base: None,
        branch: None,
    };
    let (wt, _) = start(&mut c, &project, new, Some(spec("go")))
        .await
        .unwrap();
    let cli = env.cli(0).await;
    std::fs::write(env.repo.join("keep.txt"), "x").unwrap();
    c.request(Op::WipeAllData).await.unwrap();
    until("closed", || cli.closed.load(Ordering::SeqCst).then_some(())).await;
    assert!(env.store().projects().unwrap().is_empty());
    assert!(env.store().workspaces().unwrap().is_empty());
    assert!(env.store().work_agents().unwrap().is_empty());
    assert!(!Path::new(&wt.path).exists());
    assert!(env.repo.join("keep.txt").exists() && env.repo.join(".git").exists());
}

#[tokio::test]
async fn work_clients_hear_about_changes() {
    let env = start_env(vec![]).await;
    let mut c = Client::connect_with_capabilities(&env.socket, "ui", vec![CAP_WORK.into()])
        .await
        .unwrap();
    let mut other = env.connect().await;
    env.project(&mut other).await;
    let pushed = tokio::time::timeout(WAIT, async {
        loop {
            if matches!(c.recv().await.unwrap(), ServerMessage::WorkChanged) {
                return;
            }
        }
    })
    .await;
    assert!(pushed.is_ok());
}

// ---- reports, lineage and restarts ----

fn caller(session: SessionId, depth: u32, mode: ApprovalMode) -> Caller {
    Caller {
        session,
        bot: BotId("default".into()),
        depth,
        workspace: None,
        mode,
    }
}

fn request(project: &str, text: &str) -> StartRequest {
    StartRequest {
        project: Some(project.into()),
        placement: WorkPlacement::Local,
        agent: spec(text),
    }
}

async fn new_chat(env: &Env, c: &mut Client) -> SessionId {
    match c
        .request(Op::StartChat {
            bot: None,
            text: "hello".into(),
            idempotency_key: TurnId::new().0,
            options: TurnOptions::default(),
            attachments: Vec::new(),
        })
        .await
        .unwrap()
    {
        ServerMessage::SessionCreated { session, .. } => {
            env.status(&session, SessionStatus::Idle).await;
            session
        }
        other => panic!("{other:?}"),
    }
}

fn reports(events: &[SessionEvent]) -> Vec<String> {
    user_texts(events)
        .into_iter()
        .filter(|t| t.starts_with("[Coding agent"))
        .collect()
}

#[tokio::test]
async fn a_chat_gets_one_report_per_turn() {
    // The first title request and turn of the chat, then the turns the reports start.
    let env = start_env(vec!["hi", "hi", "ok", "ok", "ok"]).await;
    let mut c = env.connect().await;
    let project = env.project(&mut c).await;
    let chat = new_chat(&env, &mut c).await;
    let host = env.daemon.work_host();
    let me = caller(chat.clone(), 0, ApprovalMode::Auto);
    let (_, agent) = host.start(&me, request(&project, "do it")).await.unwrap();
    assert_eq!(agent.parent, Some(chat.clone()));
    let cli = env.cli(0).await;
    cli.emit([text("All done."), AgentEvent::TurnCompleted])
        .await;
    let got = until("a report", || reports(&env.events(&chat)).first().cloned()).await;
    assert_eq!(
        got,
        format!(
            "[Coding agent \"do it\" ({}) finished]\nAll done.",
            agent.session
        )
    );
    assert!(env.store().work_reports().unwrap().is_empty());
    env.status(&chat, SessionStatus::Idle).await;

    // Only an agent the caller started can be read or steered.
    let (info, last) = host.read(&me, &agent.session).await.unwrap();
    assert_eq!(
        (info.session, last.as_str()),
        (agent.session.clone(), "All done.")
    );
    let stranger = caller(SessionId("else".into()), 0, ApprovalMode::Yolo);
    assert!(host.read(&stranger, &agent.session).await.is_err());
    assert!(host.stop(&stranger, &agent.session).await.is_err());

    host.send(&me, &agent.session, "again".into())
        .await
        .unwrap();
    until("second turn", || (cli.sends().len() == 2).then_some(())).await;
    cli.emit([AgentEvent::TurnFailed("boom".into())]).await;
    until("second report", || {
        (reports(&env.events(&chat)).len() == 2).then_some(())
    })
    .await;
    assert!(reports(&env.events(&chat))[1].contains("failed]\nboom"));
}

#[tokio::test]
async fn lineage_and_limits() {
    let env = start_env(vec![]).await;
    let mut c = env.connect().await;
    let project = env.project(&mut c).await;
    let top = env.agent(&mut c, "top").await;
    let top_cli = env.cli(0).await;
    let host = env.daemon.work_host();
    let token = top_cli.spec.mcp.clone().unwrap().env[0].1.clone();
    let me = env.daemon.caller_for_token(&token).unwrap();

    let err = |r: Result<(WorkspaceInfo, WorkAgentInfo), String>| r.unwrap_err();
    let mut lax = request(&project, "lax");
    lax.agent.mode = ApprovalMode::Auto;
    assert!(err(host.start(&me, lax).await).contains("laxer"));

    // The caller's own project when none is named.
    let mut mine = request(&project, "child");
    mine.project = None;
    let (_, child) = host.start(&me, mine).await.unwrap();
    let child_cli = env.cli(1).await;
    let token = child_cli.spec.mcp.clone().unwrap().env[0].1.clone();
    let grandchild_caller = env.daemon.caller_for_token(&token).unwrap();
    assert_eq!(grandchild_caller.depth, 2);
    assert!(err(host.start(&grandchild_caller, request(&project, "x")).await).contains("deep"));

    // The child's report reaches a running parent by steering it.
    child_cli
        .emit([text("child result"), AgentEvent::TurnCompleted])
        .await;
    until("steered report", || {
        (reports(&env.events(&top)).len() == 1).then_some(())
    })
    .await;
    assert_eq!(top_cli.sends()[1].1, Delivery::Steer);
    // And an idle one by starting a turn.
    top_cli.emit([AgentEvent::TurnCompleted]).await;
    env.status(&top, SessionStatus::Idle).await;
    host.send(&me, &child.session, "more".into()).await.unwrap();
    until("child again", || {
        (child_cli.sends().len() == 2).then_some(())
    })
    .await;
    child_cli.emit([AgentEvent::TurnCompleted]).await;
    until("new turn report", || {
        (top_cli.sends().len() == 3).then_some(())
    })
    .await;
    assert_eq!(top_cli.sends()[2].1, Delivery::Turn);

    for n in 1..MAX_CHILDREN {
        host.start(&me, request(&project, &format!("c{n}")))
            .await
            .unwrap();
    }
    assert!(err(host.start(&me, request(&project, "x")).await).contains("limit"));
    let other = caller(SessionId("chat-a".into()), 0, ApprovalMode::Ask);
    while env
        .daemon
        .work_host()
        .overview(&other)
        .await
        .unwrap()
        .agents
        .iter()
        .filter(|a| a.status == SessionStatus::Running)
        .count()
        < MAX_RUNNING
    {
        host.start(&other, request(&project, "more")).await.unwrap();
    }
    let third = caller(SessionId("chat-b".into()), 0, ApprovalMode::Ask);
    assert!(err(host.start(&third, request(&project, "x")).await).contains("working already"));
}

#[tokio::test]
async fn a_restart_fails_open_turns_and_reports_once() {
    let env = start_env(vec!["hi", "hi"]).await;
    let mut c = env.connect().await;
    let project = env.project(&mut c).await;
    let chat = new_chat(&env, &mut c).await;
    let me = caller(chat.clone(), 0, ApprovalMode::Auto);
    let (_, agent) = env
        .daemon
        .work_host()
        .start(&me, request(&project, "long job"))
        .await
        .unwrap();
    let s = agent.session;
    let cli = env.cli(0).await;
    cli.emit([
        AgentEvent::NativeId("n9".into()),
        AgentEvent::ToolStarted {
            call: "c".into(),
            tool: "bash".into(),
            args: json!({}),
        },
        AgentEvent::Permission {
            id: "p".into(),
            call: Some("c".into()),
            tool: "bash".into(),
            summary: "x".into(),
            session_approvable: false,
        },
        AgentEvent::Question(WorkQuestion {
            id: "q".into(),
            prompts: Vec::new(),
        }),
    ])
    .await;
    until("cards", || {
        (!env.snap(&s).pending_questions.is_empty()).then_some(())
    })
    .await;
    env.daemon.shutdown();
    env.daemon.close_agents().await;
    assert!(cli.closed.load(Ordering::SeqCst));

    let env2 = boot(env.dir.clone(), env.fake.clone(), vec!["noted", "noted"]);
    serve(&env2).await;
    let events = env2.events(&s);
    assert_eq!(failures(&events).len(), 1);
    assert!(failures(&events)[0].contains("daemon restarted"));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::ToolCallFinished { ok: false, .. }))
    );
    let snap = env2.snap(&s);
    assert!(snap.pending_approvals.is_empty() && snap.pending_questions.is_empty());
    until("report", || {
        (reports(&env2.events(&chat)).len() == 1).then_some(())
    })
    .await;
    env2.status(&chat, SessionStatus::Idle).await;

    // The conversation continues on the next message.
    let mut c = env2.connect().await;
    c.request(send(&s, "continue", "k")).await.unwrap();
    let again = env2.cli(1).await;
    assert_eq!(again.spec.resume.as_deref(), Some("n9"));

    // Another restart tells the chat about that turn, and not about the first one again.
    env2.daemon.shutdown();
    env2.daemon.close_agents().await;
    let env3 = boot(env.dir.clone(), env.fake.clone(), vec!["noted"]);
    serve(&env3).await;
    until("second report", || {
        (reports(&env3.events(&chat)).len() == 2).then_some(())
    })
    .await;
    assert!(env3.store().work_reports().unwrap().is_empty());
}
