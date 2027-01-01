use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use wot_core::journal::Journal;
use wot_core::memory::MemoryStore;
use wot_core::settings::Settings;
use wot_core::store::Store;
use wot_core::testing::ScriptedLlm;
use wot_protocol::*;

use super::context::context_usage;
use super::*;
use crate::daemon::OpError;
use crate::{Daemon, FixedProvider};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("wot-inspect-{tag}-{}", TurnId::new().0));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn test_daemon(settings: Settings) -> (Arc<Daemon>, Arc<Journal>, TmpDir) {
    let root = TmpDir::new("d");
    std::fs::create_dir_all(root.path().join("bots")).unwrap();
    let journal = Arc::new(Journal::new(Store::open_in_memory().unwrap()));
    let daemon = Daemon::new(
        journal.clone(),
        Arc::new(FixedProvider(ScriptedLlm::new(vec![]))),
        move || settings.clone(),
        root.path().join("bots"),
        Arc::new(MemoryStore::open_in_memory().unwrap()),
    );
    (daemon, journal, root)
}

fn fake_seam(dir: PathBuf, base: Option<String>, changes: Result<WorkChanges, String>) -> Seam {
    let target_dir = dir;
    let target_base = base;
    Seam {
        target: Arc::new(move |_daemon, _target| {
            let dir = target_dir.clone();
            Box::pin(async move { Ok(TargetInfo { dir }) })
        }),
        base: Arc::new(move |_daemon, _id| {
            let base = target_base.clone();
            Box::pin(async move { Ok(base) })
        }),
        changes: Arc::new(move |_dir, _base| {
            let result = changes.clone();
            Box::pin(async move { result })
        }),
    }
}

fn path_target() -> WorkTarget {
    WorkTarget::Session {
        id: SessionId::new(),
    }
}

async fn request(daemon: &Arc<Daemon>, seam: &Seam, op: Op) -> Result<ServerMessage, OpError> {
    handle_with(daemon, &ReqId("req".into()), op, seam).await
}

fn append(journal: &Journal, session: &SessionId, event: SessionEvent) {
    journal.append(session, &event, None).unwrap();
}

fn assert_adds_up(usage: &ContextUsage) {
    let sum: u64 = usage.parts.iter().map(|p| p.tokens).sum();
    assert_eq!(sum, usage.used, "parts {usage:?} must sum to used");
    for pair in usage.parts.windows(2) {
        assert!(
            pair[0].tokens >= pair[1].tokens,
            "parts largest first: {usage:?}"
        );
    }
}

#[tokio::test]
async fn work_changes_empty_for_a_non_git_folder_and_uses_the_workspace_base() {
    let (daemon, _journal, root) = test_daemon(Settings::default());
    let dir = root.path().join("plain");
    std::fs::create_dir_all(&dir).unwrap();
    let seam = fake_seam(
        dir.clone(),
        Some("main".into()),
        Err("must not be called".into()),
    );
    let reply = request(
        &daemon,
        &seam,
        Op::GetWorkChanges {
            target: path_target(),
        },
    )
    .await
    .unwrap();
    match reply {
        ServerMessage::WorkChanges { changes, .. } => {
            assert!(changes.files.is_empty());
            assert!(!changes.truncated);
        }
        other => panic!("unexpected {other:?}"),
    }

    // A `.git` entry makes it a repository and passes the workspace base through.
    let git_dir = root.path().join("repo");
    std::fs::create_dir_all(git_dir.join(".git")).unwrap();
    let expected = WorkChanges {
        files: vec![WorkChange {
            path: "a.txt".into(),
            old_path: None,
            status: "modified".into(),
            added: 1,
            removed: 0,
            diff: "@@ -0,0 +1 @@\n+a".into(),
        }],
        truncated: false,
    };
    type Seen = Arc<Mutex<Option<(PathBuf, Option<String>)>>>;
    let seen: Seen = Arc::new(Mutex::new(None));
    let seen2 = seen.clone();
    let changes = expected.clone();
    let d = git_dir.clone();
    let custom = Seam {
        target: Arc::new(move |_daemon, _target| {
            let dir = d.clone();
            Box::pin(async move { Ok(TargetInfo { dir }) })
        }),
        base: Arc::new(|_daemon, _id| Box::pin(async move { Ok(Some("origin/main".into())) })),
        changes: Arc::new(move |dir, base| {
            *seen2.lock().unwrap() = Some((dir, base));
            let changes = changes.clone();
            Box::pin(async move { Ok(changes) })
        }),
    };
    let reply = request(
        &daemon,
        &custom,
        Op::GetWorkChanges {
            target: WorkTarget::Workspace { id: "w1".into() },
        },
    )
    .await
    .unwrap();
    match reply {
        ServerMessage::WorkChanges { changes, .. } => assert_eq!(changes, expected),
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        *seen.lock().unwrap(),
        Some((git_dir, Some("origin/main".into())))
    );
}

#[tokio::test]
async fn list_files_walks_bounded_and_ranks_name_before_path() {
    let (daemon, _journal, root) = test_daemon(Settings::default());
    let dir = root.path().join("proj");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("node_modules")).unwrap();
    std::fs::create_dir_all(dir.join("target")).unwrap();
    std::fs::create_dir_all(dir.join(".hidden")).unwrap();
    std::fs::create_dir_all(dir.join("foo")).unwrap();
    std::fs::create_dir_all(dir.join("zzz")).unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
    std::fs::write(dir.join("README.md"), "hi").unwrap();
    std::fs::write(dir.join("node_modules/x.js"), "x").unwrap();
    std::fs::write(dir.join("target/y.txt"), "y").unwrap();
    std::fs::write(dir.join(".hidden/z.txt"), "z").unwrap();
    std::fs::write(dir.join("foo/bar.txt"), "bar").unwrap();
    std::fs::write(dir.join("zzz/foo.txt"), "foo").unwrap();
    #[cfg(unix)]
    {
        let outside = root.path().join("outside.txt");
        std::fs::write(&outside, "secret").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(root.path(), dir.join("linked_dir")).unwrap();
    }
    let seam = fake_seam(dir.clone(), None, Ok(WorkChanges::default()));

    let all = match request(
        &daemon,
        &seam,
        Op::ListFiles {
            target: path_target(),
            query: String::new(),
        },
    )
    .await
    .unwrap()
    {
        ServerMessage::WorkFiles {
            files, truncated, ..
        } => {
            assert!(!truncated);
            files
        }
        other => panic!("unexpected {other:?}"),
    };
    assert!(all.contains(&"src/main.rs".into()));
    assert!(all.contains(&"README.md".into()));
    assert!(!all.iter().any(|p| p.starts_with("node_modules/")));
    assert!(!all.iter().any(|p| p.starts_with("target/")));
    assert!(!all.iter().any(|p| p.starts_with(".hidden/")));
    assert!(!all.iter().any(|p| p.starts_with("linked_dir/")));
    #[cfg(unix)]
    assert!(!all.iter().any(|p| p == "link.txt"));

    let ranked = match request(
        &daemon,
        &seam,
        Op::ListFiles {
            target: path_target(),
            query: "foo".into(),
        },
    )
    .await
    .unwrap()
    {
        ServerMessage::WorkFiles { files, .. } => files,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(
        ranked,
        vec!["zzz/foo.txt".to_owned(), "foo/bar.txt".to_owned()]
    );

    let named = match request(
        &daemon,
        &seam,
        Op::ListFiles {
            target: path_target(),
            query: "main".into(),
        },
    )
    .await
    .unwrap()
    {
        ServerMessage::WorkFiles { files, .. } => files,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(named.first().map(String::as_str), Some("src/main.rs"));
}

#[tokio::test]
async fn list_files_caps_results_and_uses_git_when_it_is_a_repository() {
    let (daemon, _journal, root) = test_daemon(Settings::default());
    let many = root.path().join("many");
    std::fs::create_dir_all(&many).unwrap();
    for i in 0..205 {
        std::fs::write(many.join(format!("f{i:03}.txt")), "x").unwrap();
    }
    let seam = fake_seam(many, None, Ok(WorkChanges::default()));
    let reply = request(
        &daemon,
        &seam,
        Op::ListFiles {
            target: path_target(),
            query: String::new(),
        },
    )
    .await
    .unwrap();
    match reply {
        ServerMessage::WorkFiles {
            files, truncated, ..
        } => {
            assert_eq!(files.len(), 200);
            assert!(truncated);
        }
        other => panic!("unexpected {other:?}"),
    }

    let repo = root.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let status = std::process::Command::new("git")
        .args(["init", "-q"])
        .arg(&repo)
        .status()
        .expect("git must be installed");
    assert!(status.success());
    std::fs::write(repo.join(".gitignore"), "ignored.txt\n").unwrap();
    std::fs::write(repo.join("tracked.txt"), "t").unwrap();
    std::fs::write(repo.join("untracked.txt"), "u").unwrap();
    std::fs::write(repo.join("ignored.txt"), "i").unwrap();
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["add", "tracked.txt", ".gitignore"])
        .status()
        .unwrap();
    assert!(status.success());
    let seam = fake_seam(repo, None, Ok(WorkChanges::default()));
    let files = match request(
        &daemon,
        &seam,
        Op::ListFiles {
            target: path_target(),
            query: String::new(),
        },
    )
    .await
    .unwrap()
    {
        ServerMessage::WorkFiles { files, .. } => files,
        other => panic!("unexpected {other:?}"),
    };
    assert!(files.contains(&".gitignore".into()));
    assert!(files.contains(&"tracked.txt".into()));
    assert!(files.contains(&"untracked.txt".into()));
    assert!(!files.contains(&"ignored.txt".into()));
}

#[tokio::test]
async fn read_file_bounds_text_marks_binary_and_refuses_escapes() {
    let (daemon, _journal, root) = test_daemon(Settings::default());
    let dir = root.path().join("ws");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("hello.txt"), "hello\nworld").unwrap();
    std::fs::write(dir.join("binary.bin"), [0u8, 1, 2, 3]).unwrap();
    std::fs::write(dir.join("bad.bin"), [0xffu8, 0xfe, 0xfd]).unwrap();
    std::fs::write(dir.join("large.txt"), "a".repeat(600 * 1024)).unwrap();
    let outside = root.path().join("outside.txt");
    std::fs::write(&outside, "outside").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, dir.join("escape.txt")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("hello.txt"), dir.join("inside_link.txt")).unwrap();
    let seam = fake_seam(dir.clone(), None, Ok(WorkChanges::default()));

    let ok = |path: &str| {
        let daemon = daemon.clone();
        let seam = seam.clone();
        let path = path.to_owned();
        async move {
            request(
                &daemon,
                &seam,
                Op::ReadFile {
                    target: path_target(),
                    path,
                },
            )
            .await
        }
    };
    match ok("hello.txt").await.unwrap() {
        ServerMessage::WorkFile {
            path,
            text,
            size,
            truncated,
            ..
        } => {
            assert_eq!(path, "hello.txt");
            assert_eq!(text.as_deref(), Some("hello\nworld"));
            assert_eq!(size, 11);
            assert!(!truncated);
        }
        other => panic!("unexpected {other:?}"),
    }
    match ok("binary.bin").await.unwrap() {
        ServerMessage::WorkFile { text, .. } => assert_eq!(text, None),
        other => panic!("unexpected {other:?}"),
    }
    match ok("bad.bin").await.unwrap() {
        ServerMessage::WorkFile { text, .. } => assert_eq!(text, None),
        other => panic!("unexpected {other:?}"),
    }
    match ok("large.txt").await.unwrap() {
        ServerMessage::WorkFile {
            text,
            size,
            truncated,
            ..
        } => {
            assert!(truncated);
            assert_eq!(size, 600 * 1024);
            assert_eq!(text.as_deref().map(str::len), Some(512 * 1024));
        }
        other => panic!("unexpected {other:?}"),
    }
    #[cfg(unix)]
    match ok("inside_link.txt").await.unwrap() {
        ServerMessage::WorkFile { text, .. } => {
            assert_eq!(text.as_deref(), Some("hello\nworld"))
        }
        other => panic!("unexpected {other:?}"),
    }
    for bad in [
        "../outside.txt",
        "sub/../../outside.txt",
        "/etc/passwd",
        "sub",
    ] {
        assert!(ok(bad).await.is_err(), "{bad} must be refused");
    }
    #[cfg(unix)]
    assert!(ok("escape.txt").await.is_err());

    // The vault is refused even when the target directory itself is the vault.
    let vault = daemon.vault.dir().to_path_buf();
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::write(vault.join("vault.key"), "secret").unwrap();
    let vault_seam = fake_seam(vault, None, Ok(WorkChanges::default()));
    let reply = request(
        &daemon,
        &vault_seam,
        Op::ReadFile {
            target: path_target(),
            path: "vault.key".into(),
        },
    )
    .await;
    assert!(reply.is_err());
}

#[tokio::test]
async fn list_media_collects_attached_and_tool_media_newest_first_without_duplicates() {
    let (daemon, journal, root) = test_daemon(Settings::default());
    let dir = root.path().join("ws");
    std::fs::create_dir_all(dir.join("attachments")).unwrap();
    let png = b"\x89PNG\r\n\x1a\n1234";
    let old = dir.join("attachments/old.png");
    std::fs::write(&old, png).unwrap();
    for name in ["new.png", "fail.png"] {
        std::fs::write(dir.join(name), png).unwrap();
    }
    std::fs::write(dir.join("doc.pdf"), b"%PDF-1.4 hello").unwrap();
    std::fs::write(dir.join("song.mp3"), b"ID3 fake audio").unwrap();
    std::fs::write(dir.join("clip.mp4"), b"fake video bytes").unwrap();
    std::fs::write(dir.join("note.txt"), b"plain text").unwrap();
    let outside = root.path().join("outside.png");
    std::fs::write(&outside, png).unwrap();

    let session = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(dir.to_string_lossy().as_ref()),
        )
        .unwrap();
    let turn = TurnId::new();
    append(
        &journal,
        &session,
        SessionEvent::UserMessage {
            turn: turn.clone(),
            text: "look".into(),
            attachments: vec![Attachment {
                name: "old.png".into(),
                mime: "image/png".into(),
                size: png.len() as u64,
                path: old.to_string_lossy().into_owned(),
            }],
        },
    );
    let call = |id: &str, tool: &str, path: &str, ok: bool| {
        append(
            &journal,
            &session,
            SessionEvent::ToolCallStarted {
                turn: turn.clone(),
                call: ToolCallId(id.into()),
                tool: tool.into(),
                args: serde_json::json!({ "path": path }),
            },
        );
        append(
            &journal,
            &session,
            SessionEvent::ToolCallFinished {
                turn: turn.clone(),
                call: ToolCallId(id.into()),
                ok,
                output: String::new(),
                diff: String::new(),
            },
        );
    };
    call("c1", "write", "new.png", true);
    call("c2", "edit", "doc.pdf", true);
    call("c3", "edit", "new.png", true);
    call("c4", "write", "song.mp3", true);
    call("c5", "write", "clip.mp4", true);
    call("c6", "write", "note.txt", true);
    call("c7", "write", "missing.png", true);
    call("c8", "edit", &outside.to_string_lossy(), true);
    call("c9", "write", "fail.png", false);

    let seam = fake_seam(dir.clone(), None, Ok(WorkChanges::default()));
    let media = match request(
        &daemon,
        &seam,
        Op::ListMedia {
            session: session.clone(),
        },
    )
    .await
    .unwrap()
    {
        ServerMessage::Media { media, .. } => media,
        other => panic!("unexpected {other:?}"),
    };
    let names: Vec<&str> = media.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["clip.mp4", "song.mp3", "new.png", "doc.pdf", "old.png"]
    );
    assert_eq!(media[0].mime, "video/mp4");
    assert_eq!(media[1].mime, "audio/mpeg");
    assert_eq!(media[2].mime, "image/png");
    assert_eq!(media[3].mime, "application/pdf");
    assert_eq!(media[4].mime, "image/png");

    // Unknown session is an error, not an empty list.
    assert!(
        request(
            &daemon,
            &seam,
            Op::ListMedia {
                session: SessionId::new()
            }
        )
        .await
        .is_err()
    );

    // At most 200, newest first.
    let many_dir = root.path().join("many");
    std::fs::create_dir_all(&many_dir).unwrap();
    let many = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(many_dir.to_string_lossy().as_ref()),
        )
        .unwrap();
    let t2 = TurnId::new();
    for i in 0..205 {
        let name = format!("m{i:03}.png");
        std::fs::write(many_dir.join(&name), png).unwrap();
        append(
            &journal,
            &many,
            SessionEvent::ToolCallStarted {
                turn: t2.clone(),
                call: ToolCallId(format!("c{i}")),
                tool: "write".into(),
                args: serde_json::json!({ "path": name }),
            },
        );
        append(
            &journal,
            &many,
            SessionEvent::ToolCallFinished {
                turn: t2.clone(),
                call: ToolCallId(format!("c{i}")),
                ok: true,
                output: String::new(),
                diff: String::new(),
            },
        );
    }
    let many_seam = fake_seam(many_dir, None, Ok(WorkChanges::default()));
    let media = match request(&daemon, &many_seam, Op::ListMedia { session: many })
        .await
        .unwrap()
    {
        ServerMessage::Media { media, .. } => media,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(media.len(), 200);
    assert_eq!(media[0].name, "m204.png");
    assert_eq!(media[199].name, "m005.png");
}

#[test]
fn context_empty_wot_has_setup_parts_that_add_up() {
    let (daemon, journal, root) = test_daemon(Settings::default());
    let ws = root.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let session = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(ws.to_string_lossy().as_ref()),
        )
        .unwrap();
    let usage = context_usage(&daemon, session).unwrap();
    assert_adds_up(&usage);
    assert!(usage.used > 0);
    assert!(usage.steps.is_empty());
    assert!(usage.window.is_some());
    assert!(usage.compact_at.is_some());
    assert!(usage.parts.iter().any(|p| p.key == "system" && p.setup));
    assert!(usage.parts.iter().any(|p| p.key == "tools" && p.setup));
}

#[test]
fn context_scales_to_reported_usage_and_reports_steps() {
    let (daemon, journal, root) = test_daemon(Settings::default());
    let ws = root.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let session = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(ws.to_string_lossy().as_ref()),
        )
        .unwrap();
    let turn = TurnId::new();
    append(
        &journal,
        &session,
        SessionEvent::UserMessage {
            turn: turn.clone(),
            text: "hello world secret text".into(),
            attachments: Vec::new(),
        },
    );
    append(
        &journal,
        &session,
        SessionEvent::AssistantTextDelta {
            turn: turn.clone(),
            text: "hi".into(),
        },
    );
    append(
        &journal,
        &session,
        SessionEvent::Usage {
            turn,
            spend: Spend {
                input_tokens: 12_345,
                output_tokens: 100,
                cached_tokens: 5_000,
                cost_micro_usd: 0,
            },
        },
    );
    let usage = context_usage(&daemon, session).unwrap();
    assert_adds_up(&usage);
    assert_eq!(usage.used, 12_345);
    assert!(!usage.estimated);
    assert_eq!(usage.steps.len(), 1);
    let step = &usage.steps[0];
    assert_eq!(step.total, 12_345);
    assert_eq!(step.added, 12_345);
    assert_eq!(step.cached, 5_000);
    assert!(!step.key.is_empty());
    let cache = usage.cache_hit.unwrap();
    assert!((cache - 5000.0 / 12345.0 * 100.0).abs() < 0.01);
    assert!(
        !serde_json::to_string(&usage)
            .unwrap()
            .contains("secret text")
    );
}

#[test]
fn context_is_read_only_for_the_frozen_prompt_and_cache() {
    let (daemon, journal, root) = test_daemon(Settings::default());
    let ws = root.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let session = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(ws.to_string_lossy().as_ref()),
        )
        .unwrap();
    let snapshots = journal.store().snapshot_calls_for_test();
    let _ = context_usage(&daemon, session.clone()).unwrap();
    assert_eq!(journal.store().snapshot_calls_for_test(), snapshots);

    let memory_dir = root.path().join("bots/default/memory");
    std::fs::create_dir_all(&memory_dir).unwrap();
    std::fs::write(memory_dir.join("MEMORY.md"), "NEW_FACT_ONE").unwrap();
    let bot = BotId("default".into());
    let prompt = daemon.system_prompt(&bot, &session);
    assert!(prompt.contains("NEW_FACT_ONE"));

    std::fs::write(memory_dir.join("MEMORY.md"), "LATER_FACT_TWO").unwrap();
    let _ = context_usage(&daemon, session.clone()).unwrap();
    let again = daemon.system_prompt(&bot, &session);
    assert!(again.contains("NEW_FACT_ONE"));
    assert!(!again.contains("LATER_FACT_TWO"));
}

#[test]
fn context_ignores_rewound_and_pre_compaction_history() {
    let (daemon, journal, root) = test_daemon(Settings::default());
    let ws = root.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let session = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(ws.to_string_lossy().as_ref()),
        )
        .unwrap();
    let t1 = TurnId::new();
    append(
        &journal,
        &session,
        SessionEvent::UserMessage {
            turn: t1.clone(),
            text: "x".repeat(20_000),
            attachments: Vec::new(),
        },
    );
    append(
        &journal,
        &session,
        SessionEvent::AssistantTextDelta {
            turn: t1,
            text: "y".repeat(20_000),
        },
    );
    append(
        &journal,
        &session,
        SessionEvent::Usage {
            turn: TurnId::new(),
            spend: Spend {
                input_tokens: 9_999,
                output_tokens: 1,
                cached_tokens: 0,
                cost_micro_usd: 0,
            },
        },
    );
    append(&journal, &session, SessionEvent::Rewound { to_seq: 1 });
    let t2 = TurnId::new();
    append(
        &journal,
        &session,
        SessionEvent::UserMessage {
            turn: t2,
            text: "edited".into(),
            attachments: Vec::new(),
        },
    );
    let rewound = context_usage(&daemon, session.clone()).unwrap();
    assert_adds_up(&rewound);
    assert!(rewound.steps.is_empty(), "rewound usage is not active");
    assert_ne!(rewound.used, 9_999);

    let compacted_session = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(ws.to_string_lossy().as_ref()),
        )
        .unwrap();
    let t3 = TurnId::new();
    append(
        &journal,
        &compacted_session,
        SessionEvent::UserMessage {
            turn: t3.clone(),
            text: "old".into(),
            attachments: Vec::new(),
        },
    );
    append(
        &journal,
        &compacted_session,
        SessionEvent::Usage {
            turn: t3.clone(),
            spend: Spend {
                input_tokens: 9_999,
                output_tokens: 0,
                cached_tokens: 0,
                cost_micro_usd: 0,
            },
        },
    );
    append(
        &journal,
        &compacted_session,
        SessionEvent::Compacted {
            method: CompactMethod::Summary,
            summary: "compact summary".into(),
            first_kept_seq: 1,
            tokens_before: 9_999,
            tokens_after: 20,
            files_read: Vec::new(),
            files_modified: Vec::new(),
            frames: Vec::new(),
            archive: String::new(),
            saved_memories: 0,
            focus: None,
            manual: false,
        },
    );
    append(
        &journal,
        &compacted_session,
        SessionEvent::UserMessage {
            turn: TurnId::new(),
            text: "after".into(),
            attachments: Vec::new(),
        },
    );
    let compacted = context_usage(&daemon, compacted_session.clone()).unwrap();
    assert_adds_up(&compacted);
    assert!(compacted.parts.iter().any(|p| p.key == "summary"));
    assert_ne!(compacted.used, 9_999);

    append(
        &journal,
        &compacted_session,
        SessionEvent::Usage {
            turn: TurnId::new(),
            spend: Spend {
                input_tokens: 5_000,
                output_tokens: 10,
                cached_tokens: 2_000,
                cost_micro_usd: 0,
            },
        },
    );
    let reported = context_usage(&daemon, compacted_session).unwrap();
    assert_adds_up(&reported);
    assert_eq!(reported.used, 5_000);
}

#[test]
fn context_steps_keep_only_the_last_hundred() {
    let (daemon, journal, root) = test_daemon(Settings::default());
    let ws = root.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let session = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(ws.to_string_lossy().as_ref()),
        )
        .unwrap();
    append(
        &journal,
        &session,
        SessionEvent::UserMessage {
            turn: TurnId::new(),
            text: "start".into(),
            attachments: Vec::new(),
        },
    );
    for i in 1..=105u64 {
        append(
            &journal,
            &session,
            SessionEvent::Usage {
                turn: TurnId::new(),
                spend: Spend {
                    input_tokens: i * 100,
                    output_tokens: 0,
                    cached_tokens: 0,
                    cost_micro_usd: 0,
                },
            },
        );
    }
    let usage = context_usage(&daemon, session).unwrap();
    assert_adds_up(&usage);
    assert_eq!(usage.steps.len(), 100);
    assert_eq!(usage.steps.first().unwrap().total, 600);
    assert_eq!(usage.steps.first().unwrap().added, 100);
    assert_eq!(usage.steps.last().unwrap().total, 10_500);
}

#[test]
fn context_coding_agent_uses_reported_total_and_other_for_the_rest() {
    let (daemon, journal, root) = test_daemon(Settings::default());
    let ws = root.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let session = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(ws.to_string_lossy().as_ref()),
        )
        .unwrap();
    journal
        .store()
        .set_session_kind(&session, KIND_WORK)
        .unwrap();
    let turn = TurnId::new();
    append(
        &journal,
        &session,
        SessionEvent::UserMessage {
            turn: turn.clone(),
            text: "please fix it".into(),
            attachments: Vec::new(),
        },
    );
    append(
        &journal,
        &session,
        SessionEvent::AssistantTextDelta {
            turn: turn.clone(),
            text: "done".into(),
        },
    );
    append(
        &journal,
        &session,
        SessionEvent::ToolCallStarted {
            turn: turn.clone(),
            call: ToolCallId("c1".into()),
            tool: "read".into(),
            args: serde_json::json!({ "path": "a.txt" }),
        },
    );
    append(
        &journal,
        &session,
        SessionEvent::ToolCallFinished {
            turn: turn.clone(),
            call: ToolCallId("c1".into()),
            ok: true,
            output: "file content".into(),
            diff: String::new(),
        },
    );
    append(
        &journal,
        &session,
        SessionEvent::Usage {
            turn,
            spend: Spend {
                input_tokens: 50_000,
                output_tokens: 120,
                cached_tokens: 20_000,
                cost_micro_usd: 0,
            },
        },
    );
    let usage = context_usage(&daemon, session).unwrap();
    assert_adds_up(&usage);
    assert_eq!(usage.used, 50_000);
    assert_eq!(usage.compact_at, None);
    assert!(usage.window.is_some());
    assert!(usage.parts.iter().any(|p| p.key == "other"));
    let other = usage.parts.iter().find(|p| p.key == "other").unwrap();
    assert!(other.tokens > 0);
    assert_eq!(usage.steps.len(), 1);
    assert_eq!(usage.steps[0].total, 50_000);
    assert_eq!(usage.steps[0].cached, 20_000);
    assert_eq!(usage.cache_hit, Some(40.0));

    // An empty or usage-less work session still adds up.
    let empty = journal
        .store()
        .create_session(
            &BotId("default".into()),
            Some(ws.to_string_lossy().as_ref()),
        )
        .unwrap();
    journal.store().set_session_kind(&empty, KIND_WORK).unwrap();
    let empty_usage = context_usage(&daemon, empty).unwrap();
    assert_adds_up(&empty_usage);
    assert_eq!(empty_usage.used, 0);
    assert!(empty_usage.parts.is_empty());
    assert!(empty_usage.steps.is_empty());
    assert_eq!(empty_usage.compact_at, None);
}
