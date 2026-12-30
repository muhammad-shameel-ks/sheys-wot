//! `bash` tool: run a shell command in the workspace with a timeout and bounded output.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

use super::{MAX_OUTPUT_BYTES, Risk, Tool, ToolCtx, ToolResult, bound};
use crate::llm::ToolSpec;

const DEFAULT_TIMEOUT_SECS: u64 = 120;
const MAX_TIMEOUT_SECS: u64 = 900;

pub struct BashTool;

#[derive(Deserialize)]
struct BashArgs {
    command: String,
    timeout_secs: Option<u64>,
    /// Names of vault secrets to expose as environment variables for this command.
    #[serde(default)]
    secrets: Vec<String>,
    /// Start the command and return at once; its result arrives later as a message.
    #[serde(default)]
    background: bool,
    /// Label for a background task.
    name: Option<String>,
}

/// Head + tail of a stream, so memory stays bounded however much a command prints.
struct Captured {
    head: Vec<u8>,
    tail: Vec<u8>,
    total: usize,
}

async fn capture<R: AsyncRead + Unpin>(mut r: R, cap: usize) -> Captured {
    let half = cap / 2;
    let mut c = Captured {
        head: Vec::new(),
        tail: Vec::new(),
        total: 0,
    };
    let mut buf = [0u8; 8192];
    loop {
        let n = match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        c.total += n;
        let mut data = &buf[..n];
        if c.head.len() < half {
            let take = (half - c.head.len()).min(n);
            c.head.extend_from_slice(&data[..take]);
            data = &data[take..];
        }
        if !data.is_empty() {
            c.tail.extend_from_slice(data);
            if c.tail.len() > half * 2 {
                let cut = c.tail.len() - half;
                c.tail.drain(..cut);
            }
        }
    }
    if c.tail.len() > half {
        let cut = c.tail.len() - half;
        c.tail.drain(..cut);
    }
    c
}

impl Captured {
    fn is_empty(&self) -> bool {
        self.total == 0
    }
    fn render(&self) -> String {
        let omitted = self.total - self.head.len() - self.tail.len();
        let mut s = String::from_utf8_lossy(&self.head).into_owned();
        if omitted > 0 {
            s.push_str(&format!("\n[... {omitted} bytes omitted ...]\n"));
        }
        s.push_str(&String::from_utf8_lossy(&self.tail));
        s
    }
}

/// Does this call ask for any secret?
pub fn uses_secrets(args: &Value) -> bool {
    args.get("secrets")
        .and_then(Value::as_array)
        .is_some_and(|s| !s.is_empty())
}

/// Environment a command gets (everything else is cleared). Windows needs its system variables
/// or nothing starts (`SystemRoot`) and Git's bash cannot find the user's home.
#[cfg(unix)]
const PASSED_ENV: [&str; 5] = ["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR"];
#[cfg(windows)]
const PASSED_ENV: [&str; 12] = [
    "PATH",
    "HOME",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "SystemRoot",
    "USERPROFILE",
    "TEMP",
    "TMP",
    "PATHEXT",
    "COMSPEC",
    "APPDATA",
];

/// The shell that runs `bash` tool commands: `sh` on Unix. On Windows, Git for Windows' bash
/// (`WOT_BASH` overrides); the WSL launcher `bash.exe` in System32 is deliberately not used,
/// since it would run commands inside a Linux VM instead of on the user's machine.
#[cfg(unix)]
fn shell() -> Result<Command, String> {
    Ok(Command::new("sh"))
}

#[cfg(windows)]
fn shell() -> Result<Command, String> {
    use std::path::PathBuf;
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("WOT_BASH").filter(|v| !v.is_empty()) {
        candidates.push(p.into());
    }
    for var in [
        "ProgramFiles",
        "ProgramW6432",
        "ProgramFiles(x86)",
        "LOCALAPPDATA",
    ] {
        if let Some(base) = std::env::var_os(var) {
            let base = PathBuf::from(base);
            let git = if var == "LOCALAPPDATA" {
                base.join("Programs").join("Git")
            } else {
                base.join("Git")
            };
            candidates.push(git.join("bin").join("bash.exe"));
            candidates.push(git.join("usr").join("bin").join("bash.exe"));
        }
    }
    // Any other `bash.exe` on PATH, except the WSL launcher.
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let low = dir.to_string_lossy().to_lowercase();
            if !low.contains("\\windows\\system32") && !low.contains("windowsapps") {
                candidates.push(dir.join("bash.exe"));
            }
        }
    }
    match candidates.into_iter().find(|c| c.is_file()) {
        Some(bash) => Ok(Command::new(bash)),
        None => Err(
            "no bash found. Install Git for Windows (https://gitforwindows.org, or \
                     `winget install Git.Git`) so the shell tool can run commands, or set \
                     WOT_BASH to a bash.exe."
                .to_owned(),
        ),
    }
}

impl Tool for BashTool {
    fn name(&self) -> &str {
        "bash"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "bash".into(),
            description:
                "Run a shell command in the workspace root. Returns exit status, stdout and \
                          stderr (long output is truncated in the middle). Commands time out after \
                          120s by default. For anything slow (builds, installs, long scripts, \
                          servers) pass `background: true` instead of waiting. \
                          Always asked about first, never silent: deletions (`rm`), installs, \
                          `git commit`/`git push`, writes outside the workspace, and \
                          credential-looking paths (`.env*` except `.env.example`/`.env.sample`, \
                          `*.pem`, `*.key`, `~/.ssh/*`, `memory.db`, the vault directory)."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string"},
                    "timeout_secs": {"type": "integer", "description": "Default 120, max 900"},
                    "secrets": {"type": "array", "items": {"type": "string"}, "description": "Names of stored secrets to expose to this command as environment variables (see the secret tool). Values are hidden from the output."},
                    "background": {"type": "boolean", "description": "Run it in the background and return immediately (for builds, servers, long scripts). You keep talking with the user meanwhile and its result arrives later as a message; see the task tool. No timeout applies except a 12 hour cap."},
                    "name": {"type": "string", "description": "background: a short label"}
                },
                "required": ["command"]
            }),
        }
    }

    fn risk(&self, args: &Value, workspace: &Path) -> Risk {
        self.risk_for(args, workspace, false)
    }

    fn risk_for(&self, args: &Value, workspace: &Path, global_access: bool) -> Risk {
        if uses_secrets(args) {
            return Risk::Other; // a command holding credentials is never "read-only"
        }
        match args.get("command").and_then(Value::as_str) {
            // The vault directory is excluded outright: no bash read or write
            // may touch it, even with global access or through a symlink —
            // the classifier canonicalizes paths before comparing.
            Some(cmd) => {
                let vault = crate::paths::data_dir().join("vault");
                match super::safe_bash::classify_with_exclusions(
                    cmd,
                    workspace,
                    global_access,
                    &[vault],
                ) {
                    super::safe_bash::BashTier::ReadOnly => Risk::ReadOnly,
                    super::safe_bash::BashTier::WorkspaceWrite => Risk::WorkspaceWrite,
                    super::safe_bash::BashTier::NotSafe => Risk::Other,
                }
            }
            None => Risk::Other,
        }
    }

    fn is_parallel_safe(&self, args: &Value, workspace: &Path) -> bool {
        self.risk(args, workspace) == Risk::ReadOnly
    }

    fn refuse(&self, args: &Value, workspace: &Path) -> Option<String> {
        let cmd = args.get("command").and_then(Value::as_str)?;
        super::internals::Internals::current()
            .bash_blocked(cmd, workspace)
            .map(|what| super::internals::refusal(&what))
    }

    fn approval_summary(&self, args: &Value) -> Option<String> {
        let cmd = args.get("command").and_then(Value::as_str).unwrap_or("?");
        let with = match args.get("secrets").and_then(Value::as_array) {
            Some(s) if !s.is_empty() => format!(
                "  [with secrets: {}]",
                s.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            _ => String::new(),
        };
        Some(bound(&format!("$ {cmd}{with}"), 500))
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let a: BashArgs = match serde_json::from_value(args) {
                Ok(a) => a,
                Err(e) => return ToolResult::err(format!("invalid arguments: {e}")),
            };
            if let Some(why) =
                super::internals::Internals::current().bash_blocked(&a.command, &ctx.workspace)
            {
                return ToolResult::err(super::internals::refusal(&why));
            }
            let timeout = Duration::from_secs(
                a.timeout_secs
                    .unwrap_or(DEFAULT_TIMEOUT_SECS)
                    .clamp(1, MAX_TIMEOUT_SECS),
            );

            let mut cmd = match shell() {
                Ok(c) => c,
                Err(e) => return ToolResult::err(e),
            };
            cmd.arg("-c")
                .arg(&a.command)
                .current_dir(&ctx.workspace)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .env_clear()
                .env("TERM", "dumb");
            for key in PASSED_ENV {
                if key == "PATH" {
                    cmd.env(key, crate::user_path::user_path());
                } else if let Ok(v) = std::env::var(key) {
                    cmd.env(key, v);
                }
            }
            if !a.secrets.is_empty() {
                let Some(v) = &ctx.vault else {
                    return ToolResult::err("the secret vault is not available");
                };
                match v.vault.resolve(&v.bot, &a.secrets, crate::memory::now_ms()) {
                    Ok(pairs) => {
                        for (name, value) in pairs {
                            cmd.env(name, value);
                        }
                    }
                    Err(e) => {
                        return ToolResult::err(format!(
                            "{e}. Ask the user with the secret tool (action `request`)."
                        ));
                    }
                }
            }
            #[cfg(unix)]
            cmd.process_group(0);

            if a.background {
                let Some(b) = &ctx.background else {
                    return ToolResult::err("background tasks are not available here");
                };
                let name = a
                    .name
                    .clone()
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| a.command.chars().take(40).collect());
                return match b
                    .background
                    .spawn(&b.bot, &b.session, &name, &a.command, cmd)
                {
                    Ok(id) => ToolResult::ok(format!(
                        "started background task {id} (\"{name}\"). It keeps running; its result \
                         arrives as a message when it ends. Tell the user it is running and carry \
                         on. Use the task tool to peek at its output or stop it."
                    )),
                    Err(e) => ToolResult::err(e),
                };
            }

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => return ToolResult::err(format!("failed to start shell: {e}")),
            };
            let pid = child.id();
            let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
                return ToolResult::err("failed to capture output");
            };

            let run = async {
                let (out, err, status) = tokio::join!(
                    capture(stdout, MAX_OUTPUT_BYTES),
                    capture(stderr, MAX_OUTPUT_BYTES),
                    child.wait()
                );
                (out, err, status)
            };

            match tokio::time::timeout(timeout, run).await {
                Ok((out, err, status)) => {
                    let code = match status {
                        Ok(s) => s
                            .code()
                            .map_or_else(|| "killed by signal".to_owned(), |c| c.to_string()),
                        Err(e) => return ToolResult::err(format!("wait failed: {e}")),
                    };
                    let mut text = format!("exit: {code}\n");
                    if !out.is_empty() {
                        text.push_str(&format!("--- stdout ---\n{}\n", out.render()));
                    }
                    if !err.is_empty() {
                        text.push_str(&format!("--- stderr ---\n{}\n", err.render()));
                    }
                    ToolResult {
                        ok: code == "0",
                        output: bound(&text, MAX_OUTPUT_BYTES),
                        diff: String::new(),
                    }
                }
                Err(_) => {
                    // Kill the whole process group, not just the shell.
                    #[cfg(unix)]
                    if let Some(pid) = pid {
                        let _ = Command::new("kill")
                            .args(["-KILL", "--", &format!("-{pid}")])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status()
                            .await;
                    }
                    #[cfg(windows)]
                    if let Some(pid) = pid {
                        let _ = Command::new("taskkill")
                            .args(["/T", "/F", "/PID", &pid.to_string()])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status()
                            .await;
                    }
                    let _ = child.start_kill();
                    ToolResult::err(format!(
                        "timed out after {}s and was killed",
                        timeout.as_secs()
                    ))
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;

    #[test]
    fn risk_uses_classifier_tiers() {
        let d = TempDir::new();
        let ws = d.path();
        let risk = |cmd: &str| BashTool.risk(&json!({"command": cmd}), ws);
        assert_eq!(risk("ls -la"), Risk::ReadOnly);
        assert_eq!(risk("cat src/main.rs"), Risk::ReadOnly);
        assert_eq!(risk("cargo test"), Risk::WorkspaceWrite);
        assert_eq!(risk("mkdir build/out"), Risk::WorkspaceWrite);
        assert_eq!(risk("cp a.txt b.txt"), Risk::WorkspaceWrite);
        assert_eq!(risk("ls > out.txt"), Risk::WorkspaceWrite);
        assert_eq!(risk("rm -rf build"), Risk::Other);
        assert_eq!(risk("git commit -m x"), Risk::Other);
        assert_eq!(risk("cargo add serde"), Risk::Other);
        // Secrets force Other whatever the command looks like.
        assert_eq!(
            BashTool.risk(&json!({"command": "ls", "secrets": ["API_KEY"]}), ws),
            Risk::Other
        );
        assert_eq!(
            BashTool.risk(
                &json!({"command": "cargo test", "secrets": ["API_KEY"]}),
                ws
            ),
            Risk::Other
        );
    }

    #[cfg(unix)]
    #[test]
    fn risk_global_access_reads_outside_like_the_read_tool() {
        let d = TempDir::new();
        let ws = d.path();
        let outside = TempDir::new();
        let abs = outside
            .path()
            .join("real.txt")
            .to_string_lossy()
            .into_owned();
        // Without global access an outside read asks first…
        assert_eq!(
            BashTool.risk(&json!({"command": format!("cat {abs}")}), ws),
            Risk::Other
        );
        // …but a quick chat (global access) reads freely, like the read tool.
        assert_eq!(
            BashTool.risk_for(&json!({"command": format!("cat {abs}")}), ws, true),
            Risk::ReadOnly
        );
        assert_eq!(
            BashTool.risk_for(&json!({"command": "ls ~/proj"}), ws, true),
            Risk::ReadOnly
        );
        // Writes outside the scratch workspace still ask, exactly as fs.rs.
        assert_eq!(
            BashTool.risk_for(&json!({"command": "touch ~/x"}), ws, true),
            Risk::Other
        );
        assert_eq!(
            BashTool.risk_for(&json!({"command": "mkdir local"}), ws, true),
            Risk::WorkspaceWrite
        );
        // Secrets still force Other under global access.
        assert_eq!(
            BashTool.risk_for(&json!({"command": "ls", "secrets": ["K"]}), ws, true),
            Risk::Other
        );
    }

    #[test]
    fn risk_covers_wrappers_shell_c_and_secret_paths() {
        let d = TempDir::new();
        let ws = d.path();
        let risk = |cmd: &str| BashTool.risk(&json!({"command": cmd}), ws);
        assert_eq!(risk("timeout 5 ls"), Risk::ReadOnly);
        assert_eq!(risk("bash -c 'cargo test && ls'"), Risk::WorkspaceWrite);
        assert_eq!(risk("bash -c 'ls; rm -rf x'"), Risk::Other);
        assert_eq!(risk("sudo ls"), Risk::Other);
        assert_eq!(risk("cat .env"), Risk::Other);
        assert_eq!(risk("cat .env.example"), Risk::ReadOnly);
        // Secret paths stay Other under global access too.
        assert_eq!(
            BashTool.risk_for(&json!({"command": "cat /home/u/.env"}), ws, true),
            Risk::Other
        );
        // The vault directory is excluded outright, whatever the filename.
        let vault_file = crate::paths::data_dir().join("vault").join("innocent.txt");
        if vault_file.is_absolute() {
            let cmd = format!("cat {}", vault_file.display());
            assert_eq!(
                BashTool.risk_for(&json!({"command": cmd}), ws, true),
                Risk::Other
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn risk_follows_symlinks_out_of_the_workspace() {
        use std::os::unix::fs::symlink;

        let ws = TempDir::new();
        let outside = TempDir::new();
        std::fs::write(outside.path().join("real.txt"), "x").unwrap();
        symlink(outside.path(), ws.path().join("link")).unwrap();
        let real = ws.path().join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("file.txt"), "x").unwrap();
        symlink(&real, ws.path().join("inlink")).unwrap();

        let risk = |cmd: &str| BashTool.risk(&json!({"command": cmd}), ws.path());
        // A workspace symlink out of the workspace demotes reads and writes…
        assert_eq!(risk("cat link/real.txt"), Risk::Other);
        assert_eq!(risk("touch link/new.txt"), Risk::Other);
        // …an in-workspace symlink to a subdirectory does not…
        assert_eq!(risk("cat inlink/file.txt"), Risk::ReadOnly);
        // …and global access frees the ordinary outside read again.
        assert_eq!(
            BashTool.risk_for(&json!({"command": "cat link/real.txt"}), ws.path(), true),
            Risk::ReadOnly
        );
    }

    #[tokio::test]
    async fn runs_in_workspace_and_reports_exit() {
        let d = TempDir::new();
        let c = ToolCtx {
            workspace: d.path().to_path_buf(),
            global_access: false,
            vault: None,
            jobs: None,
            delegator: None,
            background: None,
            wots: None,
            remote: None,
            sessions: None,
            memory: None,
        };
        let r = BashTool
            .call(&c, json!({"command": "echo hi; echo oops >&2; pwd"}))
            .await;
        assert!(r.ok, "{}", r.output);
        assert!(
            r.output.contains("hi")
                && r.output.contains("--- stderr ---")
                && r.output.contains("wot-test-")
        );

        let r = BashTool.call(&c, json!({"command": "exit 3"})).await;
        assert!(!r.ok && r.output.starts_with("exit: 3"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn child_sees_only_allowlisted_env() {
        let d = TempDir::new();
        let c = ToolCtx {
            workspace: d.path().to_path_buf(),
            global_access: false,
            vault: None,
            jobs: None,
            delegator: None,
            background: None,
            wots: None,
            remote: None,
            sessions: None,
            memory: None,
        };
        let r = BashTool.call(&c, json!({"command": "env"})).await;
        assert!(r.ok);
        // Anything beyond these (API keys, tokens, ...) would be a leak. The rest is set by sh itself.
        let allowed = [
            "PATH", "HOME", "LANG", "LC_ALL", "TMPDIR", "TERM", "PWD", "OLDPWD", "SHLVL", "_",
        ];
        for line in r.output.lines().filter(|l| l.contains('=')) {
            let key = line.split('=').next().unwrap();
            assert!(
                allowed.contains(&key),
                "unexpected env var leaked to child: {key}"
            );
        }
    }

    #[tokio::test]
    async fn bounds_huge_output() {
        let d = TempDir::new();
        let c = ToolCtx {
            workspace: d.path().to_path_buf(),
            global_access: false,
            vault: None,
            jobs: None,
            delegator: None,
            background: None,
            wots: None,
            remote: None,
            sessions: None,
            memory: None,
        };
        let r = BashTool
            .call(&c, json!({"command": "yes line | head -c 5000000"}))
            .await;
        assert!(r.ok);
        assert!(
            r.output.len() < MAX_OUTPUT_BYTES + 200,
            "{}",
            r.output.len()
        );
        assert!(r.output.contains("bytes omitted"));
    }

    #[tokio::test]
    async fn times_out_and_kills_children() {
        let d = TempDir::new();
        let c = ToolCtx {
            workspace: d.path().to_path_buf(),
            global_access: false,
            vault: None,
            jobs: None,
            delegator: None,
            background: None,
            wots: None,
            remote: None,
            sessions: None,
            memory: None,
        };
        let started = std::time::Instant::now();
        let r = BashTool
            .call(
                &c,
                json!({"command": "sleep 30 & sleep 30", "timeout_secs": 1}),
            )
            .await;
        assert!(!r.ok && r.output.contains("timed out"), "{}", r.output);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
