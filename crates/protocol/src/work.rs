//! Work: projects, workspaces, coding agents and terminals.
//!
//! A coding agent is an ordinary session with `kind = "work"`: its transcript, approvals, queue
//! and todos use the same [`crate::SessionEvent`]s as a chat, so clients render it with the code
//! they already have. It is *driven* by an external CLI with its own tools, never by wot's loop.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ApprovalMode, AttachmentInput, EffortChoice, SessionId, SessionStatus};

/// `SessionSummary::kind` of a coding agent's session.
pub const KIND_WORK: &str = "work";

/// A folder the user added to Work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct ProjectInfo {
    pub id: String,
    pub name: String,
    /// Absolute path.
    pub path: String,
    /// Worktrees and changes need a git repository.
    pub is_git: bool,
    /// What a new worktree is based on unless the user picks something else (e.g. `origin/main`).
    #[serde(default)]
    pub default_base: Option<String>,
    #[ts(type = "number")]
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum WorkspaceKind {
    /// The project folder itself. Never deleted by wot.
    Local,
    /// A git worktree wot made and owns.
    Worktree,
}

/// One directory agents and terminals work in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct WorkspaceInfo {
    pub id: String,
    pub project: String,
    pub title: String,
    pub kind: WorkspaceKind,
    /// Absolute path.
    pub path: String,
    #[serde(default)]
    pub branch: Option<String>,
    /// The commit-ish the worktree was made from, kept for comparing changes.
    #[serde(default)]
    pub base: Option<String>,
    /// The chat or agent that asked for it; absent when the user made it.
    #[serde(default)]
    pub created_by: Option<SessionId>,
    #[ts(type = "number")]
    pub created_at_ms: i64,
    #[ts(type = "number")]
    pub updated_at_ms: i64,
}

/// One coding agent. Its transcript is the session `session` (`Op::Subscribe`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct WorkAgentInfo {
    pub session: SessionId,
    pub workspace: String,
    pub title: String,
    /// `opencode` | `claude-code` (ids of `ProviderInfo`).
    pub provider: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<EffortChoice>,
    pub mode: ApprovalMode,
    pub status: SessionStatus,
    /// The chat or agent that started it: gets its report. Absent when the user did. Following
    /// `parent` upwards gives the whole lineage.
    #[serde(default)]
    pub parent: Option<SessionId>,
    /// The CLI's own sub-agent (e.g. Claude Code's Task): its transcript can be read, but only
    /// its parent can talk to it.
    #[serde(default)]
    pub native: bool,
    /// Why the last turn failed, until the next one starts.
    #[serde(default)]
    pub error: Option<String>,
    #[ts(type = "number")]
    pub created_at_ms: i64,
    #[ts(type = "number")]
    pub updated_at_ms: i64,
}

/// Whose directory: a workspace, or the folder a chat works in.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum WorkTarget {
    Workspace { id: String },
    Session { id: SessionId },
}

/// One shell. Lives in the daemon until closed or the daemon stops.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct TerminalInfo {
    pub id: String,
    pub target: WorkTarget,
    pub title: String,
    pub cols: u16,
    pub rows: u16,
    /// Set once the shell ended.
    #[serde(default)]
    pub exit_code: Option<i32>,
}

/// Where new work happens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum WorkPlacement {
    /// The project folder itself.
    Local,
    /// A new worktree on a new branch.
    NewWorktree {
        /// Branch, tag or commit to start from; the project's `default_base` when unset.
        #[serde(default)]
        base: Option<String>,
        /// New branch name; generated when unset.
        #[serde(default)]
        branch: Option<String>,
    },
    /// A worktree that checks out a branch that already exists.
    ExistingBranch { branch: String },
    /// A workspace that already exists.
    Workspace { id: String },
}

/// The coding agent to start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct WorkAgentSpec {
    pub provider: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<EffortChoice>,
    pub mode: ApprovalMode,
    /// The first message.
    pub text: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub attachments: Vec<AttachmentInput>,
}

/// A question a coding agent asks the user; the turn waits for `Op::AnswerQuestion`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct WorkQuestion {
    pub id: String,
    pub prompts: Vec<WorkPrompt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct WorkPrompt {
    /// Short label (may be empty).
    #[serde(default)]
    pub header: String,
    pub question: String,
    /// Empty: free text only.
    #[serde(default)]
    pub options: Vec<WorkOption>,
    /// More than one option may be picked.
    #[serde(default)]
    pub multiple: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct WorkOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

/// What changed in a workspace, compared with its base.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct WorkChanges {
    pub files: Vec<WorkChange>,
    /// Some files or diffs were left out because there is too much.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct WorkChange {
    /// Relative to the workspace, `/`-separated.
    pub path: String,
    /// Where a renamed file was.
    #[serde(default)]
    pub old_path: Option<String>,
    /// `added` | `modified` | `deleted` | `renamed` | `untracked`.
    pub status: String,
    pub added: u32,
    pub removed: u32,
    /// Unified diff hunks; empty for binary files and ones that were left out.
    #[serde(default)]
    pub diff: String,
}

/// Visible screen rows of a terminal that changed (all of them when `full`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct TerminalFrame {
    pub full: bool,
    pub cols: u16,
    pub rows: u16,
    /// Column and row of the cursor; absent while hidden.
    #[serde(default)]
    pub cursor: Option<(u16, u16)>,
    /// The program asked for application cursor keys / bracketed paste.
    #[serde(default)]
    pub app_cursor: bool,
    #[serde(default)]
    pub bracketed_paste: bool,
    /// How many lines above the live screen this frame shows, and how many there are.
    #[serde(default)]
    pub scroll: u32,
    #[serde(default)]
    pub scrollback: u32,
    pub lines: Vec<TerminalLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct TerminalLine {
    pub row: u16,
    /// Left to right from column 0; the rest of the row is blank.
    pub runs: Vec<TerminalRun>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct TerminalRun {
    pub text: String,
    /// Columns the text covers (wide characters cover two).
    pub cols: u16,
    /// `0`-`255` palette index or `#rrggbb`; absent = the theme's default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub inverse: bool,
}

/// What fills a session's context window.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct ContextUsage {
    #[ts(type = "number")]
    pub used: u64,
    /// The model's context window, when known.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub window: Option<u64>,
    /// Where automatic compaction starts, when wot (not the CLI) decides it.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub compact_at: Option<u64>,
    /// Share of input tokens read from the provider's cache, 0-100.
    #[serde(default)]
    pub cache_hit: Option<f32>,
    /// The split into parts is an estimate, scaled to `used`.
    pub estimated: bool,
    /// Largest first.
    pub parts: Vec<ContextPart>,
    /// One per model call, oldest first (the latest ones when there are many).
    pub steps: Vec<ContextStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct ContextPart {
    /// Stable id: a tool name, `messages`, `replies`, `skills`, `tools`, `mcp`, `system`,
    /// `persona`, `memory`, `summary` or `other`.
    pub key: String,
    pub label: String,
    /// Part of the fixed setup (prompt, tools, rules) rather than the conversation.
    pub setup: bool,
    #[ts(type = "number")]
    pub tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct ContextStep {
    #[ts(type = "number")]
    pub added: u64,
    #[ts(type = "number")]
    pub total: u64,
    #[ts(type = "number")]
    pub cached: u64,
    /// `ContextPart::key` of what added the most.
    pub key: String,
}
