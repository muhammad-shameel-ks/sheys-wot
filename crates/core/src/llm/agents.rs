//! Installed-agent discovery.
//!
//! Probes the CLIs this app can drive (Claude Code, OpenCode, Oh My Pi, and
//! known future agents such as Codex) without touching their credentials:
//! version, sign-in/plan status, and the models each one advertises. The
//! desktop settings page and `wot provider` read this registry so adding an
//! agent later means adding a descriptor + backend, not another hard-coded UI.

use std::collections::HashSet;
use std::process::Stdio;
use std::time::Duration;

use futures_util::future::join_all;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use super::cli_process::{TempDir, allowlisted_env};

#[derive(Debug, Clone, Copy)]
pub struct AgentDescriptor {
    pub id: &'static str,
    pub name: &'static str,
    pub env_bin: &'static str,
    pub command: &'static str,
    /// Whether this build has a model backend for the agent. Future ACP
    /// entries can appear in discovery with `supported: false` until wired.
    pub supported: bool,
}

/// Registry order is the order the Providers panel shows.
pub const AGENTS: &[AgentDescriptor] = &[
    AgentDescriptor {
        id: "claude-code",
        name: "Claude Code",
        env_bin: "WOT_CLAUDE_BIN",
        command: "claude",
        supported: true,
    },
    AgentDescriptor {
        id: "opencode",
        name: "OpenCode",
        env_bin: "WOT_OPENCODE_BIN",
        command: "opencode",
        supported: true,
    },
    AgentDescriptor {
        id: "omp",
        name: "Oh My Pi",
        env_bin: "WOT_OMP_BIN",
        command: "omp",
        supported: true,
    },
    AgentDescriptor {
        id: "codex",
        name: "Codex",
        env_bin: "WOT_CODEX_BIN",
        command: "codex",
        supported: false,
    },
];

pub fn descriptor(id: &str) -> Option<&'static AgentDescriptor> {
    AGENTS.iter().find(|a| a.id == id)
}

pub fn command_for(desc: &AgentDescriptor) -> String {
    std::env::var(desc.env_bin)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| desc.command.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentModel {
    pub id: String,
    /// Friendly label advertised by the CLI (e.g. `Opus 5.5`), when it has one.
    pub display_name: Option<String>,
    pub efforts: Vec<String>,
    pub reasoning: bool,
    pub context: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub installed: bool,
    /// Usable as a model backend right now (installed + signed in + supported).
    pub ready: bool,
    pub version: Option<String>,
    /// Short machine label: `authenticated` | `available` | `signed_out` |
    /// `not_installed` | `unsupported`.
    pub status: &'static str,
    pub detail: String,
    pub models: Vec<AgentModel>,
}

enum ProbeError {
    Missing,
    Timeout,
    Failed(String),
}

async fn run_capture(
    command: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<(String, String), ProbeError> {
    let mut cmd = Command::new(command);
    cmd.args(args)
        .env_clear()
        .envs(allowlisted_env(&[]))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let out = tokio::time::timeout(timeout, cmd.output())
        .await
        .map_err(|_| ProbeError::Timeout)?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ProbeError::Missing
            } else {
                ProbeError::Failed(e.to_string())
            }
        })?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        let detail = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        return Err(ProbeError::Failed(
            detail.chars().take(300).collect::<String>(),
        ));
    }
    Ok((stdout, stderr))
}

/// Pull a clean version token out of `<cli> --version` output.
pub fn version_token(raw: &str) -> String {
    let line = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let line = line.strip_prefix("omp/").unwrap_or(line);
    let line = line.strip_prefix("opencode").unwrap_or(line).trim();
    let line = line.trim_start_matches('v');
    line.split_whitespace().next().unwrap_or("").to_string()
}

async fn probe_version(desc: &AgentDescriptor) -> Result<String, ProbeError> {
    let command = command_for(desc);
    let (stdout, _) = run_capture(&command, &["--version"], Duration::from_secs(5)).await?;
    let v = version_token(&stdout);
    if v.is_empty() {
        Err(ProbeError::Failed("no version reported".to_owned()))
    } else {
        Ok(v)
    }
}

/// Claude Code's `list_models` control request over stream-json. No prompt is
/// sent; the CLI answers locally with its available aliases and full model ids.
async fn claude_models() -> Result<Vec<AgentModel>, String> {
    let desc = descriptor("claude-code").expect("claude-code descriptor");
    let command = command_for(desc);
    let temp = TempDir::new("wot-claude-probe-").map_err(|e| e.to_string())?;
    let cwd = temp.path().join("cwd");
    std::fs::create_dir_all(&cwd).map_err(|e| e.to_string())?;
    let extra = [
        ("DISABLE_AUTOUPDATER", "1"),
        ("DISABLE_AUTO_COMPACT", "1"),
        ("DISABLE_COMPACT", "1"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
        ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
        ("ENABLE_TOOL_SEARCH", "false"),
    ];
    let mut cmd = Command::new(&command);
    cmd.arg("-p")
        .arg("--input-format")
        .arg("stream-json")
        .arg("--output-format")
        .arg("stream-json")
        .arg("--verbose")
        .arg("--model")
        .arg("sonnet")
        .arg("--tools")
        .arg("")
        .arg("--strict-mcp-config")
        .arg("--setting-sources")
        .arg("")
        .arg("--permission-mode")
        .arg("dontAsk")
        .current_dir(&cwd)
        .env_clear()
        .envs(allowlisted_env(&extra))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("Claude Code is not installed ({command} not found)")
        } else {
            format!("could not start Claude Code: {e}")
        }
    })?;
    let request = serde_json::json!({
        "type": "control_request",
        "request_id": "1",
        "request": {"subtype": "list_models"}
    });
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(format!("{request}\n").as_bytes()).await;
        let _ = stdin.flush().await;
        // Drop stdin so the CLI exits after answering.
    }
    let stdout = child
        .stdout
        .take()
        .ok_or("Claude Code produced no stdout")?;
    let collect = async {
        let mut lines = BufReader::new(stdout).lines();
        while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v.get("type").and_then(Value::as_str) == Some("control_response")
                && v.get("response")
                    .and_then(|r| r.get("request_id"))
                    .and_then(Value::as_str)
                    == Some("1")
            {
                return parse_claude_models_response(&v);
            }
        }
        Err("Claude Code did not return a model list".to_owned())
    };
    let result = tokio::time::timeout(Duration::from_secs(6), collect)
        .await
        .map_err(|_| "Claude Code did not list its models in time".to_owned())?;
    let _ = child.kill().await;
    result
}

fn parse_claude_models_response(v: &Value) -> Result<Vec<AgentModel>, String> {
    let response = v.get("response").cloned().unwrap_or(Value::Null);
    if response.get("subtype").and_then(Value::as_str) != Some("success") {
        let err = response
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("request failed");
        return Err(format!("Claude Code model list failed: {err}"));
    }
    let Some(models) = response
        .get("response")
        .and_then(|r| r.get("models"))
        .and_then(Value::as_array)
    else {
        return Err("Claude Code returned no models".to_owned());
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for m in models {
        let id = m
            .get("value")
            .or_else(|| m.get("resolvedModel"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if id.is_empty() || !seen.insert(id.to_owned()) {
            continue;
        }
        let efforts: Vec<String> = m
            .get("supportedEffortLevels")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.to_ascii_lowercase())
                    .filter(|s| s.parse::<crate::llm::Effort>().is_ok())
                    .collect()
            })
            .unwrap_or_default();
        let reasoning = m
            .get("supportsEffort")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || m.get("supportsAdaptiveThinking")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            || !efforts.is_empty();
        let display_name = m
            .get("displayName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|name| {
                let lower = name.to_ascii_lowercase();
                if lower.starts_with("default") {
                    let version = m
                        .get("description")
                        .and_then(Value::as_str)
                        .and_then(|d| d.split('\u{b7}').next())
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    match version {
                        Some(v) => format!("Default \u{b7} {v}"),
                        None => name.to_string(),
                    }
                } else {
                    name.to_string()
                }
            });
        out.push(AgentModel {
            id: id.to_owned(),
            display_name,
            efforts,
            reasoning,
            context: None,
        });
    }
    if out.is_empty() {
        Err("Claude Code returned no models".to_owned())
    } else {
        Ok(out)
    }
}

fn claude_fallback_models() -> Vec<AgentModel> {
    super::claude_code::MODELS
        .iter()
        .map(|id| AgentModel {
            id: (*id).to_owned(),
            display_name: Some(
                match *id {
                    "sonnet" => "Sonnet 5.5",
                    "opus" => "Opus 5.5",
                    "haiku" => "Haiku 5.5",
                    "fable" => "Fable 5.2",
                    other => other,
                }
                .to_string(),
            ),
            efforts: Vec::new(),
            reasoning: true,
            context: Some(200_000),
        })
        .collect()
}

/// One signed-in plan label from `claude auth status --json`.
fn claude_plan_detail(v: &Value) -> String {
    let title = |s: &str| -> String {
        let mut chars = s.chars();
        match chars.next() {
            Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        }
    };
    match v.get("subscriptionType").and_then(Value::as_str) {
        Some(kind) if !kind.trim().is_empty() => {
            format!("Claude {} Subscription", title(kind.trim()))
        }
        _ => match v.get("authMethod").and_then(Value::as_str) {
            Some("claude.ai") => "Claude subscription".to_owned(),
            Some("console") => "Claude Console".to_owned(),
            _ => String::new(),
        },
    }
}

async fn probe_claude(desc: &AgentDescriptor) -> AgentInfo {
    let version = match probe_version(desc).await {
        Ok(v) => Some(v),
        Err(ProbeError::Missing) => {
            return AgentInfo {
                id: desc.id,
                name: desc.name,
                installed: false,
                ready: false,
                version: None,
                status: "not_installed",
                detail: String::new(),
                models: Vec::new(),
            };
        }
        Err(_) => None,
    };
    let command = command_for(desc);
    let auth = run_capture(
        &command,
        &["auth", "status", "--json"],
        Duration::from_secs(5),
    )
    .await;
    let (authenticated, detail) = match auth {
        Ok((stdout, _)) => {
            let v: Value = serde_json::from_str(&stdout).unwrap_or(Value::Null);
            if v.get("loggedIn").and_then(Value::as_bool) == Some(true) {
                (true, claude_plan_detail(&v))
            } else {
                (false, "Run `claude auth login`".to_owned())
            }
        }
        Err(ProbeError::Missing) => {
            return AgentInfo {
                id: desc.id,
                name: desc.name,
                installed: false,
                ready: false,
                version,
                status: "not_installed",
                detail: String::new(),
                models: Vec::new(),
            };
        }
        Err(_) => (false, "Run `claude auth login`".to_owned()),
    };
    let models = match claude_models().await {
        Ok(m) => m,
        Err(_) => claude_fallback_models(),
    };
    AgentInfo {
        id: desc.id,
        name: desc.name,
        installed: true,
        ready: authenticated && desc.supported,
        version,
        status: if authenticated {
            "authenticated"
        } else {
            "signed_out"
        },
        detail,
        models,
    }
}

fn opencode_authenticated(stdout: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(stdout) else {
        // Older/other CLI formats: any provider line means stored auth.
        return !stdout.trim().is_empty();
    };
    v.as_array()
        .map(|rows| {
            rows.iter().any(|r| {
                r.get("connections")
                    .and_then(Value::as_array)
                    .map(|c| !c.is_empty())
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

async fn probe_opencode(desc: &AgentDescriptor) -> AgentInfo {
    let version = match probe_version(desc).await {
        Ok(v) => Some(v),
        Err(ProbeError::Missing) => {
            return AgentInfo {
                id: desc.id,
                name: desc.name,
                installed: false,
                ready: false,
                version: None,
                status: "not_installed",
                detail: String::new(),
                models: Vec::new(),
            };
        }
        Err(_) => None,
    };
    let command = command_for(desc);
    let auth = run_capture(
        &command,
        &["auth", "list", "--format", "json"],
        Duration::from_secs(6),
    )
    .await;
    let (authenticated, auth_known, detail) = match auth {
        Ok((stdout, _)) => {
            let ok = opencode_authenticated(&stdout);
            (
                ok,
                true,
                if ok {
                    String::new()
                } else {
                    "Run `opencode auth login`".to_owned()
                },
            )
        }
        Err(_) => (true, false, String::new()),
    };
    let models = super::opencode_cli::list_models()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|id| AgentModel {
            id,
            display_name: None,
            efforts: Vec::new(),
            reasoning: false,
            context: None,
        })
        .collect::<Vec<_>>();
    let signed_in = authenticated || !auth_known;
    AgentInfo {
        id: desc.id,
        name: desc.name,
        installed: true,
        ready: signed_in && desc.supported,
        version,
        status: if signed_in {
            if auth_known {
                "authenticated"
            } else {
                "available"
            }
        } else {
            "signed_out"
        },
        detail,
        models,
    }
}

fn parse_omp_models(stdout: &str) -> Result<Vec<AgentModel>, String> {
    let v: Value = serde_json::from_str(stdout).map_err(|e| format!("bad OMP model list: {e}"))?;
    let Some(rows) = v.get("models").and_then(Value::as_array) else {
        return Err("OMP returned no models".to_owned());
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for m in rows {
        if let Some(kind) = m.get("kind").and_then(Value::as_str)
            && kind != "chat"
        {
            continue;
        }
        let id = m
            .get("selector")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                let provider = m.get("provider").and_then(Value::as_str)?;
                let id = m.get("id").and_then(Value::as_str)?;
                Some(format!("{provider}/{id}"))
            })
            .unwrap_or_default();
        let id = id.trim();
        if id.is_empty() || !seen.insert(id.to_owned()) {
            continue;
        }
        let efforts: Vec<String> = m
            .get("thinking")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.to_ascii_lowercase())
                    .filter(|s| s.parse::<crate::llm::Effort>().is_ok())
                    .collect()
            })
            .unwrap_or_default();
        let reasoning = m
            .get("reasoning")
            .and_then(Value::as_bool)
            .unwrap_or(!efforts.is_empty());
        let context = m.get("contextWindow").and_then(Value::as_u64);
        let display_name = m
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push(AgentModel {
            id: id.to_owned(),
            display_name,
            efforts,
            reasoning,
            context,
        });
    }
    if out.is_empty() {
        Err("OMP returned no models".to_owned())
    } else {
        Ok(out)
    }
}

async fn omp_models_for(desc: &AgentDescriptor) -> Result<Vec<AgentModel>, String> {
    let command = command_for(desc);
    let (stdout, _) = run_capture(&command, &["models", "--json"], Duration::from_secs(15))
        .await
        .map_err(|e| match e {
            ProbeError::Missing => format!("Oh My Pi is not installed ({command} not found)"),
            ProbeError::Timeout => "Oh My Pi did not list its models in time".to_owned(),
            ProbeError::Failed(msg) => format!("Oh My Pi could not list its models: {msg}"),
        })?;
    parse_omp_models(&stdout)
}

async fn probe_omp(desc: &AgentDescriptor) -> AgentInfo {
    let version = match probe_version(desc).await {
        Ok(v) => Some(v),
        Err(ProbeError::Missing) => {
            return AgentInfo {
                id: desc.id,
                name: desc.name,
                installed: false,
                ready: false,
                version: None,
                status: "not_installed",
                detail: String::new(),
                models: Vec::new(),
            };
        }
        Err(_) => None,
    };
    let models = omp_models_for(desc).await.unwrap_or_default();
    let has_models = !models.is_empty();
    AgentInfo {
        id: desc.id,
        name: desc.name,
        installed: true,
        ready: has_models && desc.supported,
        version,
        status: if has_models {
            "available"
        } else {
            "signed_out"
        },
        detail: if has_models {
            String::new()
        } else {
            "Run `omp login`".to_owned()
        },
        models,
    }
}

async fn probe_codex(desc: &AgentDescriptor) -> AgentInfo {
    match probe_version(desc).await {
        Ok(version) => AgentInfo {
            id: desc.id,
            name: desc.name,
            installed: true,
            ready: false,
            version: Some(version),
            status: "unsupported",
            detail: "Not wired yet".to_owned(),
            models: Vec::new(),
        },
        Err(ProbeError::Missing) => AgentInfo {
            id: desc.id,
            name: desc.name,
            installed: false,
            ready: false,
            version: None,
            status: "not_installed",
            detail: String::new(),
            models: Vec::new(),
        },
        Err(_) => AgentInfo {
            id: desc.id,
            name: desc.name,
            installed: true,
            ready: false,
            version: None,
            status: "unsupported",
            detail: "Not wired yet".to_owned(),
            models: Vec::new(),
        },
    }
}

async fn probe_descriptor(desc: &AgentDescriptor) -> AgentInfo {
    match desc.id {
        "claude-code" => probe_claude(desc).await,
        "opencode" => probe_opencode(desc).await,
        "omp" => probe_omp(desc).await,
        _ => probe_codex(desc).await,
    }
}

/// Probe every known agent concurrently.
pub async fn probe_all() -> Vec<AgentInfo> {
    join_all(AGENTS.iter().map(probe_descriptor)).await
}

/// Models for one installed agent backend.
pub async fn list_models(id: &str) -> Result<Vec<AgentModel>, String> {
    let desc = descriptor(id).ok_or_else(|| format!("unknown installed agent {id:?}"))?;
    if !desc.supported {
        return Err(format!("{} is not wired yet", desc.name));
    }
    match desc.id {
        "claude-code" => claude_models().await,
        "opencode" => Ok(super::opencode_cli::list_models()
            .await?
            .into_iter()
            .map(|id| AgentModel {
                id,
                display_name: None,
                efforts: Vec::new(),
                reasoning: false,
                context: None,
            })
            .collect()),
        "omp" => omp_models_for(desc).await,
        _ => Err(format!("{} is not wired yet", desc.name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn version_tokens_are_clean() {
        assert_eq!(version_token("2.1.347 (Claude Code)\n"), "2.1.347");
        assert_eq!(version_token("opencode v2.5.1\n"), "2.5.1");
        assert_eq!(version_token("omp/19.6.1\n"), "19.6.1");
        assert_eq!(version_token("v1.2.3"), "1.2.3");
    }

    #[test]
    fn parses_claude_models_control_response() {
        let v = json!({
            "type":"control_response",
            "response":{
                "subtype":"success",
                "request_id":"1",
                "response":{"models":[
                    {"value":"sonnet","resolvedModel":"claude-sonnet-5-5","displayName":"Sonnet 5.5","supportsEffort":true,"supportedEffortLevels":["low","high","max"]},
                    {"value":"default","resolvedModel":"claude-opus-5-5","displayName":"Default (recommended)","description":"Opus 5.5 · For complex work"},
                    {"value":"sonnet","resolvedModel":"duplicate"}
                ]}
            }
        });
        let models = parse_claude_models_response(&v).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "sonnet");
        assert_eq!(models[0].display_name.as_deref(), Some("Sonnet 5.5"));
        assert_eq!(models[0].efforts, ["low", "high", "max"]);
        assert!(models[0].reasoning);
        assert_eq!(models[1].id, "default");
        assert_eq!(
            models[1].display_name.as_deref(),
            Some("Default \u{b7} Opus 5.5")
        );
        assert!(!models[1].reasoning);
    }

    #[test]
    fn parses_opencode_auth_connections() {
        let empty = json!([]).to_string();
        assert!(!opencode_authenticated(&empty));
        let connected = json!([
            {"id":"anthropic","connections":[{"id":"c1"}]}
        ])
        .to_string();
        assert!(opencode_authenticated(&connected));
        let none = json!([{"id":"anthropic","connections":[]}]).to_string();
        assert!(!opencode_authenticated(&none));
    }

    #[test]
    fn parses_omp_models_json() {
        let out = json!({"models":[
            {"provider":"anthropic","kind":"chat","id":"claude-sonnet-5-5","selector":"anthropic/claude-sonnet-5-5","name":"Claude Sonnet 5.5","contextWindow":1000000,"reasoning":true,"thinking":["low","high","max"]},
            {"provider":"anthropic","kind":"embed","id":"embed","selector":"anthropic/embed"}
        ]})
        .to_string();
        let models = parse_omp_models(&out).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "anthropic/claude-sonnet-5-5");
        assert_eq!(models[0].display_name.as_deref(), Some("Claude Sonnet 5.5"));
        assert_eq!(models[0].efforts, ["low", "high", "max"]);
        assert_eq!(models[0].context, Some(1_000_000));
    }

    #[test]
    fn claude_plan_labels() {
        assert_eq!(
            claude_plan_detail(&json!({"subscriptionType":"team","authMethod":"claude.ai"})),
            "Claude Team Subscription"
        );
        assert_eq!(
            claude_plan_detail(&json!({"authMethod":"claude.ai"})),
            "Claude subscription"
        );
    }
}
