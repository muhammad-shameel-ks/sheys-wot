//! Installed-agent discovery.
//!
//! Probes the CLIs this app can drive (Claude Code, OpenCode, Oh My Pi, and
//! known future agents such as Codex) without touching their credentials:
//! location, version, sign-in/plan status, and the models each one advertises. The
//! desktop settings page and `wot provider` read this registry so adding an
//! agent later means adding a descriptor + backend, not another hard-coded UI.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use futures_util::future::join_all;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use super::cli_process::{TempDir, allowlisted_env};
use crate::settings::Settings;
use crate::user_path;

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

/// The executable for an agent: its `WOT_*_BIN` variable, the path set in settings, then the
/// user's `PATH`. `None` = not installed (or the configured path does not exist).
pub fn locate(desc: &AgentDescriptor, settings: &Settings) -> Option<PathBuf> {
    let from_env = std::env::var(desc.env_bin)
        .ok()
        .filter(|s| !s.trim().is_empty());
    let configured = from_env.as_deref().or_else(|| settings.agent_path(desc.id));
    let name = configured.unwrap_or(desc.command).trim();
    let path = match name.strip_prefix("~/") {
        Some(rest) => crate::paths::home_dir().join(rest),
        None => PathBuf::from(name),
    };
    if path.components().count() > 1 {
        user_path::is_executable(&path).then_some(path)
    } else {
        user_path::find(name)
    }
}

/// The executable for a turn on agent `id`, or what the user has to do first.
pub fn require(id: &str, settings: &Settings) -> Result<String, String> {
    let desc = descriptor(id).ok_or_else(|| format!("unknown installed agent {id:?}"))?;
    if !settings.agent_enabled(id) {
        return Err(format!(
            "{} is turned off. Turn it on in Settings, or run `wot provider enable {id}`.",
            desc.name
        ));
    }
    match locate(desc, settings) {
        Some(path) => Ok(path.to_string_lossy().into_owned()),
        None => Err(match settings.agent_path(id) {
            Some(path) => format!(
                "{} was not found at {path}. Fix its path with `wot provider {id} --path <file>`.",
                desc.name
            ),
            None => format!(
                "{} is not installed (`{}` was not found). Install it, then rescan in Settings.",
                desc.name, desc.command
            ),
        }),
    }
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
    /// Turned on in settings (the default). Off = located but never started.
    pub enabled: bool,
    /// The executable that was found.
    pub path: Option<String>,
    /// Usable as a model backend right now (installed + signed in + supported).
    pub ready: bool,
    pub version: Option<String>,
    /// Short machine label: `authenticated` | `available` | `signed_out` |
    /// `not_installed` | `unsupported` | `disabled` | `error`.
    pub status: &'static str,
    pub detail: String,
    pub models: Vec<AgentModel>,
}

impl AgentInfo {
    fn new(desc: &AgentDescriptor, status: &'static str, detail: impl Into<String>) -> Self {
        Self {
            id: desc.id,
            name: desc.name,
            installed: status != "not_installed",
            enabled: true,
            path: None,
            ready: false,
            version: None,
            status,
            detail: detail.into(),
            models: Vec::new(),
        }
    }
}

#[derive(Debug)]
enum ProbeError {
    Timeout,
    Failed(String),
}

async fn run_capture(
    command: &Path,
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
        .map_err(|e| ProbeError::Failed(e.to_string()))?;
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

async fn probe_version(command: &Path) -> Result<String, String> {
    match run_capture(command, &["--version"], Duration::from_secs(10)).await {
        Ok((stdout, _)) => match version_token(&stdout) {
            v if v.is_empty() => Err("It reported no version".to_owned()),
            v => Ok(v),
        },
        Err(ProbeError::Timeout) => Err("It did not answer in time".to_owned()),
        Err(ProbeError::Failed(why)) => Err(format!("It does not start: {why}")),
    }
}

/// Claude Code's `list_models` control request over stream-json. No prompt is
/// sent; the CLI answers locally with its available aliases and full model ids.
async fn claude_models(command: &Path) -> Result<Vec<AgentModel>, String> {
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
    let mut cmd = Command::new(command);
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
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start Claude Code: {e}"))?;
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
    let result = tokio::time::timeout(Duration::from_secs(10), collect)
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
            display_name: None,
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

async fn probe_claude(desc: &AgentDescriptor, command: &Path) -> AgentInfo {
    let args = ["auth", "status", "--json"];
    let (auth, models) = tokio::join!(
        run_capture(command, &args, Duration::from_secs(10)),
        claude_models(command)
    );
    let (ready, status, detail) = match auth {
        Ok((stdout, _)) => {
            let v: Value = serde_json::from_str(&stdout).unwrap_or(Value::Null);
            if v.get("loggedIn").and_then(Value::as_bool) == Some(true) {
                (true, "authenticated", claude_plan_detail(&v))
            } else {
                (false, "signed_out", "Run `claude auth login`".to_owned())
            }
        }
        Err(ProbeError::Timeout) => (
            false,
            "error",
            "The sign-in check did not answer in time".to_owned(),
        ),
        // Signed out exits non-zero.
        Err(ProbeError::Failed(_)) => (false, "signed_out", "Run `claude auth login`".to_owned()),
    };
    AgentInfo {
        ready,
        models: models.unwrap_or_else(|_| claude_fallback_models()),
        ..AgentInfo::new(desc, status, detail)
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

async fn probe_opencode(desc: &AgentDescriptor, command: &Path) -> AgentInfo {
    let args = ["auth", "list", "--format", "json"];
    let (auth, models) = tokio::join!(
        run_capture(command, &args, Duration::from_secs(10)),
        super::opencode_cli::list_models(command)
    );
    let signed_in = matches!(auth, Ok((stdout, _)) if opencode_authenticated(&stdout));
    match models {
        // OpenCode has free models that need no sign-in, so a model list is what counts.
        Ok(models) => AgentInfo {
            ready: true,
            models,
            ..AgentInfo::new(
                desc,
                if signed_in {
                    "authenticated"
                } else {
                    "available"
                },
                "",
            )
        },
        Err(_) if !signed_in => AgentInfo::new(desc, "signed_out", "Run `opencode auth login`"),
        Err(why) => AgentInfo::new(desc, "error", why),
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

async fn probe_omp(desc: &AgentDescriptor, command: &Path) -> AgentInfo {
    let listed = run_capture(command, &["models", "--json"], Duration::from_secs(15)).await;
    match listed {
        Ok((stdout, _)) => match parse_omp_models(&stdout) {
            Ok(models) => AgentInfo {
                ready: true,
                models,
                ..AgentInfo::new(desc, "available", "")
            },
            Err(_) => AgentInfo::new(desc, "signed_out", "Run `omp login`"),
        },
        Err(ProbeError::Timeout) => {
            AgentInfo::new(desc, "error", "It did not list its models in time")
        }
        Err(ProbeError::Failed(why)) => AgentInfo::new(desc, "error", why),
    }
}

/// Probe one agent. A disabled one is only looked up on disk, never started.
async fn probe(desc: &AgentDescriptor, settings: &Settings) -> AgentInfo {
    let Some(path) = locate(desc, settings) else {
        let detail = settings
            .agent_path(desc.id)
            .map(|p| format!("Nothing to run at {p}"))
            .unwrap_or_default();
        return AgentInfo {
            enabled: settings.agent_enabled(desc.id),
            ..AgentInfo::new(desc, "not_installed", detail)
        };
    };
    let shown = Some(path.to_string_lossy().into_owned());
    if !settings.agent_enabled(desc.id) {
        return AgentInfo {
            enabled: false,
            path: shown,
            ..AgentInfo::new(desc, "disabled", "")
        };
    }
    let details = async {
        match desc.id {
            "claude-code" => probe_claude(desc, &path).await,
            "opencode" => probe_opencode(desc, &path).await,
            "omp" => probe_omp(desc, &path).await,
            _ => AgentInfo::new(desc, "unsupported", "Detected, but wot can't use it yet"),
        }
    };
    let (version, info) = tokio::join!(probe_version(&path), details);
    match version {
        Ok(v) => AgentInfo {
            path: shown,
            version: Some(v),
            ..info
        },
        // Usable anyway (e.g. an odd version string): keep it.
        Err(_) if info.ready => AgentInfo {
            path: shown,
            ..info
        },
        Err(why) => AgentInfo {
            path: shown,
            ..AgentInfo::new(desc, "error", why)
        },
    }
}

/// Probe every known agent concurrently. Agents wot cannot drive yet are only worth a row when
/// they are actually there.
pub async fn probe_all(settings: &Settings) -> Vec<AgentInfo> {
    let all = join_all(AGENTS.iter().map(|d| probe(d, settings))).await;
    all.into_iter()
        .zip(AGENTS)
        .filter(|(info, desc)| desc.supported || info.installed)
        .map(|(info, _)| info)
        .collect()
}

/// Probe a single agent by id.
pub async fn probe_one(id: &str, settings: &Settings) -> Option<AgentInfo> {
    Some(probe(descriptor(id)?, settings).await)
}

/// Models for one installed agent backend.
pub async fn list_models(id: &str, settings: &Settings) -> Result<Vec<AgentModel>, String> {
    require(id, settings)?;
    match probe_one(id, settings).await {
        Some(info) if !info.models.is_empty() => Ok(info.models),
        Some(info) if !info.detail.is_empty() => Err(format!("{}: {}", info.name, info.detail)),
        _ => Err(format!("{id} returned no models")),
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

    #[cfg(unix)]
    #[tokio::test]
    async fn configured_path_wins_and_disabled_agents_are_never_started() {
        use crate::settings::AgentSettings;
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::tools::testutil::TempDir::new();
        let bin = dir.path().join("my-omp");
        let ran = dir.path().join("ran");
        std::fs::write(&bin, format!("#!/bin/sh\ntouch '{}'\n", ran.display())).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let settings = |path: &Path, enabled| Settings {
            agents: [(
                "omp".to_owned(),
                AgentSettings {
                    enabled,
                    path: Some(path.to_string_lossy().into_owned()),
                },
            )]
            .into(),
            ..Default::default()
        };

        let off = settings(&bin, Some(false));
        let info = probe_one("omp", &off).await.unwrap();
        assert_eq!(
            (info.status, info.installed, info.enabled),
            ("disabled", true, false)
        );
        assert!(!ran.exists(), "a disabled agent was started");
        assert!(require("omp", &off).unwrap_err().contains("turned off"));

        assert_eq!(
            require("omp", &settings(&bin, None)).unwrap(),
            bin.to_string_lossy()
        );
        let gone = settings(&dir.path().join("gone"), None);
        assert_eq!(
            probe_one("omp", &gone).await.unwrap().status,
            "not_installed"
        );
        assert!(require("omp", &gone).unwrap_err().contains("gone"));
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
