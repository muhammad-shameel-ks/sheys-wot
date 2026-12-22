//! Shared plumbing for agent CLIs used as model backends (Claude Code, OpenCode).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Environment variables passed to an agent CLI. This is deliberately an allowlist:
/// provider API keys (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `OPENCODE_API_KEY`, ...)
/// must never leak into a CLI that is supposed to use its own sign-in/plan.
const ALLOWED: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TERM",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_CODE_OAUTH_TOKEN",
];

/// Build a clean child environment from the allowlist, then apply `extra` overrides.
pub(crate) fn allowlisted_env(extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut env = Vec::new();
    env.push((
        "PATH".to_owned(),
        crate::user_path::user_path().to_string_lossy().into_owned(),
    ));
    for key in ALLOWED {
        if let Ok(value) = std::env::var(key)
            && !value.is_empty()
        {
            env.push(((*key).to_string(), value));
        }
    }
    for (key, value) in extra {
        if let Some(pos) = env.iter().position(|(k, _)| k == key) {
            env[pos].1 = (*value).to_string();
        } else {
            env.push(((*key).to_string(), (*value).to_string()));
        }
    }
    env
}

/// A private temporary directory removed when dropped.
pub(crate) struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub(crate) fn new(prefix: &str) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("{prefix}-{}-{nanos}-{n}", std::process::id()));
        std::fs::create_dir_all(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
        }
        Ok(Self { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Run a prepared CLI to completion with `input` on stdin (transcripts outgrow the argument-size
/// limit: 128 KiB per argument on Linux). `None` when `cancelled` fires first; the child is
/// killed on drop.
pub(crate) async fn run_with_input(
    mut cmd: tokio::process::Command,
    input: String,
    cancelled: impl std::future::Future<Output = ()>,
) -> Option<std::io::Result<std::process::Output>> {
    use tokio::io::AsyncWriteExt;
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let run = async move {
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take();
        // Write and read together, or a large prompt and a chatty CLI block each other.
        let write = async move {
            if let Some(mut stdin) = stdin {
                // A CLI that quits early reports why on stderr; the broken pipe adds nothing.
                let _ = stdin.write_all(input.as_bytes()).await;
                let _ = stdin.shutdown().await;
            }
        };
        let (_, out) = tokio::join!(write, child.wait_with_output());
        out
    };
    tokio::select! {
        out = run => Some(out),
        () = cancelled => None,
    }
}

/// Like [`run_with_input`], sending what `on_line` makes of each output line while the CLI is
/// still running. `None` when the receiver goes away first.
pub(crate) async fn stream_with_input(
    mut cmd: tokio::process::Command,
    input: String,
    tx: &tokio::sync::mpsc::Sender<Result<super::LlmEvent, super::LlmError>>,
    mut on_line: impl FnMut(&str) -> Option<super::LlmEvent>,
) -> Option<std::io::Result<std::process::Output>> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let run = async {
        let mut child = cmd.spawn()?;
        let (stdin, out, err) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let write = async move {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(input.as_bytes()).await;
                let _ = stdin.shutdown().await;
            }
        };
        let read = async {
            let mut all = Vec::new();
            let mut out = BufReader::new(out.expect("stdout is piped"));
            loop {
                let from = all.len();
                if out.read_until(b'\n', &mut all).await? == 0 {
                    return std::io::Result::Ok(all);
                }
                if let Some(ev) = on_line(&String::from_utf8_lossy(&all[from..])) {
                    let _ = tx.send(Ok(ev)).await;
                }
            }
        };
        let read_err = async {
            let mut all = Vec::new();
            let _ = err.expect("stderr is piped").read_to_end(&mut all).await;
            all
        };
        let ((), stdout, stderr) = tokio::join!(write, read, read_err);
        Ok(std::process::Output {
            status: child.wait().await?,
            stdout: stdout?,
            stderr,
        })
    };
    tokio::select! {
        out = run => Some(out),
        () = tx.closed() => None,
    }
}
