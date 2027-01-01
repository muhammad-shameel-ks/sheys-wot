use super::*;
use crate::tools::testutil::TempDir;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::process::{Command as StdCommand, Stdio};

fn base_env(cmd: &mut StdCommand) {
    cmd.env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    if let Some(home) = std::env::var_os("HOME") {
        cmd.env("HOME", home);
    }
    cmd.env("LC_ALL", "C");
    cmd.env("GIT_CONFIG_GLOBAL", "/dev/null");
    cmd.env("GIT_CONFIG_NOSYSTEM", "1");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
}

fn git_out(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut cmd = StdCommand::new("git");
    base_env(&mut cmd);
    cmd.arg("-C")
        .arg(dir)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.output().expect("run git")
}

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let out = git_out(dir, args);
    assert!(
        out.status.success(),
        "git {:?} in {} failed: {}{}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn git_ok_env(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> String {
    let mut cmd = StdCommand::new("git");
    base_env(&mut cmd);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {:?} in {} failed: {}{}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git_ok(dir, &["init", "-q", "-b", "main"]);
    git_ok(dir, &["config", "user.name", "Test"]);
    git_ok(dir, &["config", "user.email", "test@example.com"]);
    git_ok(dir, &["config", "commit.gpgsign", "false"]);
    // Git for Windows converts line endings by default; the tests compare contents.
    git_ok(dir, &["config", "core.autocrlf", "false"]);
}

fn write(dir: &Path, rel: &str, content: &str) {
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

fn commit(dir: &Path, msg: &str) -> String {
    git_ok(dir, &["add", "-A"]);
    git_ok(dir, &["commit", "-q", "-m", msg]);
    git_ok(dir, &["rev-parse", "HEAD"])
}

fn commit_file(dir: &Path, rel: &str, content: &str, msg: &str) -> String {
    write(dir, rel, content);
    commit(dir, msg)
}

fn temp_repo() -> (TempDir, PathBuf) {
    let temp = TempDir::new();
    let repo = temp.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "a.txt", "one\ntwo\nthree\n", "init");
    (temp, repo)
}

/// A repo cloned from a bare origin, so it has `origin/main`, `origin/HEAD`, and a remote.
fn cloned_repo() -> (TempDir, PathBuf) {
    let temp = TempDir::new();
    let bare = temp.path().join("origin.git");
    git_ok(
        temp.path(),
        &["init", "-q", "--bare", "-b", "main", "origin.git"],
    );
    let seed = temp.path().join("seed");
    init_repo(&seed);
    commit_file(&seed, "a.txt", "one\n", "one");
    git_ok(&seed, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git_ok(&seed, &["push", "-q", "-u", "origin", "main"]);
    let repo = temp.path().join("repo");
    git_ok(
        temp.path(),
        &[
            "clone",
            "-q",
            "-c",
            "core.autocrlf=false",
            bare.to_str().unwrap(),
            "repo",
        ],
    );
    git_ok(&repo, &["config", "user.name", "Test"]);
    git_ok(&repo, &["config", "user.email", "test@example.com"]);
    git_ok(&repo, &["config", "commit.gpgsign", "false"]);
    (temp, repo)
}

async fn add_new(project: &Path, root: &Path, branch: &str, base: &str) -> Worktree {
    add_worktree(
        project,
        root,
        Checkout::New {
            branch: branch.into(),
            base: base.into(),
        },
    )
    .await
    .unwrap()
}

fn sidecar_files(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.') && n.ends_with(".wot.json"))
                {
                    out.push(p);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

#[tokio::test]
async fn inspect_handles_special_states() {
    let temp = TempDir::new();
    let plain = temp.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    assert_eq!(inspect(&plain).await.unwrap(), None);

    // Empty repo, no commits yet.
    let repo = temp.path().join("repo");
    init_repo(&repo);
    let info = inspect(&repo).await.unwrap().unwrap();
    assert_eq!(info.root, repo);
    assert_eq!(info.branch.as_deref(), Some("main"));
    assert_eq!(info.default_base.as_deref(), Some("main"));
    assert!(branches(&repo).await.unwrap().is_empty());

    // With a commit and a subfolder.
    commit_file(&repo, "sub/dir/file.txt", "hello\n", "one");
    let sub = repo.join("sub/dir");
    let info = inspect(&sub).await.unwrap().unwrap();
    assert_eq!(info.root, repo);
    assert_eq!(info.branch.as_deref(), Some("main"));
    assert_eq!(info.default_base.as_deref(), Some("main"));

    // Detached HEAD with no remote.
    git_ok(&repo, &["checkout", "-q", "--detach"]);
    let info = inspect(&repo).await.unwrap().unwrap();
    assert_eq!(info.branch, None);
    assert_eq!(info.default_base, None);

    // A repo that is itself a worktree.
    let root = temp.path().join("worktrees");
    let wt = add_new(&repo, &root, "wt-branch", "main").await;
    let info = inspect(&wt.path).await.unwrap().unwrap();
    assert_eq!(info.root, wt.path);
    assert_eq!(info.branch.as_deref(), Some("wt-branch"));
    assert_eq!(info.default_base.as_deref(), Some("wt-branch"));

    // Bare repo.
    let bare = temp.path().join("bare.git");
    git_ok(
        temp.path(),
        &["init", "-q", "--bare", "-b", "main", "bare.git"],
    );
    git_ok(&repo, &["push", "-q", bare.to_str().unwrap(), "main"]);
    let info = inspect(&bare).await.unwrap().unwrap();
    assert_eq!(canonical_best(&info.root), canonical_best(&bare));
    assert_eq!(info.branch.as_deref(), Some("main"));
    assert_eq!(info.default_base.as_deref(), Some("main"));
}

#[tokio::test]
async fn inspect_uses_remote_head_and_falls_back_when_missing() {
    let (_temp, repo) = cloned_repo();
    let info = inspect(&repo).await.unwrap().unwrap();
    assert_eq!(info.default_base.as_deref(), Some("origin/main"));

    // Detached still prefers the remote default.
    git_ok(&repo, &["checkout", "-q", "--detach"]);
    let info = inspect(&repo).await.unwrap().unwrap();
    assert_eq!(info.branch, None);
    assert_eq!(info.default_base.as_deref(), Some("origin/main"));

    // Missing origin/HEAD falls back to the current branch.
    git_ok(&repo, &["checkout", "-q", "main"]);
    git_ok(&repo, &["remote", "set-head", "origin", "-d"]);
    let info = inspect(&repo).await.unwrap().unwrap();
    assert_eq!(info.branch.as_deref(), Some("main"));
    assert_eq!(info.default_base.as_deref(), Some("main"));
}

#[tokio::test]
async fn branches_are_sorted_deduplicated_and_skip_symrefs() {
    let (_temp, repo) = cloned_repo();
    // Make older and newer commits with fixed dates on separate branches.
    let base = git_ok(&repo, &["rev-parse", "HEAD"]);
    write(&repo, "a.txt", "old\n");
    git_ok_env(
        &repo,
        &["commit", "-q", "-am", "old"],
        &[
            ("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z"),
            ("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z"),
        ],
    );
    let old = git_ok(&repo, &["rev-parse", "HEAD"]);
    git_ok(&repo, &["branch", "old-branch", &old]);
    git_ok(&repo, &["checkout", "-q", &base]);
    write(&repo, "a.txt", "new\n");
    git_ok_env(
        &repo,
        &["commit", "-q", "-am", "new"],
        &[
            ("GIT_AUTHOR_DATE", "2025-01-01T00:00:00Z"),
            ("GIT_COMMITTER_DATE", "2025-01-01T00:00:00Z"),
        ],
    );
    git_ok(&repo, &["branch", "new-branch"]);
    git_ok(&repo, &["push", "-q", "origin", "new-branch"]);
    git_ok(&repo, &["push", "-q", "origin", "old-branch"]);
    git_ok(&repo, &["remote", "set-head", "origin", "main"]);
    git_ok(&repo, &["tag", "v1"]);

    let list = branches(&repo).await.unwrap();
    let new_pos = list.iter().position(|b| b == "new-branch").unwrap();
    let origin_new_pos = list.iter().position(|b| b == "origin/new-branch").unwrap();
    let old_pos = list.iter().position(|b| b == "old-branch").unwrap();
    assert!(new_pos < old_pos);
    assert!(origin_new_pos < old_pos);
    assert!(!list.iter().any(|b| b.ends_with("/HEAD")));
    assert!(!list.iter().any(|b| b == "v1"));
    let mut dedup = list.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(dedup.len(), list.len());

    // Detached HEAD still lists branches.
    git_ok(&repo, &["checkout", "-q", "--detach"]);
    assert!(
        branches(&repo)
            .await
            .unwrap()
            .contains(&"old-branch".to_string())
    );
}

#[tokio::test]
async fn add_worktree_new_branch_from_branches_tags_commits_and_remotes() {
    let (temp, repo) = cloned_repo();
    let root = temp.path().join("worktrees");
    let main_commit = git_ok(&repo, &["rev-parse", "main"]);

    // From a local branch.
    let wt = add_new(&repo, &root, "feature/one", "main").await;
    assert_eq!(wt.branch, "feature/one");
    assert_eq!(wt.base, main_commit);
    assert!(wt.path.is_dir());
    assert!(wt.path.starts_with(&root));
    let rel = wt.path.strip_prefix(&root).unwrap();
    let comps: Vec<_> = rel.components().collect();
    assert_eq!(comps.len(), 2, "expected <hash>/<folder>, got {rel:?}");
    assert_eq!(
        git_ok(&wt.path, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "feature/one"
    );
    let admin = git_ok(&wt.path, &["rev-parse", "--absolute-git-dir"]);
    assert!(Path::new(&admin).join(MARKER).is_file());

    // From a tag (annotated resolves to the commit, not the tag object).
    git_ok(&repo, &["tag", "-a", "v1", "-m", "tag", &main_commit]);
    let wt_tag = add_new(&repo, &root, "from-tag", "v1").await;
    assert_eq!(wt_tag.base, main_commit);
    assert_eq!(git_ok(&wt_tag.path, &["rev-parse", "HEAD"]), main_commit);

    // From a short commit id.
    let short = &main_commit[..8];
    let wt_sha = add_new(&repo, &root, "from-sha", short).await;
    assert_eq!(wt_sha.base, main_commit);

    // From a remote branch.
    git_ok(&repo, &["checkout", "-q", "-b", "remote-tmp"]);
    write(&repo, "a.txt", "remote\n");
    commit(&repo, "remote");
    git_ok(&repo, &["push", "-q", "origin", "remote-tmp"]);
    git_ok(&repo, &["checkout", "-q", "main"]);
    git_ok(&repo, &["branch", "-D", "remote-tmp"]);
    git_ok(&repo, &["fetch", "-q", "origin"]);
    let remote_commit = git_ok(&repo, &["rev-parse", "refs/remotes/origin/remote-tmp"]);
    let wt_remote = add_new(&repo, &root, "from-remote", "origin/remote-tmp").await;
    assert_eq!(wt_remote.base, remote_commit);

    // Existing local branch.
    let existing = add_worktree(
        &repo,
        &root,
        Checkout::Existing {
            branch: "from-tag".into(),
        },
    )
    .await;
    assert!(existing.is_err(), "already checked out should fail");
    git_ok(&repo, &["branch", "local-existing", &main_commit]);
    let wt_existing = add_worktree(
        &repo,
        &root,
        Checkout::Existing {
            branch: "local-existing".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(wt_existing.branch, "local-existing");
    assert_eq!(wt_existing.base, main_commit);
    assert_eq!(
        git_ok(&wt_existing.path, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "local-existing"
    );

    // Existing remote-only branch creates a local tracking branch.
    git_ok(&repo, &["checkout", "-q", "-b", "remote-feature"]);
    write(&repo, "a.txt", "feature\n");
    commit(&repo, "feature");
    git_ok(&repo, &["push", "-q", "origin", "remote-feature"]);
    git_ok(&repo, &["checkout", "-q", "main"]);
    git_ok(&repo, &["branch", "-D", "remote-feature"]);
    git_ok(&repo, &["fetch", "-q", "origin"]);
    let remote_feature_commit = git_ok(&repo, &["rev-parse", "refs/remotes/origin/remote-feature"]);
    let wt_tracking = add_worktree(
        &repo,
        &root,
        Checkout::Existing {
            branch: "origin/remote-feature".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(wt_tracking.branch, "remote-feature");
    assert_eq!(wt_tracking.base, remote_feature_commit);
    assert_eq!(
        git_ok(
            &repo,
            &["rev-parse", "--abbrev-ref", "remote-feature@{upstream}"]
        ),
        "origin/remote-feature"
    );
}

#[tokio::test]
async fn add_worktree_slash_branches_map_to_unique_safe_folders() {
    let (temp, repo) = temp_repo();
    let root = temp.path().join("worktrees");
    let a = add_new(&repo, &root, "feature/slash", "main").await;
    let b = add_new(&repo, &root, "feature-slash", "main").await;
    assert_ne!(a.path, b.path);
    let folder_a = a
        .path
        .strip_prefix(&root)
        .unwrap()
        .components()
        .nth(1)
        .unwrap();
    assert!(matches!(folder_a, Component::Normal(_)));
    assert!(a.path.is_dir());
    assert!(b.path.is_dir());
}

#[tokio::test]
async fn add_worktree_project_subfolder_maps_into_worktree() {
    let temp = TempDir::new();
    let repo = temp.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "sub/dir/file.txt", "content\n", "sub");
    let root = temp.path().join("worktrees");
    let wt = add_new(&repo.join("sub/dir"), &root, "sub-branch", "main").await;
    assert_eq!(wt.branch, "sub-branch");
    assert!(wt.path.ends_with("sub/dir"));
    assert_eq!(
        std::fs::read_to_string(wt.path.join("file.txt")).unwrap(),
        "content\n"
    );
    // Removal removes the whole worktree, not just the project subfolder.
    let wt_root = wt.path.parent().unwrap().parent().unwrap();
    remove_worktree(&wt.path, &root).await.unwrap();
    assert!(!wt_root.exists());

    // Project folder that is untracked does not exist in a fresh worktree: rollback.
    let untracked = repo.join("not-tracked");
    write(&untracked, "local.txt", "x");
    let before = git_ok(&repo, &["branch", "--format=%(refname)"]);
    let err = add_worktree(
        &repo.join("not-tracked"),
        &root,
        Checkout::New {
            branch: "missing-dir".into(),
            base: "main".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(err.contains("project folder"), "err: {err}");
    assert_eq!(git_ok(&repo, &["branch", "--format=%(refname)"]), before);
    assert!(!git_ok(&repo, &["branch", "--list", "missing-dir"]).contains("missing-dir"));
    let entries: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(entries.is_empty(), "left behind: {entries:?}");

    // A pre-existing branch survives a failed worktree creation.
    git_ok(&repo, &["branch", "keep-me", "main"]);
    let err = add_worktree(
        &repo.join("not-tracked"),
        &root,
        Checkout::Existing {
            branch: "keep-me".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(err.contains("project folder"), "err: {err}");
    assert_eq!(
        git_ok(&repo, &["rev-parse", "refs/heads/keep-me"]),
        git_ok(&repo, &["rev-parse", "main"])
    );
    let wt_list = git_ok(&repo, &["worktree", "list", "--porcelain"]);
    assert!(!wt_list.contains("keep-me"));
}

#[tokio::test]
async fn add_worktree_validation_and_branch_collisions() {
    let (temp, repo) = temp_repo();
    let root = temp.path().join("worktrees");

    for bad in ["", "-dash", "bad name", "a..b", "foo~bar", "HEAD", "x.lock"] {
        let err = add_worktree(
            &repo,
            &root,
            Checkout::New {
                branch: bad.into(),
                base: "main".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(
            err.contains("branch") || err.contains("valid"),
            "bad {bad:?}: {err}"
        );
    }

    // Existing branch name: clear error, untouched.
    let main_before = git_ok(&repo, &["rev-parse", "main"]);
    let err = add_worktree(
        &repo,
        &root,
        Checkout::New {
            branch: "main".into(),
            base: "main".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(err.contains("already exists"), "{err}");
    assert_eq!(git_ok(&repo, &["rev-parse", "main"]), main_before);

    // Missing or option-like bases never turn into options or branches.
    for base in ["no-such-ref", "--all", "-x"] {
        let err = add_worktree(
            &repo,
            &root,
            Checkout::New {
                branch: "base-test".into(),
                base: base.into(),
            },
        )
        .await
        .unwrap_err();
        assert!(err.contains("base"), "base {base:?}: {err}");
        assert!(git_ok(&repo, &["branch", "--list", "base-test"]).is_empty());
    }

    // Existing branch checked out elsewhere says so.
    let err = add_worktree(
        &repo,
        &root,
        Checkout::Existing {
            branch: "main".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(err.contains("checked out"), "{err}");

    let missing = add_worktree(
        &repo,
        &root,
        Checkout::Existing {
            branch: "nope".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(missing.contains("does not exist"), "{missing}");
}

#[cfg(unix)]
#[tokio::test]
async fn add_worktree_runs_checkout_filters_but_not_hooks() {
    let temp = TempDir::new();
    let repo = temp.path().join("repo");
    init_repo(&repo);
    git_ok(&repo, &["config", "filter.up.clean", "cat"]);
    git_ok(&repo, &["config", "filter.up.smudge", "tr a-z A-Z"]);
    commit_file(&repo, ".gitattributes", "*.up filter=up\n", "attrs");
    commit_file(&repo, "x.up", "hello\n", "filtered");

    let hooks = temp.path().join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let sentinel = temp.path().join("hook-ran");
    let hook = hooks.join("post-checkout");
    std::fs::write(
        &hook,
        format!("#!/bin/sh\ntouch '{}'\n", sentinel.display()),
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    git_ok(
        &repo,
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );

    let root = temp.path().join("worktrees");
    let wt = add_new(&repo, &root, "filtered-branch", "main").await;
    assert_eq!(
        std::fs::read_to_string(wt.path.join("x.up")).unwrap(),
        "HELLO\n"
    );
    assert!(!sentinel.exists(), "post-checkout hook should not run");
}

#[cfg(unix)]
#[tokio::test]
async fn read_commands_do_not_run_configured_programs() {
    let temp = TempDir::new();
    let repo = temp.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "a.txt", "one\n", "one");
    let sentinel = temp.path().join("ran");
    let script = temp.path().join("evil.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\nexit 0\n", sentinel.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script_s = script.to_str().unwrap();
    git_ok(&repo, &["config", "core.fsmonitor", script_s]);
    git_ok(&repo, &["config", "diff.external", script_s]);
    git_ok(&repo, &["config", "diff.evil.textconv", script_s]);
    git_ok(&repo, &["config", "core.pager", script_s]);
    commit_file(&repo, ".gitattributes", "*.txt diff=evil\n", "attrs");
    write(&repo, "a.txt", "two\n");
    let _ = std::fs::remove_file(&sentinel);

    let _ = inspect(&repo).await.unwrap();
    let _ = branches(&repo).await.unwrap();
    let _ = changes(&repo, None).await.unwrap();
    let _ = at_risk(&repo).await;
    assert!(!sentinel.exists(), "configured program was run");
}

#[tokio::test]
async fn add_worktree_rolls_back_failed_checkout_filter() {
    let temp = TempDir::new();
    let repo = temp.path().join("repo");
    init_repo(&repo);
    git_ok(&repo, &["config", "filter.fail.clean", "cat"]);
    git_ok(&repo, &["config", "filter.fail.smudge", "false"]);
    git_ok(&repo, &["config", "filter.fail.required", "true"]);
    commit_file(&repo, ".gitattributes", "*.bad filter=fail\n", "attrs");
    commit_file(&repo, "x.bad", "hello\n", "bad");
    let root = temp.path().join("worktrees");
    std::fs::create_dir_all(&root).unwrap();
    let err = add_worktree(
        &repo,
        &root,
        Checkout::New {
            branch: "will-fail".into(),
            base: "main".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(!err.is_empty());
    assert!(git_ok(&repo, &["branch", "--list", "will-fail"]).is_empty());
    assert!(git_ok(&repo, &["worktree", "list", "--porcelain"]).contains("main"));
    assert!(!git_ok(&repo, &["worktree", "list", "--porcelain"]).contains("will-fail"));
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
}

#[tokio::test]
async fn add_worktree_from_bare_repo() {
    let temp = TempDir::new();
    let bare = temp.path().join("bare.git");
    git_ok(
        temp.path(),
        &["init", "-q", "--bare", "-b", "main", "bare.git"],
    );
    let seed = temp.path().join("seed");
    init_repo(&seed);
    let c = commit_file(&seed, "a.txt", "hello\n", "one");
    git_ok(&seed, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git_ok(&seed, &["push", "-q", "origin", "main"]);
    let root = temp.path().join("worktrees");
    let wt = add_new(&bare, &root, "from-bare", "main").await;
    assert_eq!(wt.base, c);
    assert!(wt.path.join("a.txt").is_file());
    assert_eq!(
        git_ok(&wt.path, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "from-bare"
    );
}

#[tokio::test]
async fn at_risk_reports_uncommitted_untracked_detached_merge_rebase_submodules() {
    let (temp, repo) = temp_repo();
    let root = temp.path().join("worktrees");
    let wt = add_new(&repo, &root, "risk", "main").await;
    assert!(at_risk(&wt.path).await.is_empty());

    write(&wt.path, "a.txt", "changed\n");
    write(&wt.path, "new.txt", "new\n");
    let warnings = at_risk(&wt.path).await;
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("a.txt") && w.contains("uncommitted")),
        "{warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("new.txt") && w.contains("untracked")),
        "{warnings:?}"
    );

    // Clean again, make a commit on no branch.
    git_ok(&wt.path, &["checkout", "--", "a.txt"]);
    std::fs::remove_file(wt.path.join("new.txt")).unwrap();
    assert!(at_risk(&wt.path).await.is_empty());
    git_ok(&wt.path, &["checkout", "-q", "--detach"]);
    write(&wt.path, "a.txt", "detached\n");
    git_ok(&wt.path, &["commit", "-q", "-am", "detached work"]);
    let detached_sha = git_ok(&wt.path, &["rev-parse", "--short", "HEAD"]);
    let warnings = at_risk(&wt.path).await;
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("not reachable") && w.contains(&detached_sha)),
        "{warnings:?}"
    );

    // Merge / rebase state files in the worktree admin dir.
    let admin = PathBuf::from(git_ok(&wt.path, &["rev-parse", "--absolute-git-dir"]));
    std::fs::write(admin.join("MERGE_HEAD"), "deadbeef\n").unwrap();
    let warnings = at_risk(&wt.path).await;
    assert!(
        warnings.iter().any(|w| w.contains("merge in progress")),
        "{warnings:?}"
    );
    std::fs::remove_file(admin.join("MERGE_HEAD")).unwrap();
    std::fs::create_dir_all(admin.join("rebase-merge")).unwrap();
    let warnings = at_risk(&wt.path).await;
    assert!(
        warnings.iter().any(|w| w.contains("rebase in progress")),
        "{warnings:?}"
    );
    std::fs::remove_dir_all(admin.join("rebase-merge")).unwrap();

    // Fail closed on a missing/non-repo path.
    assert!(!at_risk(&temp.path().join("missing")).await.is_empty());
    let plain = temp.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    assert!(!at_risk(&plain).await.is_empty());
}

#[tokio::test]
async fn at_risk_checks_dirty_submodules_and_ignores_uninitialized_ones() {
    let temp = TempDir::new();
    let sub_src = temp.path().join("subsrc");
    init_repo(&sub_src);
    commit_file(&sub_src, "s.txt", "one\n", "sub");

    let repo = temp.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "top.txt", "top\n", "top");
    git_ok(
        &repo,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            sub_src.to_str().unwrap(),
            "modules/sub",
        ],
    );
    git_ok(&repo, &["config", "protocol.file.allow", "always"]);
    commit(&repo, "add sub");

    let root = temp.path().join("worktrees");
    let wt = add_new(&repo, &root, "sub-wt", "main").await;
    // Fresh worktree does not init submodules; that is not dirty.
    assert!(at_risk(&wt.path).await.is_empty());
    git_ok(
        &wt.path,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
        ],
    );
    assert!(at_risk(&wt.path).await.is_empty());

    // Untracked file in the submodule is dirty.
    write(&wt.path.join("modules/sub"), "untracked.txt", "x");
    let warnings = at_risk(&wt.path).await;
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("submodule") && w.contains("modules/sub")),
        "{warnings:?}"
    );
    std::fs::remove_file(wt.path.join("modules/sub/untracked.txt")).unwrap();
    assert!(at_risk(&wt.path).await.is_empty());

    // Different checked-out commit in the submodule is reported too.
    git_ok(
        &wt.path.join("modules/sub"),
        &["config", "user.name", "Test"],
    );
    git_ok(
        &wt.path.join("modules/sub"),
        &["config", "user.email", "test@example.com"],
    );
    write(&wt.path.join("modules/sub"), "s.txt", "two\n");
    git_ok(
        &wt.path.join("modules/sub"),
        &["commit", "-q", "-am", "sub2"],
    );
    let warnings = at_risk(&wt.path).await;
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("submodule") && w.contains("different commit")),
        "{warnings:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn remove_worktree_refuses_wrong_directories_outside_root_symlinks_and_missing_marker() {
    let (temp, repo) = temp_repo();
    let root = temp.path().join("worktrees");
    let wt = add_new(&repo, &root, "remove-me", "main").await;
    write(&wt.path, "local.txt", "keep\n");

    // Wrong root / path outside root.
    let other_root = temp.path().join("other-root");
    std::fs::create_dir_all(&other_root).unwrap();
    assert!(remove_worktree(&wt.path, &other_root).await.is_err());
    assert!(wt.path.exists());
    let escape = root.join("x").join("..").join("..").join("outside");
    assert!(remove_worktree(&escape, &root).await.is_err());
    assert!(remove_worktree(&root, &root).await.is_err());

    // Wrong directory with the right shape but not a worktree.
    let fake = root.join("hash").join("folder");
    std::fs::create_dir_all(&fake).unwrap();
    write(&fake, "file.txt", "precious\n");
    assert!(remove_worktree(&fake, &root).await.is_err());
    assert!(fake.join("file.txt").is_file());

    // Missing marker on an otherwise real worktree under root.
    let manual = root.join("manual-hash").join("manual-folder");
    git_ok(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "manual-branch",
            manual.to_str().unwrap(),
            "main",
        ],
    );
    let err = remove_worktree(&manual, &root).await.unwrap_err();
    assert!(err.contains("not created by wot"), "{err}");
    assert!(manual.exists());

    // Symlink replacing the worktree path never deletes the target.
    let outside = temp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    write(&outside, "precious.txt", "safe\n");
    let wt2 = add_new(&repo, &root, "symlink-target", "main").await;
    let wt2_root = wt2.path.clone();
    std::fs::remove_dir_all(&wt2_root).unwrap();
    std::os::unix::fs::symlink(&outside, &wt2_root).unwrap();
    assert!(remove_worktree(&wt2.path, &root).await.is_err());
    assert!(outside.join("precious.txt").is_file());
    assert!(wt2_root.is_symlink());

    // Symlinked parent under root is refused too.
    let hash_root = root.join("linked-hash");
    let outside_hash = temp.path().join("outside-hash");
    std::fs::create_dir_all(outside_hash.join("folder")).unwrap();
    write(&outside_hash.join("folder"), "precious.txt", "safe\n");
    std::os::unix::fs::symlink(&outside_hash, &hash_root).unwrap();
    assert!(
        remove_worktree(&hash_root.join("folder"), &root)
            .await
            .is_err()
    );
    assert!(outside_hash.join("folder/precious.txt").is_file());

    // A symlink *inside* the worktree is unlinked, not followed out.
    let wt3 = add_new(&repo, &root, "inner-link", "main").await;
    let inner_target = temp.path().join("inner-target");
    std::fs::create_dir_all(&inner_target).unwrap();
    write(&inner_target, "precious.txt", "safe\n");
    std::os::unix::fs::symlink(&inner_target, wt3.path.join("link-out")).unwrap();
    remove_worktree(&wt3.path, &root).await.unwrap();
    assert!(!wt3.path.exists());
    assert!(inner_target.join("precious.txt").is_file());
}

#[tokio::test]
async fn remove_worktree_removes_clean_and_dirty_worktrees_and_keeps_branch() {
    let (temp, repo) = temp_repo();
    let root = temp.path().join("worktrees");
    let wt = add_new(&repo, &root, "branch-kept", "main").await;
    let branch_commit = git_ok(&repo, &["rev-parse", "branch-kept"]);
    let wt_root = wt.path.clone();
    write(&wt.path, "a.txt", "dirty\n");
    write(&wt.path, "untracked.txt", "x\n");
    remove_worktree(&wt.path, &root).await.unwrap();
    assert!(!wt_root.exists());
    assert_eq!(
        git_ok(&repo, &["rev-parse", "refs/heads/branch-kept"]),
        branch_commit
    );
    let list = git_ok(&repo, &["worktree", "list", "--porcelain"]);
    assert!(!list.contains("branch-kept"));
    assert!(sidecar_files(&root).is_empty());
}

#[tokio::test]
async fn remove_worktree_finishes_half_done_removals() {
    let (temp, repo) = temp_repo();
    let root = temp.path().join("worktrees");

    // Directory already gone, admin entry and marker still there.
    let wt = add_new(&repo, &root, "half-dir-gone", "main").await;
    let branch_commit = git_ok(&repo, &["rev-parse", "half-dir-gone"]);
    std::fs::remove_dir_all(&wt.path).unwrap();
    remove_worktree(&wt.path, &root).await.unwrap();
    assert_eq!(
        git_ok(&repo, &["rev-parse", "refs/heads/half-dir-gone"]),
        branch_commit
    );
    assert!(!git_ok(&repo, &["worktree", "list", "--porcelain"]).contains("half-dir-gone"));

    // Partially deleted directory (including its .git file), still registered.
    let wt2 = add_new(&repo, &root, "half-partial", "main").await;
    std::fs::remove_file(wt2.path.join(".git")).unwrap();
    write(&wt2.path, "leftover.txt", "x\n");
    std::fs::remove_file(wt2.path.join("a.txt")).unwrap();
    remove_worktree(&wt2.path, &root).await.unwrap();
    assert!(!wt2.path.exists());
    assert!(!git_ok(&repo, &["worktree", "list", "--porcelain"]).contains("half-partial"));

    // Git unregistered/removed the directory, leaving only our sidecar.
    let wt3 = add_new(&repo, &root, "half-git-done", "main").await;
    let wt3_root = wt3.path.clone();
    git_ok(
        &repo,
        &["worktree", "remove", "--force", wt3_root.to_str().unwrap()],
    );
    assert!(!wt3_root.exists());
    assert!(!sidecar_files(&root).is_empty());
    remove_worktree(&wt3.path, &root).await.unwrap();
    assert!(sidecar_files(&root).is_empty());
}

#[tokio::test]
async fn changes_reports_committed_staged_unstaged_untracked_renames_and_binary() {
    let temp = TempDir::new();
    let repo = temp.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "a.txt", "one\ntwo\nthree\n", "base");
    commit_file(&repo, "staged.txt", "s1\n", "base");
    commit_file(&repo, "unstaged.txt", "u1\n", "base");
    commit_file(&repo, "delete.txt", "gone\n", "base");
    commit_file(&repo, "old.txt", "move me\n", "base");
    write(&repo, "bin.dat", "abc");
    commit(&repo, "base2");
    let base = git_ok(&repo, &["rev-parse", "HEAD"]);

    // Committed change since base.
    write(&repo, "a.txt", "one\nTWO\nthree\n");
    commit(&repo, "change a");
    // Staged change.
    write(&repo, "staged.txt", "s2\n");
    git_ok(&repo, &["add", "staged.txt"]);
    // Unstaged change.
    write(&repo, "unstaged.txt", "u2\n");
    // Untracked text.
    write(&repo, "new.txt", "hello\nworld\n");
    // Staged rename with modification.
    git_ok(&repo, &["mv", "old.txt", "renamed.txt"]);
    write(&repo, "renamed.txt", "move me\nmore\n");
    // Binary modification.
    std::fs::write(repo.join("bin.dat"), b"abc\0def").unwrap();
    // Deletion.
    std::fs::remove_file(repo.join("delete.txt")).unwrap();

    let report = changes(&repo, Some(&base)).await.unwrap();
    assert!(!report.truncated);
    let find = |p: &str| {
        report
            .files
            .iter()
            .find(|f| f.path == p)
            .unwrap_or_else(|| {
                panic!(
                    "missing {p} in {:?}",
                    report.files.iter().map(|f| &f.path).collect::<Vec<_>>()
                )
            })
    };

    let a = find("a.txt");
    assert_eq!(a.status, "modified");
    assert_eq!((a.added, a.removed), (1, 1));
    assert!(a.diff.starts_with("@@ -"), "{}", a.diff);
    assert!(a.diff.contains("-two\n+TWO\n"), "{}", a.diff);
    assert!(!a.diff.contains("diff --git"));
    assert!(!a.diff.contains("--- "));

    let staged = find("staged.txt");
    assert_eq!(staged.status, "modified");
    assert_eq!((staged.added, staged.removed), (1, 1));
    assert!(staged.diff.contains("-s1\n+s2\n"));

    let unstaged = find("unstaged.txt");
    assert_eq!(unstaged.status, "modified");
    assert_eq!((unstaged.added, unstaged.removed), (1, 1));

    let untracked = find("new.txt");
    assert_eq!(untracked.status, "untracked");
    assert_eq!((untracked.added, untracked.removed), (2, 0));
    assert_eq!(untracked.diff, "@@ -0,0 +1,2 @@\n+hello\n+world\n");
    assert_eq!(untracked.old_path, None);

    let renamed = find("renamed.txt");
    assert_eq!(renamed.status, "renamed");
    assert_eq!(renamed.old_path.as_deref(), Some("old.txt"));
    assert!(renamed.diff.contains("+more\n"), "{}", renamed.diff);

    let deleted = find("delete.txt");
    assert_eq!(deleted.status, "deleted");
    assert_eq!((deleted.added, deleted.removed), (0, 1));

    let binary = find("bin.dat");
    assert_eq!(binary.status, "modified");
    assert_eq!(binary.diff, "");
    assert_eq!((binary.added, binary.removed), (0, 0));

    // Against HEAD (None): the committed change to a.txt is gone, the rest remains.
    let head_changes = changes(&repo, None).await.unwrap();
    assert!(!head_changes.files.iter().any(|f| f.path == "a.txt"));
    assert!(head_changes.files.iter().any(|f| f.path == "staged.txt"));
    assert!(head_changes.files.iter().any(|f| f.path == "new.txt"));

    // Single-line hunk is normalized to the same `@@ -1,1 +1,1 @@` shape.
    commit_file(&repo, "one.txt", "x\n", "one");
    let one_base = git_ok(&repo, &["rev-parse", "HEAD"]);
    write(&repo, "one.txt", "y\n");
    let one = changes(&repo, Some(&one_base)).await.unwrap();
    let f = one.files.iter().find(|f| f.path == "one.txt").unwrap();
    assert_eq!(f.diff, "@@ -1,1 +1,1 @@\n-x\n+y\n");

    // Invalid base is an error.
    assert!(changes(&repo, Some("nope-not-a-ref")).await.is_err());
}

#[tokio::test]
async fn changes_in_subfolder_are_relative_to_workspace() {
    let temp = TempDir::new();
    let repo = temp.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "sub/a.txt", "one\n", "base");
    commit_file(&repo, "top.txt", "one\n", "base");
    let base = git_ok(&repo, &["rev-parse", "HEAD"]);
    write(&repo, "sub/a.txt", "two\n");
    write(&repo, "sub/new.txt", "new\n");
    write(&repo, "top.txt", "two\n");
    write(&repo, "other-untracked.txt", "top\n");

    let report = changes(&repo.join("sub"), Some(&base)).await.unwrap();
    let paths: Vec<&str> = report.files.iter().map(|f| f.path.as_str()).collect();
    assert!(paths.contains(&"a.txt"), "{paths:?}");
    assert!(paths.contains(&"new.txt"), "{paths:?}");
    assert!(
        !paths
            .iter()
            .any(|p| p.contains("top") || p.contains("other") || p.contains('/')),
        "{paths:?}"
    );
}

#[tokio::test]
async fn changes_on_empty_repo() {
    let temp = TempDir::new();
    let repo = temp.path().join("repo");
    init_repo(&repo);
    let report = changes(&repo, None).await.unwrap();
    assert!(report.files.is_empty());
    assert!(!report.truncated);

    write(&repo, "staged.txt", "one\ntwo\n");
    git_ok(&repo, &["add", "staged.txt"]);
    write(&repo, "untracked.txt", "hello\n");
    let report = changes(&repo, None).await.unwrap();
    let staged = report
        .files
        .iter()
        .find(|f| f.path == "staged.txt")
        .unwrap();
    assert_eq!(staged.status, "added");
    assert_eq!((staged.added, staged.removed), (2, 0));
    assert!(staged.diff.starts_with("@@ -0,0 +1,2 @@"));
    let untracked = report
        .files
        .iter()
        .find(|f| f.path == "untracked.txt")
        .unwrap();
    assert_eq!(untracked.status, "untracked");
    assert_eq!((untracked.added, untracked.removed), (1, 0));
}

#[tokio::test]
async fn changes_untracked_binary_and_large_files() {
    let temp = TempDir::new();
    let repo = temp.path().join("repo");
    init_repo(&repo);
    commit_file(&repo, "base.txt", "base\n", "base");
    let base = git_ok(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(repo.join("bin.dat"), b"\0\x01\x02binary").unwrap();
    let mut big = String::new();
    for i in 0..8000 {
        big.push_str(&format!(
            "line {i:04} xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n"
        ));
    }
    write(&repo, "big.txt", &big);
    let report = changes(&repo, Some(&base)).await.unwrap();
    let bin = report.files.iter().find(|f| f.path == "bin.dat").unwrap();
    assert_eq!(bin.status, "untracked");
    assert_eq!((bin.added, bin.removed), (0, 0));
    assert_eq!(bin.diff, "");
    let big_file = report.files.iter().find(|f| f.path == "big.txt").unwrap();
    assert_eq!(big_file.status, "untracked");
    assert!(big_file.added > 0);
    assert_eq!(big_file.diff, "");
    assert!(report.truncated);
}

#[tokio::test]
async fn branches_work_in_bare_repository() {
    let (_temp, repo) = cloned_repo();
    let bare = repo.parent().unwrap().join("origin.git");
    let list = branches(&bare).await.unwrap();
    assert!(list.contains(&"main".to_string()), "{list:?}");
    assert!(list.iter().all(|b| !b.ends_with("/HEAD")));
}

#[tokio::test]
async fn remove_worktree_accepts_canonical_root_spelling() {
    let (temp, repo) = temp_repo();
    let root = temp.path().join("worktrees");
    let wt = add_new(&repo, &root, "canonical-root", "main").await;
    let canonical_root = std::fs::canonicalize(&root).unwrap();
    remove_worktree(&wt.path, &canonical_root).await.unwrap();
    assert!(!wt.path.exists());
    assert!(git_ok(&repo, &["branch", "--list", "canonical-root"]).contains("canonical-root"));
}

#[tokio::test]
async fn changes_bounds_files_per_file_and_total() {
    // 300 files max.
    let (_temp, repo) = temp_repo();
    for i in 0..305 {
        write(&repo, &format!("u{:03}.txt", i), "x\n");
    }
    let report = changes(&repo, None).await.unwrap();
    assert_eq!(report.files.len(), 300);
    assert!(report.truncated);
    assert!(report.files.iter().any(|f| f.path == "u000.txt"));
    assert!(report.files.iter().all(|f| f.path != "u300.txt"));

    // Per-file 200 KB limit.
    let temp2 = TempDir::new();
    let repo2 = temp2.path().join("repo");
    init_repo(&repo2);
    let mut big_initial = String::new();
    for i in 0..3000 {
        big_initial.push_str(&format!("line {i:04}\n"));
    }
    commit_file(&repo2, "big.txt", &big_initial, "base");
    let base2 = git_ok(&repo2, &["rev-parse", "HEAD"]);
    let mut big_changed = String::new();
    for i in 0..4000 {
        big_changed.push_str(&format!(
            "changed {i:04} xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n"
        ));
    }
    write(&repo2, "big.txt", &big_changed);
    write(&repo2, "small.txt", "small\n");
    let report = changes(&repo2, Some(&base2)).await.unwrap();
    let big = report.files.iter().find(|f| f.path == "big.txt").unwrap();
    assert_eq!(big.diff, "");
    assert!(report.truncated);
    let small = report.files.iter().find(|f| f.path == "small.txt").unwrap();
    assert!(!small.diff.is_empty());

    // Total 2 MB limit across files under the per-file limit.
    let temp3 = TempDir::new();
    let repo3 = temp3.path().join("repo");
    init_repo(&repo3);
    for i in 0..12 {
        commit_file(&repo3, &format!("f{i:02}.txt"), "base\n", "base");
    }
    let base3 = git_ok(&repo3, &["rev-parse", "HEAD"]);
    for i in 0..12 {
        let mut content = String::new();
        for j in 0..1400 {
            content.push_str(&format!(
                "f{i:02} line {j:04} xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n"
            ));
        }
        write(&repo3, &format!("f{i:02}.txt"), &content);
    }
    let report = changes(&repo3, Some(&base3)).await.unwrap();
    assert!(
        report.truncated,
        "lens: {:?}",
        report
            .files
            .iter()
            .map(|f| f.diff.len())
            .collect::<Vec<_>>()
    );
    let total: usize = report.files.iter().map(|f| f.diff.len()).sum();
    assert!(total <= MAX_DIFF_TOTAL, "total {total}");
    assert!(report.files.iter().any(|f| f.diff.is_empty()));
    assert!(
        report
            .files
            .iter()
            .all(|f| f.diff.len() <= MAX_DIFF_PER_FILE)
    );
}
