//! Best-effort local Git history for memory blocks and skills.
//!
//! Each directory (`<bot>/memory/`, `<bot>/skills/`, `shared/`) gets its own tiny `.git` repo
//! when git tracking is enabled, so every edit leaves a diffable commit without touching the
//! user's project repositories. Failures are logged and ignored so missing `git` binaries never
//! break memory or skill writes.

use std::path::Path;
use std::process::Command;

/// Ensure `dir` is a git repo and commit any pending changes under it.
pub fn commit_dir(dir: &Path, message: &str) {
    if let Err(e) = try_commit(dir, message) {
        tracing::debug!(dir = %dir.display(), error = %e, "git tracking skipped");
    }
}

fn try_commit(dir: &Path, message: &str) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    if !dir.join(".git").exists() {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["init", "-q"])
            .output()?;
        if !out.status.success() {
            return Ok(());
        }
        let gi = dir.join(".gitignore");
        if !gi.exists() {
            let _ = std::fs::write(&gi, "*.tmp\n");
        }
    }
    let add = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["add", "-A"])
        .output()?;
    if !add.status.success() {
        return Ok(());
    }
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["status", "--porcelain"])
        .output()?;
    if !status.status.success() || status.stdout.is_empty() {
        return Ok(());
    }
    let _ = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=sheys-wot",
            "-c",
            "user.email=wot@local",
            "commit",
            "-q",
            "-m",
            message,
        ])
        .output()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;

    #[test]
    fn commits_changes_and_ignores_clean_tree() {
        let d = TempDir::new();
        std::fs::write(d.path().join("MEMORY.md"), "hello\n").unwrap();
        commit_dir(d.path(), "memory: update MEMORY.md");
        if !d.path().join(".git").exists() {
            // `git` not installed in this environment; best-effort no-op.
            return;
        }
        commit_dir(d.path(), "no-op");
        let log = Command::new("git")
            .arg("-C")
            .arg(d.path())
            .args(["log", "--oneline"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&log.stdout);
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("memory: update MEMORY.md"));
    }
}
