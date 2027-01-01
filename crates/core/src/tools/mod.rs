//! The core file/shell tools: `read`, `write`, `edit`, `bash`, plus the always-registered
//! `react`. Everything else loads lazily.

pub mod background;
pub mod bash;
pub mod delegate;
pub mod fs;
pub mod hashline;
pub mod http;
pub mod internals;
pub mod job;
pub mod memory;
pub mod react;
pub mod remote;
pub mod safe_bash;
pub mod secret;
pub mod sessions;
pub mod skill;
pub mod todo;
pub mod websearch;
pub mod work;
pub mod wots;

use std::path::{Component, Path, PathBuf};

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::llm::ToolSpec;

/// Upper bound on any single tool output that enters the model context.
pub const MAX_OUTPUT_BYTES: usize = 16 * 1024;

pub struct ToolCtx {
    pub workspace: PathBuf,
    /// File tools may reach outside the workspace (quick chats work in a scratch directory).
    pub global_access: bool,
    /// Present when the wot has long-term memory.
    pub memory: Option<crate::memory::MemoryCtx>,
    /// Present when secrets are available; tools may inject them but never show them.
    pub vault: Option<crate::vault::VaultCtx>,
    /// Present when the wot may manage its own jobs.
    pub jobs: Option<job::JobCtx>,
    /// Present when the wot may start sub-agents.
    pub delegator: Option<delegate::DelegateCtx>,
    /// Present when the wot may run commands in the background.
    pub background: Option<background::BgCtx>,
    /// Present when live wot/session state is available (adds the `wots` tool).
    pub wots: Option<wots::WotsCtx>,
    /// Present when the wot may set up phone access.
    pub remote: Option<remote::RemoteCtx>,
    /// Present when the wot may recall its own past sessions.
    pub sessions: Option<sessions::SessionsCtx>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub ok: bool,
    pub output: String,
    /// Display-only unified diff for file changes (logged on
    /// `ToolCallFinished.diff`, never sent to the model). Empty otherwise.
    pub diff: String,
}

impl ToolResult {
    pub fn ok(output: impl Into<String>) -> Self {
        Self {
            ok: true,
            output: output.into(),
            diff: String::new(),
        }
    }
    pub fn err(output: impl Into<String>) -> Self {
        Self {
            ok: false,
            output: output.into(),
            diff: String::new(),
        }
    }
    /// Attach a display-only diff.
    pub fn with_diff(mut self, diff: String) -> Self {
        self.diff = diff;
        self
    }
}

/// The vault secrets a call would use: `bash` lists them in `secrets`, `http` names them with
/// `{{secret:NAME}}` placeholders anywhere in its arguments.
pub fn secrets_in_call(tool: &str, args: &Value) -> Vec<String> {
    fn scan(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => {
                let mut rest = s.as_str();
                while let Some(i) = rest.find("{{secret:") {
                    rest = &rest[i + 9..];
                    if let Some(j) = rest.find("}}") {
                        let name = &rest[..j];
                        if !out.iter().any(|n| n == name) {
                            out.push(name.to_owned());
                        }
                        rest = &rest[j..];
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| scan(x, out)),
            Value::Object(o) => o.values().for_each(|x| scan(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    match tool {
        "bash" => {
            for n in args
                .get("secrets")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !out.iter().any(|x| x == n) {
                    out.push(n.to_owned());
                }
            }
        }
        "http" => scan(args, &mut out),
        _ => {}
    }
    out
}

/// How dangerous one call is, for deciding whether to ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    /// Cannot change anything.
    ReadOnly,
    /// Changes files, but only inside the workspace.
    WorkspaceWrite,
    /// Anything else.
    Other,
}

pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn spec(&self) -> ToolSpec;
    /// `Some(summary)` if this call needs human approval under the `Ask` policy.
    fn approval_summary(&self, args: &Value) -> Option<String>;
    /// How risky this call is; decides what `Ask` and `Auto` let through.
    fn risk(&self, _args: &Value, _workspace: &Path) -> Risk {
        Risk::Other
    }

    /// Like [`Tool::risk`], but the caller also knows whether the session has
    /// global access (quick chats), which frees reads outside the workspace.
    /// Tools that care (bash) override this; the rest inherit `risk`.
    fn risk_for(&self, args: &Value, workspace: &Path, _global_access: bool) -> Risk {
        self.risk(args, workspace)
    }
    /// Whether this call is safe to run concurrently with other parallel-safe calls in the same
    /// batch (no shared mutable side effects and no interactive user prompt).
    fn is_parallel_safe(&self, _args: &Value, _workspace: &Path) -> bool {
        false
    }
    /// Whether "approve for this session" may cover later calls of this tool. Tools whose every
    /// call is its own decision (adding an MCP server) say no.
    fn session_approvable(&self, _args: &Value) -> bool {
        true
    }
    /// Vault secrets this call would use from the tool's own configuration
    /// (not from its arguments — `secrets_in_call` covers those). The agent
    /// gate merges both, so configured-secret tools (websearch) get the same
    /// guardian/approval treatment as `{{secret:..}}` calls.
    fn secret_names(&self, _args: &Value) -> Vec<String> {
        Vec::new()
    }
    /// `Some(reason)` when this call is refused outright, before any approval card or
    /// guardian review (e.g. it reaches into the wot system's internals).
    fn refuse(&self, _args: &Value, _workspace: &Path) -> Option<String> {
        None
    }
    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult>;
}

pub struct ToolRegistry {
    tools: Vec<Box<dyn Tool>>,
    /// Built-in specs are static per registry: cache the shared list so a
    /// per-step request does not rebuild every tool's JSON schema.
    specs_cache: std::sync::Mutex<Option<std::sync::Arc<Vec<ToolSpec>>>>,
}

impl ToolRegistry {
    pub fn standard() -> Self {
        Self {
            tools: vec![
                Box::new(fs::ReadTool),
                Box::new(fs::WriteTool),
                Box::new(fs::EditTool),
                Box::new(bash::BashTool),
                Box::new(react::ReactTool),
            ],
            specs_cache: std::sync::Mutex::new(None),
        }
    }

    /// Add a tool (used for tools that depend on per-wot configuration).
    pub fn with(mut self, tool: Box<dyn Tool>) -> Self {
        self.tools.push(tool);
        *self.specs_cache.lock().expect("specs cache poisoned") = None;
        self
    }

    /// Keep only the named tools (a sub-agent's allowlist).
    pub fn retain(&mut self, names: &[String]) {
        self.tools.retain(|t| names.iter().any(|n| n == t.name()));
        *self.specs_cache.lock().expect("specs cache poisoned") = None;
    }

    pub fn specs(&self) -> std::sync::Arc<Vec<ToolSpec>> {
        let mut cache = self.specs_cache.lock().expect("specs cache poisoned");
        if let Some(s) = cache.as_ref() {
            return s.clone();
        }
        let built: std::sync::Arc<Vec<ToolSpec>> =
            std::sync::Arc::new(self.tools.iter().map(|t| t.spec()).collect());
        *cache = Some(built.clone());
        built
    }

    pub fn get(&self, name: &str) -> Option<&dyn Tool> {
        self.tools
            .iter()
            .find(|t| t.name() == name)
            .map(|t| t.as_ref())
    }
}

/// Keep the head and tail of oversized output, dropping the middle.
pub fn bound(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut head_end = max * 6 / 10;
    while !text.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let mut tail_start = text.len() - (max - max * 6 / 10);
    while !text.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    format!(
        "{}\n[... {} bytes omitted ...]\n{}",
        &text[..head_end],
        tail_start - head_end,
        &text[tail_start..]
    )
}

/// Resolve `p` inside `workspace`, rejecting `..` escapes and symlink escapes.
/// Defense in depth only; the OS sandbox is the real boundary.
pub fn resolve_path(workspace: &Path, p: &str) -> Result<PathBuf, String> {
    resolve(workspace, p, false)
}

/// Like `resolve_path`, but with `global` any location is allowed except the secret vault.
pub fn resolve_path_for(workspace: &Path, p: &str, global: bool) -> Result<PathBuf, String> {
    resolve(workspace, p, global)
}

fn resolve(workspace: &Path, p: &str, global: bool) -> Result<PathBuf, String> {
    let ws = workspace
        .canonicalize()
        .map_err(|e| format!("workspace unavailable: {e}"))?;
    let raw = Path::new(p);
    let joined = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        ws.join(raw)
    };

    let mut norm = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                norm.pop();
            }
            Component::CurDir => {}
            other => norm.push(other.as_os_str()),
        }
    }

    let mut existing = norm.clone();
    let mut rest = Vec::new();
    while !existing.exists() {
        match existing.file_name() {
            Some(n) => {
                rest.push(n.to_owned());
                existing.pop();
            }
            None => break,
        }
    }
    let mut real = existing
        .canonicalize()
        .map_err(|e| format!("bad path {p}: {e}"))?;
    for part in rest.iter().rev() {
        real.push(part);
    }
    if internals::Internals::current().path_blocked(&real, &ws) {
        Err(internals::refusal(&format!(
            "{p} is inside the wot system's own folders"
        )))
    } else if real.starts_with(&ws) {
        Ok(real)
    } else if global {
        // Never hand out the vault (master key + ciphertext), even with global access.
        let vault = crate::paths::data_dir().join("vault");
        let vault = crate::paths::canonical_lenient(&vault);
        if real.starts_with(&vault) {
            Err(format!("the secret vault is off limits: {p}"))
        } else {
            Ok(real)
        }
    } else {
        Err(format!("path escapes the workspace: {p}"))
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;
    use testutil::TempDir;

    #[test]
    fn global_access_reaches_outside_the_workspace_but_not_the_vault() {
        let ws = TempDir::new();
        let other = TempDir::new();
        let target = other.path().join("a.txt").to_string_lossy().into_owned();
        assert!(resolve_path_for(ws.path(), &target, false).is_err());
        assert!(resolve_path_for(ws.path(), &target, true).is_ok());
        assert!(resolve_path_for(ws.path(), "../x", true).is_ok());
        // Inside the workspace works either way.
        assert!(resolve_path_for(ws.path(), "sub/new.txt", false).is_ok());
        let vault = crate::paths::data_dir().join("vault").join("vault.key");
        let err = resolve_path_for(ws.path(), &vault.to_string_lossy(), true);
        assert!(err.is_err_and(|e| e.contains("vault")));
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testutil {
    use std::path::{Path, PathBuf};

    pub struct TempDir(pub PathBuf);

    impl Default for TempDir {
        fn default() -> Self {
            Self::new()
        }
    }

    impl TempDir {
        pub fn new() -> Self {
            let p = std::env::temp_dir().join(format!("wot-test-{}", wot_protocol::TurnId::new()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::TempDir;
    use super::*;

    #[test]
    fn bound_keeps_head_and_tail() {
        let s = "a".repeat(100) + &"b".repeat(100);
        let b = bound(&s, 50);
        assert!(b.starts_with("aaa") && b.ends_with("bbb") && b.contains("bytes omitted"));
        assert_eq!(bound("short", 50), "short");
        // multibyte boundaries must not panic
        let _ = bound(&"é".repeat(100), 51);
    }

    #[test]
    fn resolve_blocks_escapes() {
        let d = TempDir::new();
        assert!(resolve_path(d.path(), "a/b.txt").is_ok());
        assert!(resolve_path(d.path(), "../x").is_err());
        assert!(resolve_path(d.path(), "/etc/passwd").is_err());
        assert!(resolve_path(d.path(), "a/../../x").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", d.path().join("link")).unwrap();
            assert!(resolve_path(d.path(), "link/passwd").is_err());
        }
    }
}
