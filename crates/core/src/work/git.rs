//! The git behind Work: branches, worktrees and changes.
//!
//! Errors are shown to the user as they are.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use wot_protocol::{WorkChange, WorkChanges};

/// Marker in a linked worktree's git admin directory proving wot made it.
const MARKER: &str = "wot-worktree";
const GIT_TIMEOUT: Duration = Duration::from_secs(30);
/// Upper bound for one git command's stdout while it is drained.
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
const MAX_STDERR: usize = 64 * 1024;
const MAX_CHANGES: usize = 300;
const MAX_DIFF_PER_FILE: usize = 200 * 1024;
const MAX_DIFF_TOTAL: usize = 2 * 1024 * 1024;
/// Untracked files larger than this get no line count (we do not read them).
const MAX_UNTRACKED_COUNT: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repo {
    /// Top of the checkout that contains the folder.
    pub root: PathBuf,
    /// What new work starts from: the remote's default branch, else the current branch.
    pub default_base: Option<String>,
    /// Checked-out branch; absent when detached.
    pub branch: Option<String>,
}

/// `None` when `path` is not inside a git checkout.
pub async fn inspect(path: &Path) -> Result<Option<Repo>, String> {
    if path.as_os_str().is_empty() {
        return Ok(None);
    }
    let probe = run_git(
        path,
        &["rev-parse", "--is-inside-work-tree", "--is-bare-repository"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !probe.success {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&probe.stdout);
    let mut lines = text.lines();
    let inside = lines.next().is_some_and(|l| l.trim() == "true");
    let bare = lines.next().is_some_and(|l| l.trim() == "true");
    let root = if inside {
        let out = run_git(
            path,
            &["rev-parse", "--show-toplevel"],
            Mode::Read,
            MAX_OUTPUT,
        )
        .await?;
        if !out.success {
            return Err(out.err());
        }
        let canonical = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        preserve_root_form(path, &canonical).await
    } else if bare {
        let out = run_git(
            path,
            &["rev-parse", "--absolute-git-dir"],
            Mode::Read,
            MAX_OUTPUT,
        )
        .await?;
        if !out.success {
            return Err(out.err());
        }
        let canonical = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        preserve_root_form(path, &canonical).await
    } else {
        return Ok(None);
    };
    let branch = {
        let out = run_git(
            path,
            &["symbolic-ref", "--quiet", "--short", "HEAD"],
            Mode::Read,
            MAX_OUTPUT,
        )
        .await?;
        if out.success {
            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
            (!name.is_empty()).then_some(name)
        } else {
            None
        }
    };
    let default_base = match remote_default_base(path).await? {
        Some(remote) => Some(remote),
        None => branch.clone(),
    };
    Ok(Some(Repo {
        root,
        default_base,
        branch,
    }))
}

/// Keep the caller's spelling of the path prefix (`/var` vs `/private/var` on macOS) when it
/// resolves to the same checkout.
async fn preserve_root_form(path: &Path, canonical_root: &Path) -> PathBuf {
    let Ok(abs) = make_absolute(path) else {
        return canonical_root.to_path_buf();
    };
    let prefix = run_git(
        path,
        &["rev-parse", "--show-prefix"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
    .ok()
    .filter(|out| out.success)
    .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
    .unwrap_or_default();
    let depth = prefix.split('/').filter(|s| !s.is_empty()).count();
    let mut candidate = normalize_lexical(&abs);
    if depth > 0 {
        for _ in 0..depth {
            if !candidate.pop() {
                return canonical_root.to_path_buf();
            }
        }
    }
    let canonical_target = canonical_sync(&candidate).ok();
    let canonical = canonical_sync(canonical_root);
    if let (Some(target), Ok(root)) = (canonical_target, &canonical)
        && target == *root
    {
        return candidate;
    }
    canonical.unwrap_or_else(|_| canonical_best(canonical_root))
}

async fn remote_default_base(path: &Path) -> Result<Option<String>, String> {
    let out = run_git(path, &["remote"], Mode::Read, MAX_OUTPUT).await?;
    if !out.success {
        return Ok(None);
    }
    let mut remotes: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if let Some(pos) = remotes.iter().position(|r| r == "origin") {
        let origin = remotes.remove(pos);
        remotes.insert(0, origin);
    }
    for remote in remotes {
        let head = format!("refs/remotes/{remote}/HEAD");
        let out = run_git(
            path,
            &["symbolic-ref", "--quiet", "--short", &head],
            Mode::Read,
            MAX_OUTPUT,
        )
        .await?;
        if !out.success {
            continue;
        }
        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if name.is_empty() {
            continue;
        }
        let rev = format!("{head}^{{commit}}");
        let out = run_git(
            path,
            &["rev-parse", "--verify", "--quiet", "--end-of-options", &rev],
            Mode::Read,
            MAX_OUTPUT,
        )
        .await?;
        if out.success {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// Local and remote branches, most recently committed first, without duplicates.
pub async fn branches(repo: &Path) -> Result<Vec<String>, String> {
    let out = run_git(
        repo,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)%09%(symref)",
            "refs/heads",
            "refs/remotes",
        ],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !out.success {
        return Err(out.err());
    }
    let mut seen = HashSet::new();
    let mut branches = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let (refname, symref) = line.split_once('\t').unwrap_or((line, ""));
        if refname.is_empty() || !symref.is_empty() {
            continue;
        }
        let name = if let Some(rest) = refname.strip_prefix("refs/heads/") {
            rest.to_string()
        } else if let Some(rest) = refname.strip_prefix("refs/remotes/") {
            // Remote refs always have `<remote>/<branch>`; a bare `<remote>` is not a branch.
            if !rest.contains('/') {
                continue;
            }
            rest.to_string()
        } else {
            continue;
        };
        if seen.insert(name.clone()) {
            branches.push(name);
        }
    }
    Ok(branches)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checkout {
    /// A new branch from a branch, tag or commit.
    New { branch: String, base: String },
    /// A branch that exists (a remote-only one gets a local tracking branch).
    Existing { branch: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// The project folder inside the new worktree (the project may be a subfolder of its repo).
    pub path: PathBuf,
    pub branch: String,
    /// Commit id the changes are compared with.
    pub base: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Sidecar {
    /// Absolute git common dir (`--git-common-dir`), used to find a half-removed worktree.
    common: String,
    /// Canonical path of the worktree root.
    worktree: String,
    branch: String,
}

/// Make a worktree of `project` in `<root>/<hash of the repo>/<branch>` and mark it as wot's.
/// Leaves nothing behind when it fails.
pub async fn add_worktree(
    project: &Path,
    root: &Path,
    checkout: Checkout,
) -> Result<Worktree, String> {
    inspect(project)
        .await?
        .ok_or_else(|| format!("`{}` is not inside a git repository", project.display()))?;
    let common_out = run_git(
        project,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !common_out.success {
        return Err(common_out.err());
    }
    let common_raw = PathBuf::from(String::from_utf8_lossy(&common_out.stdout).trim());
    let common = canonical(&common_raw).await.map_err(|e| {
        format!(
            "could not resolve git directory `{}`: {e}",
            common_raw.display()
        )
    })?;
    let prefix = run_git(
        project,
        &["rev-parse", "--show-prefix"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
    .ok()
    .filter(|out| out.success)
    .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
    .unwrap_or_default();
    if !prefix.is_empty() {
        // `--show-prefix` is a relative directory prefix; refuse anything odd.
        let ok = Path::new(prefix.trim_end_matches('/'))
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
        if !ok {
            return Err(format!("`{}` is not a project folder", project.display()));
        }
    }

    let (local_branch, base_commit, create_branch, track_remote) = match &checkout {
        Checkout::New { branch, base } => {
            validate_branch(project, branch).await?;
            if local_branch_exists(project, branch).await? {
                let extra = match checked_out_at(project, branch).await? {
                    Some(path) => format!(" (checked out at `{}`)", path.display()),
                    None => String::new(),
                };
                return Err(format!("branch `{branch}` already exists{extra}"));
            }
            let base_trimmed = base.trim();
            if base_trimmed.is_empty() {
                return Err("a base branch, tag or commit is required".into());
            }
            let commit = resolve_commit(project, base_trimmed)
                .await?
                .ok_or_else(|| format!("base `{base_trimmed}` is not a branch, tag or commit"))?;
            (branch.clone(), commit, true, None)
        }
        Checkout::Existing { branch } => {
            validate_branch(project, branch).await?;
            let local_branch = branch.clone();
            if local_branch_exists(project, branch).await? {
                if let Some(at) = checked_out_at(project, branch).await? {
                    return Err(format!(
                        "branch `{branch}` is already checked out at `{}`",
                        at.display()
                    ));
                }
                let commit = resolve_commit(project, &format!("refs/heads/{branch}"))
                    .await?
                    .ok_or_else(|| format!("branch `{branch}` does not resolve to a commit"))?;
                (local_branch, commit, false, None)
            } else {
                let remotes = remote_names(project).await?;
                let mut matched: Option<(String, String)> = None;
                // Qualified remote branch (`origin/feature`) first, longest remote name wins.
                let mut by_len = remotes.clone();
                by_len.sort_by_key(|r| std::cmp::Reverse(r.len()));
                for remote in &by_len {
                    let remote_prefix = format!("{remote}/");
                    if let Some(rest) = branch.strip_prefix(&remote_prefix)
                        && !rest.is_empty()
                        && remote_branch_exists(project, branch).await?
                    {
                        matched = Some((format!("refs/remotes/{branch}"), rest.to_string()));
                        break;
                    }
                }
                // Short name that only exists on a remote.
                if matched.is_none() {
                    let mut ordered = remotes.clone();
                    if let Some(pos) = ordered.iter().position(|r| r == "origin") {
                        let origin = ordered.remove(pos);
                        ordered.insert(0, origin);
                    }
                    for remote in ordered {
                        let candidate = format!("{remote}/{branch}");
                        if remote_branch_exists(project, &candidate).await? {
                            matched = Some((format!("refs/remotes/{candidate}"), branch.clone()));
                            break;
                        }
                    }
                }
                let Some((remote_ref, local)) = matched else {
                    return Err(format!("branch `{branch}` does not exist"));
                };
                validate_branch(project, &local).await?;
                if local_branch_exists(project, &local).await? {
                    if let Some(at) = checked_out_at(project, &local).await? {
                        return Err(format!(
                            "branch `{local}` is already checked out at `{}`",
                            at.display()
                        ));
                    }
                    let commit = resolve_commit(project, &format!("refs/heads/{local}"))
                        .await?
                        .ok_or_else(|| format!("branch `{local}` does not resolve to a commit"))?;
                    (local, commit, false, None)
                } else {
                    let commit = resolve_commit(project, &remote_ref)
                        .await?
                        .ok_or_else(|| format!("branch `{branch}` does not resolve to a commit"))?;
                    (local, commit, true, Some(remote_ref))
                }
            }
        }
    };

    add_prepared(
        project,
        root,
        &common,
        &prefix,
        &local_branch,
        &base_commit,
        create_branch,
        track_remote.as_deref(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn add_prepared(
    project: &Path,
    root: &Path,
    common: &Path,
    prefix: &str,
    local_branch: &str,
    base_commit: &str,
    create_branch: bool,
    track_remote: Option<&str>,
) -> Result<Worktree, String> {
    let root_abs = make_absolute(root)?;
    let root_norm = normalize_lexical(&root_abs);
    let root_existed = tokio::fs::symlink_metadata(&root_norm).await.is_ok();
    tokio::fs::create_dir_all(&root_norm)
        .await
        .map_err(|e| format!("could not create `{}`: {e}", root_norm.display()))?;
    let root_canon = canonical(&root_norm)
        .await
        .map_err(|e| format!("could not resolve `{}`: {e}", root_norm.display()))?;

    let hash = format!(
        "{:016x}",
        xxhash_rust::xxh64::xxh64(common.to_string_lossy().as_bytes(), 0)
    );
    let folder = branch_folder(local_branch);
    let hash_dir = root_norm.join(&hash);
    let mut created_hash_dir = false;
    match tokio::fs::symlink_metadata(&hash_dir).await {
        Ok(md) => {
            if md.file_type().is_symlink() || !md.is_dir() {
                cleanup_hash_root(&hash_dir, false, &root_norm, root_existed).await;
                return Err(format!(
                    "`{}` exists and is not a directory",
                    hash_dir.display()
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Err(e) = tokio::fs::create_dir(&hash_dir).await {
                cleanup_hash_root(&hash_dir, false, &root_norm, root_existed).await;
                return Err(format!("could not create `{}`: {e}", hash_dir.display()));
            }
            created_hash_dir = true;
        }
        Err(e) => {
            cleanup_hash_root(&hash_dir, created_hash_dir, &root_norm, root_existed).await;
            return Err(format!("could not inspect `{}`: {e}", hash_dir.display()));
        }
    }
    if !canonical_best(&hash_dir).starts_with(&root_canon) {
        cleanup_hash_root(&hash_dir, created_hash_dir, &root_norm, root_existed).await;
        return Err(format!(
            "`{}` is outside the worktrees root",
            hash_dir.display()
        ));
    }
    let dest = root_norm.join(&hash).join(&folder);
    match tokio::fs::symlink_metadata(&dest).await {
        Ok(_) => {
            cleanup_hash_root(&hash_dir, created_hash_dir, &root_norm, root_existed).await;
            return Err(format!("`{}` already exists", dest.display()));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            cleanup_hash_root(&hash_dir, created_hash_dir, &root_norm, root_existed).await;
            return Err(format!("could not inspect `{}`: {e}", dest.display()));
        }
    }
    let sidecar_path = sidecar_path(&root_norm, hash.as_ref(), folder.as_ref());

    let mut args: Vec<String> = vec!["worktree".into(), "add".into()];
    if create_branch {
        args.push("-b".into());
        args.push(local_branch.to_string());
        if track_remote.is_some() {
            args.push("--track".into());
        } else {
            args.push("--no-track".into());
        }
    }
    args.push("--".into());
    args.push(dest.to_string_lossy().into_owned());
    if let Some(remote) = track_remote {
        args.push(remote.to_string());
    } else if create_branch {
        args.push(base_commit.to_string());
    } else {
        args.push(local_branch.to_string());
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = run_git(project, &arg_refs, Mode::Checkout, MAX_OUTPUT).await;
    let out = match out {
        Ok(out) => out,
        Err(e) => {
            rollback_worktree(
                common,
                &dest,
                &root_canon,
                &root_norm,
                &hash_dir,
                created_hash_dir,
                root_existed,
                &sidecar_path,
                created_branch_name(create_branch, local_branch),
            )
            .await;
            return Err(e);
        }
    };
    if !out.success {
        let msg = out.err();
        rollback_worktree(
            common,
            &dest,
            &root_canon,
            &root_norm,
            &hash_dir,
            created_hash_dir,
            root_existed,
            &sidecar_path,
            created_branch_name(create_branch, local_branch),
        )
        .await;
        return Err(msg);
    }

    // Mark the worktree as ours in its own git admin directory and remember where its repo is
    // so a later removal can finish even after the directory itself is gone.
    let admin = match run_git(
        &dest,
        &["rev-parse", "--absolute-git-dir"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
    {
        Ok(o) if o.success => PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()),
        Ok(o) => {
            let msg = o.err();
            rollback_worktree(
                common,
                &dest,
                &root_canon,
                &root_norm,
                &hash_dir,
                created_hash_dir,
                root_existed,
                &sidecar_path,
                created_branch_name(create_branch, local_branch),
            )
            .await;
            return Err(msg);
        }
        Err(e) => {
            rollback_worktree(
                common,
                &dest,
                &root_canon,
                &root_norm,
                &hash_dir,
                created_hash_dir,
                root_existed,
                &sidecar_path,
                created_branch_name(create_branch, local_branch),
            )
            .await;
            return Err(e);
        }
    };
    let marker = serde_json::json!({
        "branch": local_branch,
        "base": base_commit,
    })
    .to_string();
    if let Err(e) = tokio::fs::write(admin.join(MARKER), marker).await {
        rollback_worktree(
            common,
            &dest,
            &root_canon,
            &root_norm,
            &hash_dir,
            created_hash_dir,
            root_existed,
            &sidecar_path,
            created_branch_name(create_branch, local_branch),
        )
        .await;
        return Err(format!("could not mark the worktree: {e}"));
    }

    let project_rel = prefix.trim_end_matches('/');
    let workspace_path = if project_rel.is_empty() {
        dest.clone()
    } else {
        let rel_path = Path::new(project_rel);
        if !rel_path
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        {
            rollback_worktree(
                common,
                &dest,
                &root_canon,
                &root_norm,
                &hash_dir,
                created_hash_dir,
                root_existed,
                &sidecar_path,
                created_branch_name(create_branch, local_branch),
            )
            .await;
            return Err(format!("invalid project folder `{project_rel}`"));
        }
        let folder_path = dest.join(rel_path);
        let exists = tokio::fs::metadata(&folder_path)
            .await
            .map(|m| m.is_dir())
            .unwrap_or(false);
        if !exists {
            rollback_worktree(
                common,
                &dest,
                &root_canon,
                &root_norm,
                &hash_dir,
                created_hash_dir,
                root_existed,
                &sidecar_path,
                created_branch_name(create_branch, local_branch),
            )
            .await;
            return Err(format!(
                "the project folder `{project_rel}` is not in the new worktree"
            ));
        }
        folder_path
    };
    let worktree_canon = match canonical(&dest).await {
        Ok(p) if p.starts_with(&root_canon) && p != root_canon => p,
        _ => {
            rollback_worktree(
                common,
                &dest,
                &root_canon,
                &root_norm,
                &hash_dir,
                created_hash_dir,
                root_existed,
                &sidecar_path,
                created_branch_name(create_branch, local_branch),
            )
            .await;
            return Err(format!(
                "`{}` is outside the worktrees root",
                dest.display()
            ));
        }
    };
    let sidecar = Sidecar {
        common: common.to_string_lossy().into_owned(),
        worktree: worktree_canon.to_string_lossy().into_owned(),
        branch: local_branch.to_string(),
    };
    let sidecar_text = serde_json::to_string(&sidecar)
        .map_err(|e| format!("could not write worktree metadata: {e}"))?;
    if let Err(e) = tokio::fs::write(&sidecar_path, sidecar_text).await {
        rollback_worktree(
            common,
            &dest,
            &root_canon,
            &root_norm,
            &hash_dir,
            created_hash_dir,
            root_existed,
            &sidecar_path,
            created_branch_name(create_branch, local_branch),
        )
        .await;
        return Err(format!("could not write worktree metadata: {e}"));
    }
    Ok(Worktree {
        path: workspace_path,
        branch: local_branch.to_string(),
        base: base_commit.to_string(),
    })
}

fn created_branch_name(create_branch: bool, branch: &str) -> Option<String> {
    create_branch.then(|| branch.to_string())
}

async fn cleanup_hash_root(
    hash_dir: &Path,
    created_hash_dir: bool,
    root_norm: &Path,
    root_existed: bool,
) {
    if created_hash_dir {
        let _ = tokio::fs::remove_dir(hash_dir).await;
    }
    if !root_existed {
        let _ = tokio::fs::remove_dir(root_norm).await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn rollback_worktree(
    common: &Path,
    dest: &Path,
    root_canon: &Path,
    root_norm: &Path,
    hash_dir: &Path,
    created_hash_dir: bool,
    root_existed: bool,
    sidecar: &Path,
    created_branch: Option<String>,
) {
    let git_dir_arg = format!("--git-dir={}", common.display());
    let dest_canon = canonical_best(dest);
    let dest_arg = dest_canon.to_string_lossy().into_owned();
    let _ = run_git(
        root_norm,
        &[
            &git_dir_arg,
            "worktree",
            "remove",
            "--force",
            "--force",
            "--",
            &dest_arg,
        ],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await;
    if tokio::fs::symlink_metadata(dest).await.is_ok()
        && canonical_best(dest).starts_with(root_canon)
    {
        let _ = remove_tree_no_follow(dest).await;
    }
    let _ = run_git(
        root_norm,
        &[
            &git_dir_arg,
            "worktree",
            "remove",
            "--force",
            "--force",
            "--",
            &dest_arg,
        ],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await;
    if let Some(branch) = created_branch {
        // Never remove a branch that existed before; only the one this call created.
        let refname = format!("refs/heads/{branch}");
        let _ = run_git(
            root_norm,
            &[&git_dir_arg, "update-ref", "-d", &refname],
            Mode::Read,
            MAX_OUTPUT,
        )
        .await;
        let section = format!("branch.{branch}");
        let _ = run_git(
            root_norm,
            &[&git_dir_arg, "config", "--remove-section", &section],
            Mode::Read,
            MAX_OUTPUT,
        )
        .await;
    }
    let _ = tokio::fs::remove_file(sidecar).await;
    cleanup_hash_root(hash_dir, created_hash_dir, root_norm, root_existed).await;
}

fn branch_folder(branch: &str) -> String {
    if branch.contains('/') {
        let flat = branch.replace('/', "-");
        let hash = xxhash_rust::xxh32::xxh32(branch.as_bytes(), 0);
        format!("{flat}-{hash:08x}")
    } else {
        branch.to_string()
    }
}

async fn validate_branch(repo: &Path, branch: &str) -> Result<(), String> {
    if branch.is_empty() || branch == "HEAD" || branch.starts_with('-') || branch.contains('\0') {
        return Err(format!("`{branch}` is not a valid branch name"));
    }
    let refname = format!("refs/heads/{branch}");
    let out = run_git(
        repo,
        &["check-ref-format", &refname],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !out.success {
        return Err(format!("`{branch}` is not a valid branch name"));
    }
    Ok(())
}

async fn is_ref(repo: &Path, refname: &str) -> Result<bool, String> {
    let out = run_git(
        repo,
        &["show-ref", "--verify", "--quiet", refname],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    Ok(out.success)
}

async fn local_branch_exists(repo: &Path, branch: &str) -> Result<bool, String> {
    is_ref(repo, &format!("refs/heads/{branch}")).await
}

async fn remote_branch_exists(repo: &Path, branch: &str) -> Result<bool, String> {
    is_ref(repo, &format!("refs/remotes/{branch}")).await
}

async fn remote_names(repo: &Path) -> Result<Vec<String>, String> {
    let out = run_git(repo, &["remote"], Mode::Read, MAX_OUTPUT).await?;
    if !out.success {
        return Err(out.err());
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect())
}

async fn resolve_commit(repo: &Path, rev: &str) -> Result<Option<String>, String> {
    let spec = format!("{rev}^{{commit}}");
    let out = run_git(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &spec,
        ],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !out.success {
        return Ok(None);
    }
    let commit = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!commit.is_empty()).then_some(commit))
}

async fn checked_out_at(repo: &Path, branch: &str) -> Result<Option<PathBuf>, String> {
    let refname = format!("refs/heads/{branch}");
    let entries = worktree_entries(repo).await?;
    Ok(entries
        .into_iter()
        .find(|e| e.branch.as_deref() == Some(refname.as_str()))
        .map(|e| e.path))
}

async fn worktree_entries(repo: &Path) -> Result<Vec<WorktreeEntry>, String> {
    let out = run_git(
        repo,
        &["worktree", "list", "--porcelain", "-z"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !out.success {
        return Err(out.err());
    }
    Ok(parse_worktrees(&out.stdout))
}

#[derive(Debug, Clone, Default)]
struct WorktreeEntry {
    path: PathBuf,
    branch: Option<String>,
    bare: bool,
}

fn parse_worktrees(stdout: &[u8]) -> Vec<WorktreeEntry> {
    let mut entries = Vec::new();
    let mut current: Option<WorktreeEntry> = None;
    for token in stdout.split(|b| *b == 0) {
        if token.is_empty() {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            continue;
        }
        let text = String::from_utf8_lossy(token);
        if let Some(rest) = text.strip_prefix("worktree ") {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            current = Some(WorktreeEntry {
                path: PathBuf::from(rest),
                branch: None,
                bare: false,
            });
        } else if let Some(entry) = current.as_mut() {
            if let Some(rest) = text.strip_prefix("branch ") {
                entry.branch = Some(rest.to_string());
            } else if text == "bare" {
                entry.bare = true;
            }
        }
    }
    if let Some(entry) = current {
        entries.push(entry);
    }
    entries
}

/// What removing `path` would lose (uncommitted files, commits on no branch), one line each.
/// Fails closed: anything that cannot be checked is a warning.
pub async fn at_risk(path: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    let root_out = match run_git(
        path,
        &["rev-parse", "--show-toplevel"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
    {
        Ok(out) if out.success => out,
        Ok(out) => {
            warnings.push(format!(
                "could not check `{}`: {}",
                path.display(),
                out.err()
            ));
            return warnings;
        }
        Err(e) => {
            warnings.push(format!("could not check `{}`: {e}", path.display()));
            return warnings;
        }
    };
    let root = PathBuf::from(String::from_utf8_lossy(&root_out.stdout).trim());
    let inside = run_git(
        &root,
        &["rev-parse", "--is-inside-work-tree"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await;
    match inside {
        Ok(out) if out.success && String::from_utf8_lossy(&out.stdout).trim() == "true" => {}
        Ok(out) => {
            warnings.push(format!(
                "could not check `{}`: {}",
                path.display(),
                out.err()
            ));
            return warnings;
        }
        Err(e) => {
            warnings.push(format!("could not check `{}`: {e}", path.display()));
            return warnings;
        }
    }
    let gitdir = match run_git(
        &root,
        &["rev-parse", "--absolute-git-dir"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
    {
        Ok(out) if out.success => Some(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())),
        Ok(out) => {
            warnings.push(format!("could not check worktree state: {}", out.err()));
            None
        }
        Err(e) => {
            warnings.push(format!("could not check worktree state: {e}"));
            None
        }
    };
    if let Some(gitdir) = &gitdir {
        check_state_file(
            &gitdir.join("MERGE_HEAD"),
            "merge in progress",
            &mut warnings,
        )
        .await;
        for rebase in ["rebase-merge", "rebase-apply"] {
            check_state_file(&gitdir.join(rebase), "rebase in progress", &mut warnings).await;
        }
    }

    check_dirty_files(&root, &mut warnings).await;
    check_submodules(&root, "", 0, &mut warnings).await;
    check_detached_commits(&root, &mut warnings).await;
    warnings
}

async fn check_state_file(path: &Path, message: &str, warnings: &mut Vec<String>) {
    match tokio::fs::symlink_metadata(path).await {
        Ok(_) => warnings.push(message.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => warnings.push(format!("could not check if {message}: {e}")),
    }
}

async fn check_dirty_files(root: &Path, warnings: &mut Vec<String>) {
    let out = run_git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignore-submodules=all",
            "--no-renames",
        ],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await;
    let out = match out {
        Ok(out) if out.success => out,
        Ok(out) => {
            warnings.push(format!(
                "could not check uncommitted changes: {}",
                out.err()
            ));
            return;
        }
        Err(e) => {
            warnings.push(format!("could not check uncommitted changes: {e}"));
            return;
        }
    };
    if out.truncated {
        warnings.push("too many uncommitted changes to list them all".into());
    }
    let tokens: Vec<&[u8]> = out.stdout.split(|b| *b == 0).collect();
    let mut i = 0;
    let mut listed = 0usize;
    let mut omitted = 0usize;
    while i < tokens.len() {
        let token = tokens[i];
        if token.len() < 3 {
            i += 1;
            continue;
        }
        let xy = &token[..2];
        let path_bytes = &token[3..];
        let path = String::from_utf8_lossy(path_bytes);
        let mut next = i + 1;
        if (xy[0] == b'R' || xy[0] == b'C' || xy[1] == b'R' || xy[1] == b'C') && next < tokens.len()
        {
            next += 1;
        }
        i = next;
        if listed >= 200 {
            omitted += 1;
            continue;
        }
        listed += 1;
        if xy == b"??" {
            warnings.push(format!("untracked file: {path}"));
        } else {
            warnings.push(format!("uncommitted changes: {path}"));
        }
    }
    if omitted > 0 {
        warnings.push(format!("and {omitted} more uncommitted files"));
    }
}

async fn ls_tree_gitlinks(
    repo: &Path,
    warnings: &mut Vec<String>,
) -> Option<Vec<(String, String)>> {
    let out = match run_git(repo, &["ls-files", "--stage", "-z"], Mode::Read, MAX_OUTPUT).await {
        Ok(out) if out.success => out,
        Ok(out) => {
            warnings.push(format!("could not check submodules: {}", out.err()));
            return None;
        }
        Err(e) => {
            warnings.push(format!("could not check submodules: {e}"));
            return None;
        }
    };
    if out.truncated {
        warnings.push("could not check all submodules: too many files".into());
    }
    let mut links = Vec::new();
    for record in out.stdout.split(|b| *b == 0) {
        if record.is_empty() {
            continue;
        }
        let Some(tab) = record.iter().position(|b| *b == b'\t') else {
            continue;
        };
        let meta = String::from_utf8_lossy(&record[..tab]);
        let path = String::from_utf8_lossy(&record[tab + 1..]).into_owned();
        let mut parts = meta.split_whitespace();
        let mode = parts.next().unwrap_or("");
        let sha = parts.next().unwrap_or("");
        if mode == "160000" && !sha.is_empty() {
            links.push((path, sha.to_string()));
        }
    }
    Some(links)
}

fn check_submodules<'a>(
    repo: &'a Path,
    prefix: &'a str,
    depth: usize,
    warnings: &'a mut Vec<String>,
) -> futures_util::future::BoxFuture<'a, ()> {
    Box::pin(async move {
        if depth > 4 {
            warnings.push(format!(
                "could not check nested submodules under `{prefix}`: too deep"
            ));
            return;
        }
        let Some(links) = ls_tree_gitlinks(repo, warnings).await else {
            return;
        };
        for (rel, index_sha) in links {
            let display = if prefix.is_empty() {
                rel.clone()
            } else {
                format!("{prefix}/{rel}")
            };
            let sub_path = repo.join(&rel);
            let exists = tokio::fs::symlink_metadata(&sub_path)
                .await
                .map(|m| m.is_dir())
                .unwrap_or(false);
            if !exists {
                continue;
            }
            if tokio::fs::symlink_metadata(sub_path.join(".git"))
                .await
                .is_err()
            {
                let populated = match tokio::fs::read_dir(&sub_path).await {
                    Ok(mut rd) => matches!(rd.next_entry().await, Ok(Some(_))),
                    Err(_) => true,
                };
                if populated {
                    warnings.push(format!(
                        "submodule `{display}` is not initialized but its folder is not empty"
                    ));
                }
                continue;
            }
            let head = match run_git(
                &sub_path,
                &["rev-parse", "--verify", "--quiet", "HEAD"],
                Mode::Read,
                MAX_OUTPUT,
            )
            .await
            {
                Ok(out) if out.success => String::from_utf8_lossy(&out.stdout).trim().to_string(),
                Ok(_) => continue,
                Err(e) => {
                    warnings.push(format!("could not check submodule `{display}`: {e}"));
                    continue;
                }
            };
            if !head.is_empty() && !head.eq_ignore_ascii_case(&index_sha) {
                warnings.push(format!(
                    "submodule `{display}` is checked out at a different commit"
                ));
            }
            let dirty = run_git(
                &sub_path,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--untracked-files=all",
                    "--ignore-submodules=all",
                    "--no-renames",
                ],
                Mode::Read,
                MAX_OUTPUT,
            )
            .await;
            match dirty {
                Ok(out) if out.success => {
                    if out.truncated || out.stdout.iter().any(|b| *b != 0) {
                        warnings.push(format!("submodule `{display}` has uncommitted changes"));
                    }
                }
                Ok(out) => warnings.push(format!(
                    "could not check submodule `{display}`: {}",
                    out.err()
                )),
                Err(e) => warnings.push(format!("could not check submodule `{display}`: {e}")),
            }
            check_submodules(&sub_path, &display, depth + 1, warnings).await;
        }
    })
}

async fn check_detached_commits(root: &Path, warnings: &mut Vec<String>) {
    let head = match run_git(
        root,
        &["rev-parse", "--verify", "--quiet", "HEAD"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
    {
        Ok(out) => out,
        Err(e) => {
            warnings.push(format!("could not check unreachable commits: {e}"));
            return;
        }
    };
    if !head.success {
        // An unborn branch has no commits to lose; a corrupt detached HEAD is worth checking.
        let sym = run_git(
            root,
            &["symbolic-ref", "--quiet", "HEAD"],
            Mode::Read,
            MAX_OUTPUT,
        )
        .await;
        match sym {
            Ok(out) if out.success => {
                let target = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !target.is_empty() && is_ref(root, &target).await.unwrap_or(false) {
                    warnings.push("could not check unreachable commits: HEAD is invalid".into());
                }
            }
            Ok(_) => warnings.push("could not check unreachable commits: HEAD is invalid".into()),
            Err(e) => warnings.push(format!("could not check unreachable commits: {e}")),
        }
        return;
    }
    let count_out = run_git(
        root,
        &[
            "rev-list",
            "--count",
            "HEAD",
            "--not",
            "--branches",
            "--remotes",
        ],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await;
    let count: u64 = match count_out {
        Ok(out) if out.success => String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .unwrap_or(u64::MAX),
        Ok(out) => {
            warnings.push(format!(
                "could not check unreachable commits: {}",
                out.err()
            ));
            return;
        }
        Err(e) => {
            warnings.push(format!("could not check unreachable commits: {e}"));
            return;
        }
    };
    if count == 0 {
        return;
    }
    let list = run_git(
        root,
        &[
            "log",
            "-n",
            "20",
            "--format=%h%x00%s",
            "HEAD",
            "--not",
            "--branches",
            "--remotes",
        ],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await;
    let mut shown = 0u64;
    match list {
        Ok(out) if out.success => {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let (short, subject) = line.split_once('\0').unwrap_or((line, ""));
                if short.is_empty() {
                    continue;
                }
                shown += 1;
                warnings.push(format!(
                    "commit {short} is not reachable from any branch or remote: {subject}"
                ));
            }
        }
        Ok(out) => warnings.push(format!(
            "could not list commits not on a branch: {}",
            out.err()
        )),
        Err(e) => warnings.push(format!("could not list commits not on a branch: {e}")),
    }
    if count > shown {
        warnings.push(format!(
            "and {} more commits not reachable from any branch or remote",
            count - shown
        ));
    }
}

/// Remove a worktree [`add_worktree`] made. Refuses any other directory. Its branch stays.
pub async fn remove_worktree(path: &Path, root: &Path) -> Result<(), String> {
    let root_abs = make_absolute(root)?;
    let path_abs = make_absolute(path)?;
    let root_given = normalize_lexical(&root_abs);
    let path_given = normalize_lexical(&path_abs);
    let (root_norm, path_norm) = match path_given.strip_prefix(&root_given) {
        Ok(_) => (root_given, path_given),
        Err(_) => {
            // The caller may spell the root or path through a symlink differently; compare the
            // resolved forms, then still enforce the no-symlink rules below.
            let root_canon = canonical(&root_given).await.map_err(|e| {
                format!("worktrees root `{}` is not available: {e}", root.display())
            })?;
            let path_canon = canonical_best(&path_given);
            if !path_canon.starts_with(&root_canon) || path_canon == root_canon {
                return Err(format!(
                    "refusing to remove `{}`: it is outside the worktrees root",
                    path.display()
                ));
            }
            (root_canon, path_canon)
        }
    };
    let rel = path_norm.strip_prefix(&root_norm).map_err(|_| {
        format!(
            "refusing to remove `{}`: it is outside the worktrees root",
            path.display()
        )
    })?;
    let comps: Vec<&OsStr> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n),
            _ => None,
        })
        .collect();
    if comps.len() < 2 {
        return Err(format!(
            "refusing to remove `{}`: it is not a wot worktree",
            path.display()
        ));
    }
    let hash_os = comps[0];
    let folder_os = comps[1];
    let hash_dir = root_norm.join(hash_os);
    let wt_root_norm = hash_dir.join(folder_os);
    if !path_norm.starts_with(&wt_root_norm) {
        return Err(format!(
            "refusing to remove `{}`: it is not a wot worktree",
            path.display()
        ));
    }

    let root_meta = tokio::fs::metadata(&root_norm)
        .await
        .map_err(|e| format!("worktrees root `{}` is not available: {e}", root.display()))?;
    if !root_meta.is_dir() {
        return Err(format!(
            "worktrees root `{}` is not a directory",
            root.display()
        ));
    }
    let root_canon = canonical(&root_norm)
        .await
        .map_err(|e| format!("could not resolve `{}`: {e}", root_norm.display()))?;
    ensure_no_symlink_below(&root_norm, &wt_root_norm).await?;
    ensure_no_symlink_below(&root_norm, &path_norm).await?;
    ensure_existing_ancestor_under(&root_canon, &wt_root_norm).await?;
    ensure_existing_ancestor_under(&root_canon, &path_norm).await?;
    let wt_canon_expected = canonical_best(&wt_root_norm);
    if !wt_canon_expected.starts_with(&root_canon) || wt_canon_expected == root_canon {
        return Err(format!(
            "refusing to remove `{}`: it is outside the worktrees root",
            path.display()
        ));
    }

    let sidecar_file = sidecar_path(&root_norm, hash_os, folder_os);
    let sidecar = read_sidecar(&sidecar_file).await;
    let mut common: Option<PathBuf> = sidecar.as_ref().map(|s| PathBuf::from(&s.common));
    let mut sidecar_worktree_ok = false;
    if let Some(s) = &sidecar {
        let sw = normalize_lexical(Path::new(&s.worktree));
        if canonical_best(&sw) == wt_canon_expected && wt_canon_expected.starts_with(&root_canon) {
            sidecar_worktree_ok = true;
        }
    }

    // Prefer what git itself says when the directory is still usable.
    let probe = if tokio::fs::symlink_metadata(&wt_root_norm).await.is_ok() {
        Some(wt_root_norm.as_path())
    } else if tokio::fs::symlink_metadata(&path_norm).await.is_ok() {
        Some(path_norm.as_path())
    } else {
        None
    };
    if let Some(probe) = probe
        && let Some(found) = probe_common(probe, &wt_canon_expected).await
    {
        common = Some(found);
    }

    let dir_exists = tokio::fs::symlink_metadata(&wt_root_norm)
        .await
        .map(|_| true)
        .unwrap_or(false);

    let Some(common) = common else {
        if !dir_exists && sidecar_worktree_ok {
            let _ = tokio::fs::remove_file(&sidecar_file).await;
            let _ = tokio::fs::remove_dir(&hash_dir).await;
            return Ok(());
        }
        return Err(format!(
            "refusing to remove `{}`: could not find its repository",
            path.display()
        ));
    };
    let common = canonical(&common)
        .await
        .map_err(|e| format!("could not resolve repository `{}`: {e}", common.display()))?;
    let git_dir_arg = format!("--git-dir={}", common.display());
    let list_out = run_git(
        &root_norm,
        &[&git_dir_arg, "worktree", "list", "--porcelain", "-z"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !list_out.success {
        return Err(list_out.err());
    }
    let entries = parse_worktrees(&list_out.stdout);
    let listed = entries.iter().find(|e| {
        paths_same(&e.path, &wt_root_norm) || canonical_best(&e.path) == wt_canon_expected
    });

    let Some(entry) = listed else {
        if !dir_exists && sidecar_worktree_ok {
            let _ = tokio::fs::remove_file(&sidecar_file).await;
            let _ = tokio::fs::remove_dir(&hash_dir).await;
            return Ok(());
        }
        return Err(format!(
            "refusing to remove `{}`: it is not a registered worktree",
            path.display()
        ));
    };
    if !canonical_best(&entry.path).starts_with(&root_canon) {
        return Err(format!(
            "refusing to remove `{}`: it is outside the worktrees root",
            path.display()
        ));
    }

    let admin_dir = find_admin_dir(&common, &entry.path, &wt_root_norm).await;
    let Some(admin_dir) = admin_dir else {
        return Err(format!(
            "refusing to remove `{}`: could not find its git metadata",
            path.display()
        ));
    };
    let marker = tokio::fs::symlink_metadata(admin_dir.join(MARKER)).await;
    let has_marker = matches!(marker, Ok(ref m) if m.file_type().is_file());
    if !has_marker {
        return Err(format!(
            "refusing to remove `{}`: it was not created by wot",
            path.display()
        ));
    }

    // Delete the directory without following symlinks, then let git drop its registration.
    remove_tree_no_follow(&wt_root_norm).await?;
    let listed_path = entry.path.to_string_lossy().into_owned();
    let remove_out = run_git(
        &root_norm,
        &[
            &git_dir_arg,
            "worktree",
            "remove",
            "--force",
            "--force",
            "--",
            &listed_path,
        ],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !remove_out.success {
        return Err(remove_out.err());
    }
    let _ = tokio::fs::remove_file(&sidecar_file).await;
    let _ = tokio::fs::remove_dir(&hash_dir).await;
    Ok(())
}

async fn probe_common(probe: &Path, expected_top: &Path) -> Option<PathBuf> {
    let top_out = run_git(
        probe,
        &["rev-parse", "--show-toplevel"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
    .ok()?;
    if !top_out.success {
        return None;
    }
    let top = PathBuf::from(String::from_utf8_lossy(&top_out.stdout).trim());
    if canonical_best(&top) != expected_top {
        return None;
    }
    let common_out = run_git(
        probe,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
    .ok()?;
    if !common_out.success {
        return None;
    }
    let p = PathBuf::from(String::from_utf8_lossy(&common_out.stdout).trim());
    Some(canonical(&p).await.unwrap_or(p))
}

async fn read_sidecar(path: &Path) -> Option<Sidecar> {
    let md = tokio::fs::symlink_metadata(path).await.ok()?;
    if !md.file_type().is_file() {
        return None;
    }
    let bytes = tokio::fs::read(path).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn sidecar_path(root: &Path, hash: &OsStr, folder: &OsStr) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(folder);
    name.push(".wot.json");
    root.join(hash).join(name)
}

async fn find_admin_dir(common: &Path, listed_path: &Path, wt_root: &Path) -> Option<PathBuf> {
    if let Ok(out) = run_git(
        listed_path,
        &["rev-parse", "--absolute-git-dir"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
        && out.success
    {
        let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        if p.starts_with(common) {
            return Some(p);
        }
    }
    if let Ok(out) = run_git(
        wt_root,
        &["rev-parse", "--absolute-git-dir"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await
        && out.success
    {
        let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        if p.starts_with(common) {
            return Some(p);
        }
    }
    let worktrees = common.join("worktrees");
    let mut rd = tokio::fs::read_dir(&worktrees).await.ok()?;
    while let Ok(Some(entry)) = rd.next_entry().await {
        let admin = entry.path();
        let gitdir_file = admin.join("gitdir");
        let Ok(text) = tokio::fs::read_to_string(&gitdir_file).await else {
            continue;
        };
        let target = PathBuf::from(text.trim_end_matches(['\r', '\n']));
        let Some(parent) = target.parent() else {
            continue;
        };
        if paths_same(parent, listed_path) || canonical_best(parent) == canonical_best(wt_root) {
            return Some(admin);
        }
    }
    None
}

async fn ensure_no_symlink_below(root: &Path, target: &Path) -> Result<(), String> {
    let rel = target.strip_prefix(root).map_err(|_| {
        format!(
            "refusing to touch `{}`: it is outside `{}`",
            target.display(),
            root.display()
        )
    })?;
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        let Component::Normal(part) = comp else {
            continue;
        };
        cur.push(part);
        match tokio::fs::symlink_metadata(&cur).await {
            Ok(md) if md.file_type().is_symlink() => {
                return Err(format!(
                    "refusing to touch `{}`: `{}` is a symlink",
                    target.display(),
                    cur.display()
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => {
                return Err(format!("could not inspect `{}`: {e}", cur.display()));
            }
        }
    }
    Ok(())
}

async fn ensure_existing_ancestor_under(root_canon: &Path, target: &Path) -> Result<(), String> {
    let mut cur = target.to_path_buf();
    loop {
        match tokio::fs::symlink_metadata(&cur).await {
            Ok(_) => {
                let canon = canonical(&cur)
                    .await
                    .map_err(|e| format!("could not resolve `{}`: {e}", cur.display()))?;
                if !canon.starts_with(root_canon) {
                    return Err(format!(
                        "refusing to touch `{}`: it resolves outside the worktrees root",
                        target.display()
                    ));
                }
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !cur.pop() {
                    return Err(format!(
                        "refusing to touch `{}`: it does not exist under the worktrees root",
                        target.display()
                    ));
                }
            }
            Err(e) => {
                return Err(format!("could not inspect `{}`: {e}", cur.display()));
            }
        }
    }
}

async fn remove_tree_no_follow(target: &Path) -> Result<(), String> {
    let meta = match tokio::fs::symlink_metadata(target).await {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("could not inspect `{}`: {e}", target.display())),
    };
    if meta.file_type().is_symlink() {
        return Err(format!("refusing to remove symlink `{}`", target.display()));
    }
    if !meta.is_dir() {
        return tokio::fs::remove_file(target)
            .await
            .map_err(|e| format!("could not remove `{}`: {e}", target.display()));
    }
    let mut stack = vec![(target.to_path_buf(), false)];
    while let Some((p, post)) = stack.pop() {
        if post {
            tokio::fs::remove_dir(&p)
                .await
                .map_err(|e| format!("could not remove `{}`: {e}", p.display()))?;
            continue;
        }
        let md = match tokio::fs::symlink_metadata(&p).await {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("could not inspect `{}`: {e}", p.display())),
        };
        if md.file_type().is_symlink() {
            tokio::fs::remove_file(&p)
                .await
                .map_err(|e| format!("could not remove `{}`: {e}", p.display()))?;
        } else if md.is_dir() {
            stack.push((p.clone(), true));
            let mut rd = tokio::fs::read_dir(&p)
                .await
                .map_err(|e| format!("could not read `{}`: {e}", p.display()))?;
            while let Some(entry) = rd
                .next_entry()
                .await
                .map_err(|e| format!("could not read `{}`: {e}", p.display()))?
            {
                stack.push((entry.path(), false));
            }
        } else {
            tokio::fs::remove_file(&p)
                .await
                .map_err(|e| format!("could not remove `{}`: {e}", p.display()))?;
        }
    }
    Ok(())
}

/// Committed and uncommitted changes since `base` (the last commit when `None`), plus untracked
/// files. Bounded.
pub async fn changes(path: &Path, base: Option<&str>) -> Result<WorkChanges, String> {
    let top = run_git(
        path,
        &["rev-parse", "--show-toplevel"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !top.success {
        return Err(top.err());
    }
    let repo_root = PathBuf::from(String::from_utf8_lossy(&top.stdout).trim());
    let prefix_out = run_git(
        path,
        &["rev-parse", "--show-prefix"],
        Mode::Read,
        MAX_OUTPUT,
    )
    .await?;
    if !prefix_out.success {
        return Err(prefix_out.err());
    }
    let prefix = String::from_utf8_lossy(&prefix_out.stdout)
        .trim()
        .to_string();
    let base_commit = match base {
        Some(b) => {
            let trimmed = b.trim();
            if trimmed.is_empty() {
                return Err("a base commit is required".into());
            }
            resolve_commit(&repo_root, trimmed)
                .await?
                .ok_or_else(|| format!("base `{trimmed}` does not resolve to a commit"))?
        }
        None => match resolve_commit(&repo_root, "HEAD").await? {
            Some(c) => c,
            None => {
                let sym = run_git(
                    &repo_root,
                    &["symbolic-ref", "--quiet", "HEAD"],
                    Mode::Read,
                    MAX_OUTPUT,
                )
                .await?;
                if !sym.success {
                    return Err("could not resolve HEAD".into());
                }
                let out = run_git(
                    &repo_root,
                    &["hash-object", "-t", "tree", "/dev/null"],
                    Mode::Read,
                    MAX_OUTPUT,
                )
                .await?;
                if !out.success {
                    return Err(out.err());
                }
                String::from_utf8_lossy(&out.stdout).trim().to_string()
            }
        },
    };
    let mut truncated = false;

    // Tracked changes: committed, staged and unstaged together, against the base commit.
    let mut name_args: Vec<String> = vec![
        "diff".into(),
        "--name-status".into(),
        "-z".into(),
        "-M".into(),
        "--no-ext-diff".into(),
        "--no-textconv".into(),
        "--no-color".into(),
        base_commit.clone(),
    ];
    if !prefix.is_empty() {
        name_args.push("--".into());
        name_args.push(prefix.clone());
    }
    let name_refs: Vec<&str> = name_args.iter().map(String::as_str).collect();
    let name_out = run_git(&repo_root, &name_refs, Mode::Read, MAX_OUTPUT).await?;
    if !name_out.success {
        return Err(name_out.err());
    }
    if name_out.truncated {
        truncated = true;
    }
    let mut meta_entries = parse_name_status(&name_out.stdout, &prefix);

    let mut num_args: Vec<String> = vec![
        "diff".into(),
        "--numstat".into(),
        "-z".into(),
        "-M".into(),
        "--no-ext-diff".into(),
        "--no-textconv".into(),
        "--no-color".into(),
        base_commit.clone(),
    ];
    if !prefix.is_empty() {
        num_args.push("--".into());
        num_args.push(prefix.clone());
    }
    let num_refs: Vec<&str> = num_args.iter().map(String::as_str).collect();
    let num_out = run_git(&repo_root, &num_refs, Mode::Read, MAX_OUTPUT).await?;
    if !num_out.success {
        return Err(num_out.err());
    }
    if num_out.truncated {
        truncated = true;
    }
    let stats = parse_numstat(&num_out.stdout, &prefix);
    for entry in &mut meta_entries {
        if let Some((added, removed)) = stats.get(&entry.path) {
            entry.added = *added;
            entry.removed = *removed;
        }
    }

    // Diff hunks for the tracked files in one command; if that is too large or does not line up,
    // fall back to one command per file.
    let mut diff_args: Vec<String> = vec![
        "diff".into(),
        "-M".into(),
        "--no-ext-diff".into(),
        "--no-textconv".into(),
        "--no-color".into(),
        "--unified=3".into(),
        base_commit.clone(),
    ];
    if !prefix.is_empty() {
        diff_args.push("--".into());
        diff_args.push(prefix.clone());
    }
    let diff_refs: Vec<&str> = diff_args.iter().map(String::as_str).collect();
    let diff_out = run_git(&repo_root, &diff_refs, Mode::Read, MAX_OUTPUT).await?;
    if !diff_out.success {
        return Err(diff_out.err());
    }
    let mut tracked_diffs: Vec<Option<String>> = vec![None; meta_entries.len()];
    let mut paired = false;
    if !diff_out.truncated {
        let sections = parse_diff_sections(&String::from_utf8_lossy(&diff_out.stdout));
        if sections.len() == meta_entries.len() {
            tracked_diffs = sections.into_iter().map(Some).collect();
            paired = true;
        }
    }
    if !paired {
        for (i, entry) in meta_entries.iter().enumerate() {
            let (diff, oversized) = per_file_diff(
                &repo_root,
                &base_commit,
                entry.repo_old_path.as_deref(),
                &entry.repo_path,
            )
            .await?;
            if oversized {
                truncated = true;
            }
            tracked_diffs[i] = Some(diff);
        }
    }

    // Untracked files.
    let mut untracked_args: Vec<String> = vec![
        "ls-files".into(),
        "--others".into(),
        "--exclude-standard".into(),
        "-z".into(),
    ];
    if !prefix.is_empty() {
        untracked_args.push("--".into());
        untracked_args.push(prefix.clone());
    }
    let untracked_refs: Vec<&str> = untracked_args.iter().map(String::as_str).collect();
    let untracked_out = run_git(&repo_root, &untracked_refs, Mode::Read, MAX_OUTPUT).await?;
    if !untracked_out.success {
        return Err(untracked_out.err());
    }
    if untracked_out.truncated {
        truncated = true;
    }
    let mut untracked_paths = Vec::new();
    for token in untracked_out.stdout.split(|b| *b == 0) {
        if token.is_empty() {
            continue;
        }
        let repo_path = String::from_utf8_lossy(token).into_owned();
        let Some(display) = strip_prefix(&repo_path, &prefix) else {
            continue;
        };
        if display.is_empty() {
            continue;
        }
        untracked_paths.push((repo_path, display));
    }
    for (repo_path, display) in untracked_paths {
        meta_entries.push(MetaEntry {
            path: display,
            old_path: None,
            repo_path,
            repo_old_path: None,
            status: "untracked",
            added: 0,
            removed: 0,
        });
        tracked_diffs.push(None);
    }

    let mut combined: Vec<CombinedEntry> = meta_entries
        .into_iter()
        .enumerate()
        .map(|(i, meta)| CombinedEntry {
            meta,
            diff: tracked_diffs.get(i).cloned().flatten(),
        })
        .collect();
    combined.sort_by(|a, b| a.meta.path.cmp(&b.meta.path));
    if combined.len() > MAX_CHANGES {
        combined.truncate(MAX_CHANGES);
        truncated = true;
    }

    let mut files = Vec::with_capacity(combined.len());
    let mut total_diff = 0usize;
    for entry in combined {
        let meta = entry.meta;
        let mut change = WorkChange {
            path: meta.path.clone(),
            old_path: meta.old_path.clone(),
            status: meta.status.to_string(),
            added: meta.added,
            removed: meta.removed,
            diff: String::new(),
        };
        let mut diff = entry.diff.unwrap_or_default();
        if meta.status == "untracked" {
            let (added, removed, generated, omitted) =
                untracked_change(&repo_root, &meta.repo_path).await;
            change.added = added;
            change.removed = removed;
            if omitted {
                truncated = true;
            }
            diff = generated;
        }
        if !diff.is_empty() {
            if diff.len() > MAX_DIFF_PER_FILE || total_diff + diff.len() > MAX_DIFF_TOTAL {
                truncated = true;
            } else {
                total_diff += diff.len();
                change.diff = diff;
            }
        }
        files.push(change);
    }
    Ok(WorkChanges { files, truncated })
}

struct MetaEntry {
    path: String,
    old_path: Option<String>,
    repo_path: String,
    repo_old_path: Option<String>,
    status: &'static str,
    added: u32,
    removed: u32,
}

struct CombinedEntry {
    meta: MetaEntry,
    diff: Option<String>,
}

fn strip_prefix(path: &str, prefix: &str) -> Option<String> {
    if prefix.is_empty() {
        Some(path.to_string())
    } else {
        path.strip_prefix(prefix).map(str::to_string)
    }
}

fn parse_name_status(stdout: &[u8], prefix: &str) -> Vec<MetaEntry> {
    let tokens: Vec<&[u8]> = stdout.split(|b| *b == 0).collect();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let token = tokens[i];
        if token.is_empty() {
            i += 1;
            continue;
        }
        let code = token[0] as char;
        if code == 'R' || code == 'C' {
            if i + 2 >= tokens.len() {
                break;
            }
            let old_repo = String::from_utf8_lossy(tokens[i + 1]).into_owned();
            let new_repo = String::from_utf8_lossy(tokens[i + 2]).into_owned();
            i += 3;
            let Some(new_path) = strip_prefix(&new_repo, prefix) else {
                continue;
            };
            if new_path.is_empty() {
                continue;
            }
            let old_path = strip_prefix(&old_repo, prefix);
            let (status, old_repo_path, old_path) = if code == 'R' {
                (
                    "renamed",
                    Some(old_repo),
                    old_path.filter(|p| !p.is_empty()),
                )
            } else {
                ("added", None, None)
            };
            entries.push(MetaEntry {
                path: new_path,
                old_path,
                repo_path: new_repo,
                repo_old_path: old_repo_path,
                status,
                added: 0,
                removed: 0,
            });
        } else {
            if i + 1 >= tokens.len() {
                break;
            }
            let repo_path = String::from_utf8_lossy(tokens[i + 1]).into_owned();
            i += 2;
            let Some(path) = strip_prefix(&repo_path, prefix) else {
                continue;
            };
            if path.is_empty() {
                continue;
            }
            let status = match code {
                'A' => "added",
                'D' => "deleted",
                _ => "modified",
            };
            entries.push(MetaEntry {
                path,
                old_path: None,
                repo_path,
                repo_old_path: None,
                status,
                added: 0,
                removed: 0,
            });
        }
    }
    entries
}

fn parse_numstat(stdout: &[u8], prefix: &str) -> HashMap<String, (u32, u32)> {
    let mut stats = HashMap::new();
    let tokens: Vec<&[u8]> = stdout.split(|b| *b == 0).collect();
    let mut i = 0;
    while i < tokens.len() {
        let token = tokens[i];
        if token.is_empty() {
            i += 1;
            continue;
        }
        let Some(tab1) = token.iter().position(|b| *b == b'\t') else {
            i += 1;
            continue;
        };
        let Some(tab2) = token[tab1 + 1..]
            .iter()
            .position(|b| *b == b'\t')
            .map(|p| tab1 + 1 + p)
        else {
            i += 1;
            continue;
        };
        let added = parse_count(&token[..tab1]);
        let removed = parse_count(&token[tab1 + 1..tab2]);
        let rest = &token[tab2 + 1..];
        let repo_path = if rest.is_empty() {
            if i + 2 >= tokens.len() {
                break;
            }
            let new_path = String::from_utf8_lossy(tokens[i + 2]).into_owned();
            i += 3;
            new_path
        } else {
            i += 1;
            String::from_utf8_lossy(rest).into_owned()
        };
        if let Some(display) = strip_prefix(&repo_path, prefix)
            && !display.is_empty()
        {
            stats.insert(display, (added, removed));
        }
    }
    stats
}

fn parse_count(bytes: &[u8]) -> u32 {
    if bytes == b"-" {
        return 0;
    }
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0)
}

fn parse_diff_sections(text: &str) -> Vec<String> {
    let mut sections = Vec::new();
    let mut current: Option<String> = None;
    let mut in_hunk = false;
    for line in text.split_inclusive('\n') {
        if line.starts_with("diff --git ")
            || line.starts_with("diff --cc ")
            || line.starts_with("diff --combined ")
        {
            if let Some(section) = current.take() {
                sections.push(section);
            }
            current = Some(String::new());
            in_hunk = false;
            continue;
        }
        let Some(section) = current.as_mut() else {
            continue;
        };
        if line.starts_with("@@ ") {
            if let Some(header) = normalize_hunk_header(line) {
                section.push_str(&header);
                in_hunk = true;
            } else {
                in_hunk = false;
            }
        } else if in_hunk {
            if line.starts_with(' ') || line.starts_with('+') || line.starts_with('-') {
                section.push_str(line);
                if !line.ends_with('\n') {
                    section.push('\n');
                }
            } else if line.starts_with('\\') {
                // Drop "\ No newline at end of file": the diff format here is hunks of +/-/space.
            } else {
                in_hunk = false;
            }
        }
    }
    if let Some(section) = current {
        sections.push(section);
    }
    sections
}

fn normalize_hunk_header(line: &str) -> Option<String> {
    let rest = line.strip_prefix("@@ ")?;
    let end = rest.find(" @@")?;
    let inner = &rest[..end];
    let mut parts = inner.split(' ');
    let old = parts.next()?.strip_prefix('-')?;
    let new = parts.next()?.strip_prefix('+')?;
    let (old_start, old_count) = parse_range(old)?;
    let (new_start, new_count) = parse_range(new)?;
    Some(format!(
        "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
    ))
}

fn parse_range(s: &str) -> Option<(u64, u64)> {
    if let Some((start, count)) = s.split_once(',') {
        Some((start.parse().ok()?, count.parse().ok()?))
    } else {
        Some((s.parse().ok()?, 1))
    }
}

async fn per_file_diff(
    repo_root: &Path,
    base: &str,
    old_repo_path: Option<&str>,
    repo_path: &str,
) -> Result<(String, bool), String> {
    let mut args: Vec<String> = vec![
        "diff".into(),
        "-M".into(),
        "--no-ext-diff".into(),
        "--no-textconv".into(),
        "--no-color".into(),
        "--unified=3".into(),
        base.to_string(),
        "--".into(),
        repo_path.to_string(),
    ];
    if let Some(old) = old_repo_path
        && old != repo_path
    {
        args.push(old.to_string());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = run_git(repo_root, &refs, Mode::Read, MAX_DIFF_PER_FILE + 1).await?;
    if !out.success {
        return Err(out.err());
    }
    if out.truncated {
        return Ok((String::new(), true));
    }
    let sections = parse_diff_sections(&String::from_utf8_lossy(&out.stdout));
    let mut diff = String::new();
    for section in sections {
        diff.push_str(&section);
    }
    Ok((diff, false))
}

async fn untracked_change(repo_root: &Path, repo_path: &str) -> (u32, u32, String, bool) {
    let rel = Path::new(repo_path);
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return (0, 0, String::new(), true);
    }
    let abs = repo_root.join(rel);
    let meta = match tokio::fs::symlink_metadata(&abs).await {
        Ok(m) => m,
        Err(_) => return (0, 0, String::new(), false),
    };
    if meta.file_type().is_symlink() {
        let target = tokio::fs::read_link(&abs)
            .await
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let lines = if target.is_empty() {
            0
        } else {
            target.split('\n').count() as u32
        };
        if lines == 0 {
            return (0, 0, String::new(), false);
        }
        let mut diff = format!("@@ -0,0 +1,{lines} @@\n");
        for line in target.split('\n') {
            diff.push('+');
            diff.push_str(line);
            diff.push('\n');
        }
        if diff.len() > MAX_DIFF_PER_FILE {
            return (lines, 0, String::new(), true);
        }
        return (lines, 0, diff, false);
    }
    if meta.is_dir() {
        return (0, 0, String::new(), false);
    }
    let size = meta.len();
    let mut file = match tokio::fs::File::open(&abs).await {
        Ok(f) => f,
        Err(_) => return (0, 0, String::new(), true),
    };
    // Peek the first bytes for binary detection and (when small) the whole content.
    let read_cap = if size <= MAX_DIFF_PER_FILE as u64 {
        size + 1
    } else {
        8000
    };
    let mut buf = Vec::new();
    if (&mut file)
        .take(read_cap.min(MAX_DIFF_PER_FILE as u64 + 1))
        .read_to_end(&mut buf)
        .await
        .is_err()
    {
        return (0, 0, String::new(), true);
    }
    let binary = buf[..buf.len().min(8000)].contains(&0);
    if binary {
        return (0, 0, String::new(), false);
    }
    if size > MAX_DIFF_PER_FILE as u64 {
        let added = if size <= MAX_UNTRACKED_COUNT {
            match tokio::fs::File::open(&abs).await {
                Ok(f) => count_lines(f).await.unwrap_or(0),
                Err(_) => 0,
            }
        } else {
            0
        };
        return (added, 0, String::new(), true);
    }
    if buf.contains(&0) {
        return (0, 0, String::new(), false);
    }
    let text = String::from_utf8_lossy(&buf);
    if text.is_empty() {
        return (0, 0, String::new(), false);
    }
    let mut added = 0u32;
    let mut diff = String::new();
    for chunk in text.split_inclusive('\n') {
        added = added.saturating_add(1);
        diff.push('+');
        if let Some(line) = chunk.strip_suffix('\n') {
            diff.push_str(line);
            diff.push('\n');
        } else {
            diff.push_str(chunk);
            diff.push('\n');
        }
    }
    let header = format!("@@ -0,0 +1,{added} @@\n");
    let mut full = header;
    full.push_str(&diff);
    if full.len() > MAX_DIFF_PER_FILE {
        return (added, 0, String::new(), true);
    }
    (added, 0, full, false)
}

async fn count_lines(mut file: tokio::fs::File) -> std::io::Result<u32> {
    use tokio::io::AsyncReadExt;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    let mut last = 0u8;
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        for b in &buf[..n] {
            if *b == b'\n' {
                total = total.saturating_add(1);
            }
        }
        last = buf[n - 1];
    }
    if last != 0 && last != b'\n' {
        total = total.saturating_add(1);
    }
    Ok(total.min(u32::MAX as u64) as u32)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Read,
    Checkout,
}

struct GitOutput {
    success: bool,
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    truncated: bool,
}

impl GitOutput {
    fn err(&self) -> String {
        let text = String::from_utf8_lossy(&self.stderr);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            match self.code {
                Some(code) => format!("git failed (exit {code})"),
                None => "git failed".into(),
            }
        } else {
            trimmed.to_string()
        }
    }
}

/// Canonical paths in the form `git` accepts.
async fn canonical(p: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    tokio::fs::canonicalize(p).await.map(crate::paths::plain)
}

fn canonical_sync(p: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p).map(crate::paths::plain)
}

#[allow(clippy::too_many_arguments)]
async fn run_git(cwd: &Path, args: &[&str], mode: Mode, limit: usize) -> Result<GitOutput, String> {
    let mut cmd = Command::new("git");
    cmd.env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    if let Some(home) = std::env::var_os("HOME") {
        cmd.env("HOME", home);
    }
    if let Some(tmp) = std::env::var_os("TMPDIR") {
        cmd.env("TMPDIR", tmp);
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        cmd.env("XDG_CONFIG_HOME", xdg);
    }
    cmd.env("LC_ALL", "C");
    cmd.env("LANG", "C");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("GIT_PAGER", "cat");
    cmd.env("PAGER", "cat");
    cmd.env("GIT_EDITOR", "false");
    match mode {
        Mode::Read => {
            cmd.env("GIT_CONFIG_GLOBAL", "/dev/null");
            cmd.env("GIT_CONFIG_NOSYSTEM", "1");
            cmd.env("GIT_OPTIONAL_LOCKS", "0");
            cmd.env("GIT_LITERAL_PATHSPECS", "1");
        }
        Mode::Checkout => {}
    }
    cmd.arg("--no-pager");
    let config: &[(&str, &str)] = &[
        ("core.pager", "cat"),
        ("core.fsmonitor", "false"),
        ("core.hooksPath", "/dev/null"),
        ("core.quotePath", "false"),
        ("color.ui", "false"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
        ("submodule.recurse", "false"),
        ("diff.noprefix", "false"),
        ("diff.mnemonicPrefix", "false"),
        ("diff.algorithm", "myers"),
        ("diff.renameLimit", "1000"),
        ("diff.renames", "true"),
        ("diff.interHunkContext", "0"),
        ("diff.ignoreSubmodules", "none"),
        ("diff.submodule", "short"),
        ("core.askPass", "false"),
        ("core.editor", "false"),
    ];
    for (key, value) in config {
        let pair = format!("{key}={value}");
        cmd.arg("-c").arg(pair);
    }
    if mode == Mode::Read {
        for (key, value) in [
            ("core.excludesFile", "/dev/null"),
            ("core.attributesFile", "/dev/null"),
        ] {
            let pair = format!("{key}={value}");
            cmd.arg("-c").arg(pair);
        }
    }
    cmd.arg("-C").arg(cwd);
    cmd.args(args);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| format!("could not run git: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let work = async {
        let (out_res, err_res, status) = tokio::join!(
            async {
                match stdout {
                    Some(s) => drain_capped(s, limit).await,
                    None => (Vec::new(), false),
                }
            },
            async {
                match stderr {
                    Some(s) => drain_capped(s, MAX_STDERR).await,
                    None => (Vec::new(), false),
                }
            },
            child.wait(),
        );
        let (stdout, truncated) = out_res;
        let (stderr, _stderr_truncated) = err_res;
        let status = status.map_err(|e| format!("could not wait for git: {e}"))?;
        Ok::<GitOutput, String>(GitOutput {
            success: status.success(),
            code: status.code(),
            stdout,
            stderr,
            truncated,
        })
    };
    match tokio::time::timeout(GIT_TIMEOUT, work).await {
        Ok(result) => result,
        Err(_) => Err(format!(
            "git {} timed out",
            args.first().copied().unwrap_or("command")
        )),
    }
}

async fn drain_capped<R: AsyncRead + Unpin>(mut reader: R, limit: usize) -> (Vec<u8>, bool) {
    let mut buf = vec![0u8; 8192];
    let mut out = Vec::new();
    let mut truncated = false;
    loop {
        match reader.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                if out.len() < limit {
                    let take = (limit - out.len()).min(n);
                    out.extend_from_slice(&buf[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (out, truncated)
}

fn make_absolute(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|d| d.join(path))
            .map_err(|e| format!("could not resolve `{}`: {e}", path.display()))
    }
}

fn make_absolute_lossy(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    let absolute = path.is_absolute();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !absolute {
                    out.push("..");
                }
            }
            Component::Normal(c) => out.push(c),
        }
    }
    out
}

fn canonical_best(path: &Path) -> PathBuf {
    let abs = normalize_lexical(&make_absolute_lossy(path));
    let mut tail: Vec<OsString> = Vec::new();
    let mut cur = abs.clone();
    loop {
        if let Ok(canon) = canonical_sync(&cur) {
            let mut out = canon;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_os_string());
                cur = parent.to_path_buf();
            }
            _ => return abs,
        }
    }
}

fn paths_same(a: &Path, b: &Path) -> bool {
    normalize_lexical(a) == normalize_lexical(b) || canonical_best(a) == canonical_best(b)
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
