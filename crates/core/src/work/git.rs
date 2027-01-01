//! The git behind Work: branches, worktrees and changes.
//!
//! Errors are shown to the user as they are.

use std::path::{Path, PathBuf};

use wot_protocol::WorkChanges;

const TODO: &str = "not built yet";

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
pub async fn inspect(_path: &Path) -> Result<Option<Repo>, String> {
    Err(TODO.into())
}

/// Local and remote branches, most recently committed first, without duplicates.
pub async fn branches(_repo: &Path) -> Result<Vec<String>, String> {
    Err(TODO.into())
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

/// Make a worktree of `project` in `<root>/<hash of the repo>/<branch>` and mark it as wot's.
/// Leaves nothing behind when it fails.
pub async fn add_worktree(
    _project: &Path,
    _root: &Path,
    _checkout: Checkout,
) -> Result<Worktree, String> {
    Err(TODO.into())
}

/// What removing `path` would lose (uncommitted files, commits on no branch), one line each.
/// Fails closed: anything that cannot be checked is a warning.
pub async fn at_risk(_path: &Path) -> Vec<String> {
    vec![TODO.into()]
}

/// Remove a worktree [`add_worktree`] made. Refuses any other directory. Its branch stays.
pub async fn remove_worktree(_path: &Path, _root: &Path) -> Result<(), String> {
    Err(TODO.into())
}

/// Committed and uncommitted changes since `base` (the last commit when `None`), plus untracked
/// files. Bounded.
pub async fn changes(_path: &Path, _base: Option<&str>) -> Result<WorkChanges, String> {
    Err(TODO.into())
}
