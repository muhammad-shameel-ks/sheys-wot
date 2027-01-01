//! The adapter against a fake `claude` that replays streams recorded from 2.1.358 (trimmed).
//!
//! In a fixture, `> text` waits for a stdin line containing `text`, `!exit message` fails, and
//! every other line is printed. `crash`, `resume`, `resume-lost` and the tail of `interrupt`
//! are written by hand.
//!
//! `WOT_LIVE_AGENTS=1 cargo test -p wot-core work::claude -- --ignored` runs the installed CLI.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use tokio::sync::mpsc::Receiver;
use wot_protocol::TodoStatus;

use super::*;
use crate::tools::testutil::TempDir;
use AgentEvent as E;

const FAKE: &str = r##"#!/bin/sh
printf '%s\n' "$@" > "$0.args"
env > "$0.env"
trap 'echo stopped > "$0.term"; exit 143' TERM
u=none
while IFS= read -r line <&3; do
  case "$line" in
    '> '*)
      want=${line#> }
      while :; do
        IFS= read -r in || exit 0
        printf '%s\n' "$in" >> "$0.in"
        case "$in" in *'"uuid":"'*) u=${in#*'"uuid":"'}; u=${u%%'"'*} ;; esac
        case "$in" in *"$want"*) break ;; esac
      done ;;
    '!exit '*) echo "${line#!exit }" >&2; exit 1 ;;
    *) printf '%s\n' "$line" | sed "s/STEER/$u/" ;;
  esac
done 3< "$0.fixture"
while IFS= read -r in; do printf '%s\n' "$in" >> "$0.in"; done
"##;

struct Fake {
    dir: TempDir,
}

impl Fake {
    fn new(fixture: &str) -> Self {
        let dir = TempDir::new();
        let fake = Self { dir };
        std::fs::write(fake.file(""), FAKE).unwrap();
        std::fs::set_permissions(fake.file(""), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(fake.file(".fixture"), fixture).unwrap();
        fake
    }

    fn file(&self, suffix: &str) -> PathBuf {
        self.dir.path().join(format!("claude{suffix}"))
    }

    fn read(&self, suffix: &str) -> String {
        std::fs::read_to_string(self.file(suffix)).unwrap_or_default()
    }

    fn spec(&self, mode: ApprovalMode) -> OpenSpec {
        OpenSpec {
            command: self.file("").to_string_lossy().into_owned(),
            cwd: self.dir.path().to_owned(),
            options: AgentOptions {
                model: None,
                effort: None,
                mode,
            },
            resume: None,
            instructions: String::new(),
            mcp: None,
        }
    }

    async fn open(&self, spec: OpenSpec) -> Result<Opened, WorkError> {
        loop {
            match ClaudeCode.open(spec.clone()).await {
                // Another test forked while the script was still open for writing.
                Err(WorkError::Failed(e)) if e.contains("Text file busy") => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => return other,
            }
        }
    }

    /// Open in ask mode and send one message.
    async fn start(&self) -> (Arc<dyn AgentSession>, Receiver<E>) {
        let (session, events) = self.open(self.spec(ApprovalMode::Ask)).await.unwrap();
        session.send("go", &[], Delivery::Turn).await.unwrap();
        (session, events)
    }
}

fn ends_turn(event: &E) -> bool {
    matches!(
        event,
        E::TurnCompleted | E::TurnInterrupted | E::TurnFailed(_) | E::Exited(_)
    )
}

async fn next(events: &mut Receiver<E>) -> E {
    tokio::time::timeout(Duration::from_secs(20), events.recv())
        .await
        .expect("an event")
        .expect("an open session")
}

/// Everything up to the end of the turn, answering permissions with `decide`.
async fn turn(
    session: &Arc<dyn AgentSession>,
    events: &mut Receiver<E>,
    decide: impl Fn(&str) -> ApprovalDecision,
) -> Vec<E> {
    let mut seen = Vec::new();
    loop {
        let event = next(events).await;
        if let E::Permission { id, tool, .. } = &event {
            session.answer_permission(id, decide(tool)).await.unwrap();
        }
        let done = ends_turn(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

fn once(_: &str) -> ApprovalDecision {
    ApprovalDecision::ApproveOnce
}

fn said(events: &[E]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            E::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

/// The frames the CLI received.
fn received(fake: &Fake) -> Vec<Value> {
    fake.read(".in")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn answers(fake: &Fake) -> Vec<Value> {
    received(fake)
        .into_iter()
        .filter(|f| f["type"] == "control_response")
        .map(|f| f["response"]["response"].clone())
        .collect()
}

#[tokio::test]
async fn edits_show_diffs_and_ask_first() {
    let fake = Fake::new(include_str!("fixtures/edit.jsonl"));
    let (session, mut events) = fake.start().await;
    let seen = turn(&session, &mut events, once).await;

    assert_eq!(seen[0], E::NativeId("sess-1".into()));
    assert_eq!(seen.last(), Some(&E::TurnCompleted));
    assert!(said(&seen).contains("ok"));
    assert!(seen.contains(&E::TextDone));

    let tools: Vec<&str> = seen
        .iter()
        .filter_map(|e| match e {
            E::ToolStarted { tool, .. } => Some(tool.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(tools, ["write", "edit", "bash"]);
    let diffs: Vec<&str> = seen
        .iter()
        .filter_map(|e| match e {
            E::ToolFinished { ok: true, diff, .. } => Some(diff.as_str()),
            _ => None,
        })
        .collect();
    assert!(diffs[0].ends_with("+alpha\n"), "{diffs:?}");
    let marker = "\\ No newline at end of file\n";
    assert_eq!(
        diffs[1],
        format!("@@ -1,1 +1,1 @@\n-alpha\n{marker}+beta\n{marker}")
    );
    assert_eq!(diffs[2], "");

    let E::Permission {
        tool,
        summary,
        session_approvable,
        call,
        ..
    } = seen
        .iter()
        .find(|e| matches!(e, E::Permission { tool, .. } if tool == "edit"))
        .unwrap()
    else {
        unreachable!()
    };
    assert_eq!(tool, "edit");
    assert!(summary.starts_with("/work/note.txt\n@@"), "{summary}");
    assert!(summary.contains("-alpha") && summary.contains("+beta"));
    assert!(*session_approvable && call.is_some());

    let spent: Vec<_> = seen
        .iter()
        .filter_map(|e| match e {
            E::Usage(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(spent.len(), 1);
    assert_eq!(spent[0].output_tokens, 552);
    assert_eq!(spent[0].input_tokens, 8 + 111_858 + 24_251);
    assert_eq!(spent[0].cached_tokens, 111_858);
    assert_eq!(spent[0].cost_micro_usd, 6246);
    assert!(answers(&fake).iter().all(|a| a["behavior"] == "allow"
        && a["updatedInput"].is_object()
        && a.get("updatedPermissions").is_none()));
}

#[tokio::test]
async fn allow_for_session_and_deny() {
    let fake = Fake::new(include_str!("fixtures/approve.jsonl"));
    let (session, mut events) = fake.start().await;
    let seen = turn(&session, &mut events, |tool| {
        if tool == "bash" {
            ApprovalDecision::Deny
        } else {
            ApprovalDecision::ApproveForSession
        }
    })
    .await;

    assert!(seen.iter().any(
        |e| matches!(e, E::ToolFinished { ok: false, output, diff, .. }
        if output.contains("Not allowed") && diff.is_empty())
    ));
    let answers = answers(&fake);
    assert_eq!(answers[0]["behavior"], "allow");
    assert_eq!(
        answers[0]["updatedPermissions"],
        json!([{"type": "addRules", "rules": [{"toolName": "mcp__wotx__ping"}], "behavior": "allow", "destination": "session"}])
    );
    assert_eq!(answers[1]["behavior"], "deny");
    assert!(answers[1]["message"].is_string() && answers[1].get("interrupt").is_none());
    assert_eq!(
        session
            .answer_permission("req-1", ApprovalDecision::Deny)
            .await,
        Err(failed("that request is no longer open"))
    );
}

#[tokio::test]
async fn questions_are_answered_by_text() {
    let fake = Fake::new(include_str!("fixtures/question.jsonl"));
    let (session, mut events) = fake.start().await;
    let question = loop {
        match next(&mut events).await {
            E::Question(q) => break q,
            E::ToolStarted { .. } | E::Permission { .. } => panic!("only a question"),
            _ => {}
        }
    };
    assert_eq!(question.prompts.len(), 1);
    assert_eq!(question.prompts[0].header, "Color");
    assert_eq!(question.prompts[0].options[1].label, "Blue");
    assert!(!question.prompts[0].multiple);
    session
        .answer_question(&question.id, Some(vec![vec!["Blue".into()]]))
        .await
        .unwrap();
    let seen = turn(&session, &mut events, once).await;
    assert_eq!(said(&seen), "Blue.");
    assert_eq!(
        answers(&fake)[0]["updatedInput"]["answers"],
        json!({"Which color do you want?": "Blue"})
    );
}

#[tokio::test]
async fn a_plan_is_a_permission_and_the_mode_comes_back() {
    let fake = Fake::new(include_str!("fixtures/plan.jsonl"));
    let (session, mut events) = fake.open(fake.spec(ApprovalMode::Auto)).await.unwrap();
    session.send("go", &[], Delivery::Turn).await.unwrap();
    let seen = turn(&session, &mut events, once).await;
    assert!(seen.iter().any(
        |e| matches!(e, E::Permission { tool, summary, session_approvable: false, .. }
        if tool == "ExitPlanMode" && summary.contains("## Steps"))
    ));
    // The CLI dropped to its default mode on leaving the plan.
    let restore = json!({"subtype": "set_permission_mode", "mode": "acceptEdits"});
    for _ in 0..100 {
        if received(&fake).iter().any(|f| f["request"] == restore) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{:?}", received(&fake));
}

#[tokio::test]
async fn task_tools_become_the_todo_list() {
    let fake = Fake::new(include_str!("fixtures/todos.jsonl"));
    let (session, mut events) = fake.start().await;
    let seen = turn(&session, &mut events, once).await;
    let lists: Vec<_> = seen
        .iter()
        .filter_map(|e| match e {
            E::Todos(list) => Some(list),
            _ => None,
        })
        .collect();
    assert_eq!(lists.len(), 4);
    let last: Vec<_> = lists[3]
        .iter()
        .map(|t| (t.text.as_str(), t.status))
        .collect();
    assert_eq!(
        last,
        [
            ("Task 1", TodoStatus::Done),
            ("Task 2", TodoStatus::Pending)
        ]
    );
    assert!(
        !seen
            .iter()
            .any(|e| matches!(e, E::ToolStarted { tool, .. } if tool.starts_with("Task")))
    );
}

/// A child's events, with their parent.
fn children(events: &[E]) -> Vec<(&str, Option<&str>, &E)> {
    events
        .iter()
        .filter_map(|e| match e {
            E::Child {
                child,
                parent,
                event,
                ..
            } => Some((child.as_str(), parent.as_deref(), &**event)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn nested_sub_agents_are_children() {
    let fake = Fake::new(include_str!("fixtures/task.jsonl"));
    let (session, mut events) = fake.start().await;
    let seen = turn(&session, &mut events, once).await;
    assert_eq!(seen.last(), Some(&E::TurnCompleted));

    let E::ToolStarted { call: outer, .. } = &seen[1] else {
        panic!("{:?}", seen[1])
    };
    let children = children(&seen);
    let (inner, ..) = *children.iter().find(|(_, p, _)| p.is_some()).unwrap();
    for (child, parent, _) in &children {
        if *child == inner {
            assert_eq!(*parent, Some(outer.as_str()));
        } else {
            assert_eq!((*child, *parent), (outer.as_str(), None));
        }
    }
    // Each ends once, after its work: the inner one first.
    let ends: Vec<&str> = children
        .iter()
        .filter(|(.., e)| ends_turn(e))
        .map(|(c, ..)| *c)
        .collect();
    assert_eq!(ends, [inner, outer.as_str()]);
    assert!(
        children
            .iter()
            .any(|(c, _, e)| *c == inner
                && matches!(e, E::ToolStarted { tool, .. } if tool == "bash"))
    );
    // The sub-agent's permission request is the session's own.
    assert!(
        seen.iter()
            .any(|e| matches!(e, E::Permission { tool, .. } if tool == "bash"))
    );
    // The parent gets the report without the notes meant for the model.
    assert!(seen.iter().any(
        |e| matches!(e, E::ToolFinished { call, ok: true, output, .. }
        if call == outer && output.starts_with("The nested agent ran"))
    ));
}

#[tokio::test]
async fn a_turn_waits_for_background_sub_agents() {
    let fake = Fake::new(include_str!("fixtures/background.jsonl"));
    let (session, mut events) = fake.start().await;
    let seen = turn(&session, &mut events, once).await;
    let text = said(&seen);
    assert!(text.contains("launched"), "{text}");
    assert!(text.contains("The background agent finished"), "{text}");
    assert!(
        children(&seen)
            .iter()
            .any(|(.., e)| **e == E::TurnCompleted)
    );
    assert_eq!(seen.iter().filter(|e| ends_turn(e)).count(), 1);
    assert_eq!(seen.iter().filter(|e| matches!(e, E::Usage(_))).count(), 2);
}

#[tokio::test]
async fn interrupting_while_only_sub_agents_run_ends_the_turn() {
    // The recording up to the first `result`, after which the sub-agent is still working.
    let recording = include_str!("fixtures/background.jsonl");
    let first = recording.find("{\"type\":\"result\"").unwrap();
    let end = first + recording[first..].find('\n').unwrap();
    let fake = Fake::new(&format!("{}\n", &recording[..end]));
    let (session, mut events) = fake.start().await;
    while !matches!(next(&mut events).await, E::Usage(_)) {}
    session.interrupt().await.unwrap();
    let seen = turn(&session, &mut events, once).await;
    assert_eq!(seen.last(), Some(&E::TurnInterrupted));
    session.close().await;
    assert!(
        received(&fake)
            .iter()
            .any(|f| f["request"]["subtype"] == "stop_task")
    );
}

#[tokio::test]
async fn steering_joins_the_running_turn() {
    let fake = Fake::new(include_str!("fixtures/steer.jsonl"));
    let (session, mut events) = fake.open(fake.spec(ApprovalMode::Ask)).await.unwrap();
    assert_eq!(
        session.send("too early", &[], Delivery::Steer).await,
        Err(failed("no turn is running"))
    );
    session.send("go", &[], Delivery::Turn).await.unwrap();
    while !matches!(next(&mut events).await, E::ToolStarted { .. }) {}
    session
        .send("and BANANA", &[], Delivery::Steer)
        .await
        .unwrap();
    let seen = turn(&session, &mut events, once).await;
    assert!(said(&seen).contains("BANANA"));
    assert_eq!(seen.last(), Some(&E::TurnCompleted));
    let frames = received(&fake);
    let steer = frames.iter().find(|f| f["priority"] == "next").unwrap();
    assert_eq!(steer["uuid"].as_str().unwrap().len(), 36);
}

#[tokio::test]
async fn interrupting_withdraws_requests_and_drops_late_events() {
    let fake = Fake::new(include_str!("fixtures/interrupt.jsonl"));
    let (session, mut events) = fake.start().await;
    let id = loop {
        if let E::Permission { id, .. } = next(&mut events).await {
            break id;
        }
    };
    session.interrupt().await.unwrap();
    let seen = turn(&session, &mut events, once).await;
    assert_eq!(seen[0], E::Withdrawn { id });
    assert!(matches!(seen[1], E::ToolFinished { ok: false, .. }));
    assert_eq!(seen.last(), Some(&E::TurnInterrupted));

    // The fake now prints a straggler, which arrives between turns, then answers.
    tokio::time::sleep(Duration::from_millis(300)).await;
    session.send("say D", &[], Delivery::Turn).await.unwrap();
    let seen = turn(&session, &mut events, once).await;
    assert_eq!(said(&seen), "D");
    assert_eq!(seen.last(), Some(&E::TurnCompleted));
}

#[tokio::test]
async fn a_crash_closes_open_calls_and_reports_why() {
    let fake = Fake::new(include_str!("fixtures/crash.jsonl"));
    let (session, mut events) = fake.start().await;
    let seen = turn(&session, &mut events, once).await;
    assert!(matches!(
        seen[seen.len() - 2],
        E::ToolFinished { ok: false, .. }
    ));
    let E::Exited(why) = seen.last().unwrap() else {
        panic!("{seen:?}")
    };
    assert!(why.contains("exit code 1") && why.contains("boom"), "{why}");
    assert!(session.send("more", &[], Delivery::Turn).await.is_err());
    session.close().await;
}

#[tokio::test]
async fn a_conversation_that_is_gone_says_so() {
    let fake = Fake::new(include_str!("fixtures/resume-lost.jsonl"));
    let mut spec = fake.spec(ApprovalMode::Ask);
    spec.resume = Some("sess-0".into());
    assert!(matches!(fake.open(spec).await, Err(WorkError::ResumeLost)));
    assert!(fake.read(".args").contains("--resume\nsess-0"));
}

#[tokio::test]
async fn resumed_usage_is_not_counted_twice_and_settings_change_live() {
    let fake = Fake::new(include_str!("fixtures/resume.jsonl"));
    let mut spec = fake.spec(ApprovalMode::Ask);
    spec.resume = Some("sess-1".into());
    let (session, mut events) = fake.open(spec).await.unwrap();
    session.send("go", &[], Delivery::Turn).await.unwrap();
    let seen = turn(&session, &mut events, once).await;
    let spent = seen.iter().find_map(|e| match e {
        E::Usage(s) => Some(*s),
        _ => None,
    });
    let spent = spent.unwrap();
    assert_eq!((spent.output_tokens, spent.input_tokens), (4, 4 + 500 + 10));
    assert_eq!(spent.cost_micro_usd, 500);

    let mut options = AgentOptions {
        model: Some("opus".into()),
        effort: Some(EffortChoice::Max),
        mode: ApprovalMode::Yolo,
    };
    assert!(matches!(
        session.configure(&options).await,
        Err(WorkError::Unsupported(_))
    ));
    options.mode = ApprovalMode::Auto;
    assert_eq!(
        session.configure(&options).await,
        Err(failed("not allowed here"))
    );
    let requests: Vec<Value> = received(&fake)
        .iter()
        .filter(|f| {
            f["request_id"]
                .as_str()
                .is_some_and(|i| i.starts_with("wot-"))
        })
        .map(|f| f["request"].clone())
        .collect();
    assert_eq!(
        requests,
        [
            json!({"subtype": "set_model", "model": "opus"}),
            json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "max"}}),
            json!({"subtype": "set_permission_mode", "mode": "acceptEdits"}),
        ]
    );
}

#[tokio::test]
async fn image_attachments_go_inline_and_others_stay_in_the_note() {
    let fake = Fake::new(
        "> initialize\n{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"init\"}}\n",
    );
    let (session, _events) = fake.open(fake.spec(ApprovalMode::Ask)).await.unwrap();
    let png = fake.dir.path().join("pic.png");
    let bytes = [137u8, 80, 78, 71, 13, 10, 26, 10];
    std::fs::write(&png, bytes).unwrap();
    let note = fake.dir.path().join("doc.txt");
    std::fs::write(&note, "hello").unwrap();
    let attachments = [
        Attachment {
            name: "pic.png".into(),
            mime: "image/png".into(),
            size: bytes.len() as u64,
            path: png.to_string_lossy().into_owned(),
        },
        Attachment {
            name: "doc.txt".into(),
            mime: "text/plain".into(),
            size: 5,
            path: note.to_string_lossy().into_owned(),
        },
        Attachment {
            name: "huge.png".into(),
            mime: "image/png".into(),
            size: MediaKind::Image.inline_cap() + 1,
            path: "/not/read.png".into(),
        },
    ];
    session
        .send("look", &attachments, Delivery::Turn)
        .await
        .unwrap();

    let frame = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(frame) = received(&fake).into_iter().find(|f| f["type"] == "user") {
                return frame;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the message reached the CLI");
    let blocks = frame["message"]["content"].as_array().unwrap();
    // Only the small image is sent inline; every attachment is named in the note.
    assert_eq!(blocks.len(), 2);
    let text = blocks[0]["text"].as_str().unwrap();
    assert!(text.starts_with("look\n\n[Attached files:"), "{text}");
    for expected in [
        "pic.png (image/png, 8 B): ",
        "doc.txt (text/plain, 5 B): ",
        "huge.png (image/png, 5.0 MB): ",
    ] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    assert_eq!(
        blocks[1],
        json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": "image/png",
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
            },
        })
    );
    session.close().await;
}

#[tokio::test]
async fn launch_keeps_secrets_out_and_closing_stops_the_cli() {
    let fake = Fake::new(
        "> initialize\n{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"init\"}}\n",
    );
    let mut spec = fake.spec(ApprovalMode::Yolo);
    spec.options.model = Some("haiku".into());
    spec.options.effort = Some(EffortChoice::Minimal);
    spec.instructions = "be brief".into();
    spec.mcp = Some(McpCommand {
        name: "wot".into(),
        command: "/bin/wot".into(),
        args: vec!["work-mcp".into()],
        env: vec![("WOT_TOKEN".into(), "agent-token".into())],
    });
    let (session, _events) = fake.open(spec).await.unwrap();

    let args = fake.read(".args");
    for expected in [
        "--permission-prompt-tool\nstdio",
        "--permission-mode\nbypassPermissions",
        "--allow-dangerously-skip-permissions",
        "--model\nhaiku",
        "--effort\nlow",
        "--allowedTools=mcp__wot",
    ] {
        assert!(args.contains(expected), "{expected} in {args}");
    }
    assert!(!args.contains("agent-token") && !args.contains("--strict-mcp-config"));
    let env = fake.read(".env");
    for key in ["ANTHROPIC_API_KEY=", "CLAUDECODE=", "agent-token"] {
        assert!(!env.contains(key), "{key} leaked");
    }

    let after = |flag: &str| {
        let mut lines = args.lines().skip_while(|l| *l != flag);
        PathBuf::from(lines.nth(1).unwrap())
    };
    let config = after("--mcp-config");
    let mode = std::fs::metadata(&config).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let config_text: Value =
        serde_json::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    assert_eq!(
        config_text["mcpServers"]["wot"]["env"]["WOT_TOKEN"],
        "agent-token"
    );
    assert_eq!(
        std::fs::read_to_string(after("--append-system-prompt-file")).unwrap(),
        "be brief"
    );

    session.close().await;
    assert_eq!(fake.read(".term"), "stopped\n");
    assert!(!config.exists());
}

/// The installed CLI: a turn with a permission, a steer, and picking the conversation up again.
#[tokio::test]
#[ignore = "runs the installed claude with its own sign-in"]
async fn live_claude() {
    if std::env::var_os("WOT_LIVE_AGENTS").is_none() {
        return;
    }
    let dir = TempDir::new();
    let mut spec = OpenSpec {
        command: crate::user_path::find("claude")
            .expect("claude on PATH")
            .to_string_lossy()
            .into_owned(),
        cwd: dir.path().to_owned(),
        options: AgentOptions {
            model: Some("haiku".into()),
            effort: Some(EffortChoice::Low),
            mode: ApprovalMode::Ask,
        },
        resume: None,
        instructions: "The codeword is ZEBRA.".into(),
        mcp: None,
    };
    let (session, mut events) = ClaudeCode.open(spec.clone()).await.unwrap();
    session
        .send(
            "Use Write to create note.txt containing alpha, then reply with the codeword.",
            &[],
            Delivery::Turn,
        )
        .await
        .unwrap();
    session
        .send("Also end with the word BANANA.", &[], Delivery::Steer)
        .await
        .unwrap();
    let seen = turn(&session, &mut events, once).await;
    assert_eq!(seen.last(), Some(&E::TurnCompleted), "{seen:?}");
    assert!(seen.iter().any(|e| matches!(e, E::Permission { .. })));
    assert!(
        said(&seen).contains("ZEBRA") && said(&seen).contains("BANANA"),
        "{seen:?}"
    );
    assert!(seen.iter().any(|e| matches!(e, E::Usage(_))));
    assert!(dir.path().join("note.txt").exists());
    let id = seen
        .iter()
        .find_map(|e| match e {
            E::NativeId(id) => Some(id.clone()),
            _ => None,
        })
        .unwrap();
    session.close().await;

    spec.resume = Some(id);
    let (session, mut events) = ClaudeCode.open(spec.clone()).await.unwrap();
    session
        .send("What did the file contain? One word.", &[], Delivery::Turn)
        .await
        .unwrap();
    let seen = turn(&session, &mut events, once).await;
    assert!(said(&seen).to_lowercase().contains("alpha"), "{seen:?}");
    session
        .send("Run `sleep 40` with Bash.", &[], Delivery::Turn)
        .await
        .unwrap();
    loop {
        match next(&mut events).await {
            E::ToolStarted { .. } => break,
            e if ends_turn(&e) => panic!("{e:?}"),
            _ => {}
        }
    }
    session.interrupt().await.unwrap();
    let seen = turn(&session, &mut events, once).await;
    assert_eq!(seen.last(), Some(&E::TurnInterrupted), "{seen:?}");
    session.close().await;

    spec.resume = Some("00000000-0000-4000-8000-000000000000".into());
    assert!(matches!(
        ClaudeCode.open(spec).await,
        Err(WorkError::ResumeLost)
    ));
}
