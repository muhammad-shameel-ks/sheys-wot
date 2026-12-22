//! User settings (`settings.json` next to the credentials). Not secret, so default permissions.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use wot_protocol::ApprovalMode;

use crate::llm::Effort;

/// Used when neither `-m` nor a saved default is given.
pub const FALLBACK_MODEL: &str = "kimi-k3";
/// Default model passed to the installed Claude Code CLI when none is saved.
pub const CLAUDE_CODE_FALLBACK_MODEL: &str = "sonnet";
/// Default model passed to the installed OpenCode CLI when none is saved.
pub const OPENCODE_FALLBACK_MODEL: &str = "opencode/big-pickle";
/// Default model passed to the installed Oh My Pi CLI when none is saved.
pub const OMP_FALLBACK_MODEL: &str = "anthropic/claude-sonnet-5-5";

/// Which backend answers model requests. `Api` is the existing OpenAI-compatible
/// flow (OpenCode Go or a compatible endpoint); the CLI variants drive installed
/// agent CLIs with their own sign-in/plan, never an API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelProvider {
    Api,
    ClaudeCode,
    OpenCode,
    Omp,
}

impl ModelProvider {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude-code" | "claude" | "claude-code-cli" => Self::ClaudeCode,
            "opencode" | "opencode-cli" => Self::OpenCode,
            "omp" | "oh-my-pi" | "oh-my-pi-cli" => Self::Omp,
            _ => Self::Api,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::ClaudeCode => "claude-code",
            Self::OpenCode => "opencode",
            Self::Omp => "omp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Api => "API",
            Self::ClaudeCode => "Claude Code CLI",
            Self::OpenCode => "OpenCode CLI",
            Self::Omp => "Oh My Pi CLI",
        }
    }
}

/// Upper bound for the user-defined global system prompt.
pub const MAX_GLOBAL_PROMPT_BYTES: usize = 64 * 1024;

/// Normalize and validate a user-defined global prompt: blank becomes `None`, oversized errors.
pub fn normalize_global_prompt(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > MAX_GLOBAL_PROMPT_BYTES {
        return Err(format!(
            "Global prompt is too large (max {} KiB)",
            MAX_GLOBAL_PROMPT_BYTES / 1024
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// Model backend: unset/`api` = the API flow; `claude-code` / `opencode` =
    /// installed agent CLI with its own sign-in/plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Model for the Claude Code CLI backend (`claude --model`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_code_model: Option<String>,
    /// Model for the OpenCode CLI backend (`opencode run --model`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opencode_model: Option<String>,
    /// Model for the Oh My Pi CLI backend (`omp --model`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omp_model: Option<String>,
    /// Per-agent preferences, keyed by agent id (`claude-code`, `opencode`, `omp`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<String, AgentSettings>,
    /// `None` = auto: the model's own default is used.
    /// The wot the app opens a quick chat with. `None` = not chosen yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<Effort>,
    /// `None` = `ask`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_mode: Option<ApprovalMode>,
    /// Background learning (post-task skill review, idle dreaming, skill housekeeping).
    /// `None` = on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passive_learning: Option<bool>,
    /// User-defined global system prompt applied to every bot (and sub-agent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<CompactionSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<GuardSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embeddings: Option<EmbeddingSettings>,
    /// Web-search tool setup. `None` = the default free chain (auto).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_search: Option<WebSearchSettings>,
    /// First-run onboarding. `Some(true)` = finished or skipped; `Some(false)` = must run (set
    /// by a data wipe); `None` = never recorded (installs from before onboarding existed), which
    /// [`Settings::needs_onboarding`] infers from a stored key / user-created wots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onboarded: Option<bool>,
}

/// Preferences for one installed agent CLI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSettings {
    /// `None` = on: a detected agent is offered in the model picker. Off = never started or
    /// probed, and hidden from the picker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Executable to use instead of the one found on the user's `PATH` (`~/` is expanded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Settings {
    pub fn agent_enabled(&self, id: &str) -> bool {
        self.agents.get(id).and_then(|a| a.enabled).unwrap_or(true)
    }

    /// The user's own executable for an agent, if one is set.
    pub fn agent_path(&self, id: &str) -> Option<&str> {
        let path = self.agents.get(id)?.path.as_deref()?.trim();
        (!path.is_empty()).then_some(path)
    }

    /// Whether the first-run wizard should be offered. An explicit flag always wins; otherwise
    /// an install that already has an API key, a non-default provider, or a wot besides the
    /// built-in `default` is treated as onboarded, so existing users are never forced through
    /// the wizard.
    pub fn needs_onboarding(&self, has_key: bool, has_user_wots: bool) -> bool {
        match self.onboarded {
            Some(done) => !done,
            None => !(has_key || has_user_wots || self.provider_kind() != ModelProvider::Api),
        }
    }
}

/// Web-search preferences for the `websearch` tool. Every field optional:
/// unset is the built-in default (auto free chain, no secret, no SearXNG).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSearchSettings {
    /// `auto` (default) | `parallel` | `exa` | `keenable` | `hackernews` |
    /// `tavily` | `brave` | `searxng` | `off` (tool not registered).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Vault secret *name* (never a value) used by REST/keyed providers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// Self-hosted SearXNG base URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searxng_endpoint: Option<String>,
}

/// Optional OpenAI-compatible embeddings endpoint for Tier 2 hybrid memory search.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddingSettings {
    /// Full URL (e.g. `https://api.openai.com/v1/embeddings` or `http://127.0.0.1:11434/v1/embeddings`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Embedding model name (e.g. `text-embedding-3-small` or `nomic-embed-text`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Environment variable holding the bearer token, if the endpoint requires auth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
}

/// Runaway protection for a single run of a turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardSettings {
    /// Pause on loops (identical calls, repeating errors, ping-pong). `None` = on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck: Option<bool>,
    /// Pause once one run (a message, or a resume) has used this many input+output tokens.
    /// Providers on a subscription report no price, so the cap is in tokens. `None` = no cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_run_tokens: Option<u64>,
}

/// Context-compaction preferences. Every field is optional: unset = the built-in default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactionSettings {
    /// `None` = on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// `auto` | `summary` | `snap`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Context window in tokens, for models whose size we do not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
    /// Cheapest model: writes summaries and the pre-compaction memory save. `None` = the default model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_model: Option<String>,
    /// Summarize in the background shortly before the threshold. `None` = on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precompact: Option<bool>,
    /// Snap glyph scale, 1 or 2 (`None` = 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap_scale: Option<u8>,
    /// Force "this model accepts images" on or off (snap needs it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
}

impl Settings {
    pub fn passive_enabled(&self) -> bool {
        self.passive_learning.unwrap_or(true)
    }

    /// The compaction setup for `model` (the wot's main model).
    pub fn compaction_for(&self, model: &str) -> crate::compact::CompactionConfig {
        let c = self.compaction.clone().unwrap_or_default();
        let window = c
            .window
            .unwrap_or_else(|| crate::compact::context_window(model));
        let vision = c
            .vision
            .unwrap_or_else(|| crate::compact::supports_images(model));
        let summary_model = c.summary_model.unwrap_or_else(|| self.model_or_fallback());
        let mut cfg = crate::compact::CompactionConfig::for_window(window, summary_model, vision);
        cfg.enabled = c.enabled.unwrap_or(true);
        cfg.precompact = c.precompact.unwrap_or(true);
        cfg.snap_scale = usize::from(c.snap_scale.unwrap_or(2).clamp(1, 2));
        cfg.frame_tokens = crate::compact::frame_tokens(model);
        if let Some(m) = c.method.as_deref().and_then(crate::compact::Method::parse) {
            cfg.method = m;
        }
        cfg
    }

    /// Resolved web-search config for one agent; `None` when the user turned
    /// the tool off (`provider = "off"`), meaning it is not registered.
    /// Unknown provider names fall back to `auto`.
    pub fn web_search_config(&self) -> Option<crate::tools::websearch::WebSearchConfig> {
        let ws = self.web_search.clone().unwrap_or_default();
        let provider = ws
            .provider
            .as_deref()
            .unwrap_or("auto")
            .trim()
            .to_ascii_lowercase();
        if provider == "off" {
            return None;
        }
        let provider = match provider.as_str() {
            "parallel" | "exa" | "keenable" | "hackernews" | "tavily" | "brave" | "searxng" => {
                provider
            }
            _ => "auto".to_string(),
        };
        let clean = |v: Option<String>| {
            v.filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_string())
        };
        Some(crate::tools::websearch::WebSearchConfig {
            provider,
            secret: clean(ws.secret),
            searxng_endpoint: clean(ws.searxng_endpoint),
        })
    }

    pub fn provider_kind(&self) -> ModelProvider {
        ModelProvider::parse(self.provider.as_deref().unwrap_or("api"))
    }

    /// The model for the selected backend, falling back to that backend's default.
    pub fn model_or_fallback(&self) -> String {
        self.model_for_provider(self.provider_kind())
    }

    /// The configured (or fallback) model for a specific backend provider.
    pub fn model_for_provider(&self, provider: ModelProvider) -> String {
        let nonempty = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        match provider {
            ModelProvider::Api => self
                .default_model
                .clone()
                .unwrap_or_else(|| FALLBACK_MODEL.to_owned()),
            ModelProvider::ClaudeCode => nonempty(&self.claude_code_model)
                .unwrap_or_else(|| CLAUDE_CODE_FALLBACK_MODEL.to_owned()),
            ModelProvider::OpenCode => {
                nonempty(&self.opencode_model).unwrap_or_else(|| OPENCODE_FALLBACK_MODEL.to_owned())
            }
            ModelProvider::Omp => {
                nonempty(&self.omp_model).unwrap_or_else(|| OMP_FALLBACK_MODEL.to_owned())
            }
        }
    }
}

pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn default_location() -> Self {
        Self::at(crate::credentials::config_dir())
    }

    pub fn at(dir: impl AsRef<Path>) -> Self {
        Self {
            path: dir.as_ref().join("settings.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> io::Result<Settings> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "{} is not valid JSON ({e}); fix or delete it",
                        self.path.display()
                    ),
                )
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(settings)?)?;
        std::fs::rename(&tmp, &self.path)
    }

    /// `None` clears the setting (auto).
    pub fn set_default_effort(&self, effort: Option<Effort>) -> io::Result<()> {
        let mut s = self.load()?;
        s.default_effort = effort;
        self.save(&s)
    }

    pub fn set_default_mode(&self, mode: ApprovalMode) -> io::Result<()> {
        let mut s = self.load()?;
        s.default_mode = Some(mode);
        self.save(&s)
    }

    pub fn set_passive_learning(&self, on: bool) -> io::Result<()> {
        let mut s = self.load()?;
        s.passive_learning = Some(on);
        self.save(&s)
    }

    pub fn update_guard(&self, f: impl FnOnce(&mut GuardSettings)) -> io::Result<()> {
        let mut s = self.load()?;
        let mut g = s.guard.take().unwrap_or_default();
        f(&mut g);
        s.guard = Some(g);
        self.save(&s)
    }

    pub fn update_compaction(&self, f: impl FnOnce(&mut CompactionSettings)) -> io::Result<()> {
        let mut s = self.load()?;
        let mut c = s.compaction.take().unwrap_or_default();
        f(&mut c);
        s.compaction = Some(c);
        self.save(&s)
    }

    /// `None` clears the default wot.
    pub fn set_default_bot(&self, bot: Option<&str>) -> io::Result<()> {
        let mut s = self.load()?;
        s.default_bot = bot.map(str::to_owned);
        self.save(&s)
    }

    pub fn set_onboarded(&self, done: bool) -> io::Result<()> {
        let mut s = self.load()?;
        s.onboarded = Some(done);
        self.save(&s)
    }

    pub fn set_default_model(&self, model: &str) -> io::Result<()> {
        let mut s = self.load()?;
        s.default_model = Some(model.to_owned());
        self.save(&s)
    }

    pub fn set_provider(&self, provider: ModelProvider) -> io::Result<()> {
        let mut s = self.load()?;
        s.provider = match provider {
            ModelProvider::Api => None,
            other => Some(other.as_str().to_owned()),
        };
        self.save(&s)
    }

    /// Turn an installed agent on or off. Turning off the default provider falls back to the API.
    pub fn set_agent_enabled(&self, provider: ModelProvider, on: bool) -> io::Result<()> {
        let mut s = self.load()?;
        s.agents
            .entry(provider.as_str().to_owned())
            .or_default()
            .enabled = (!on).then_some(false);
        s.agents.retain(|_, a| *a != AgentSettings::default());
        if !on && s.provider_kind() == provider {
            s.provider = None;
        }
        self.save(&s)
    }

    /// `None` goes back to the executable on `PATH`.
    pub fn set_agent_path(&self, provider: ModelProvider, path: Option<&str>) -> io::Result<()> {
        let mut s = self.load()?;
        s.agents
            .entry(provider.as_str().to_owned())
            .or_default()
            .path = path.map(str::to_owned);
        s.agents.retain(|_, a| *a != AgentSettings::default());
        self.save(&s)
    }

    /// Set the model for a CLI provider (`claude_code_model` / `opencode_model`).
    pub fn set_cli_model(&self, provider: ModelProvider, model: &str) -> io::Result<()> {
        let mut s = self.load()?;
        match provider {
            ModelProvider::ClaudeCode => s.claude_code_model = Some(model.to_owned()),
            ModelProvider::OpenCode => s.opencode_model = Some(model.to_owned()),
            ModelProvider::Omp => s.omp_model = Some(model.to_owned()),
            ModelProvider::Api => s.default_model = Some(model.to_owned()),
        }
        self.save(&s)
    }

    pub fn set_global_prompt(&self, prompt: Option<&str>) -> io::Result<Option<String>> {
        let normalized = match prompt {
            Some(p) => normalize_global_prompt(p)
                .map_err(|msg| io::Error::new(io::ErrorKind::InvalidInput, msg))?,
            None => None,
        };
        let mut s = self.load()?;
        s.global_prompt = normalized.clone();
        self.save(&s)?;
        Ok(normalized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;

    #[test]
    fn default_bot_roundtrips_and_clears() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        assert_eq!(s.load().unwrap().default_bot, None);
        s.set_default_bot(Some("ops")).unwrap();
        assert_eq!(s.load().unwrap().default_bot.as_deref(), Some("ops"));
        s.set_default_bot(None).unwrap();
        assert_eq!(s.load().unwrap().default_bot, None);
    }

    #[test]
    fn agents_default_on_and_disabling_the_default_falls_back_to_the_api() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        assert!(s.load().unwrap().agent_enabled("opencode"));
        s.set_provider(ModelProvider::OpenCode).unwrap();
        s.set_agent_path(ModelProvider::OpenCode, Some("/x/opencode"))
            .unwrap();
        s.set_agent_enabled(ModelProvider::ClaudeCode, false)
            .unwrap();
        assert_eq!(s.load().unwrap().provider_kind(), ModelProvider::OpenCode);
        s.set_agent_enabled(ModelProvider::OpenCode, false).unwrap();
        let now = s.load().unwrap();
        assert_eq!(now.provider_kind(), ModelProvider::Api);
        assert!(!now.agent_enabled("opencode"));
        assert_eq!(now.agent_path("opencode"), Some("/x/opencode"));
        // Back to defaults leaves nothing behind in the file.
        s.set_agent_enabled(ModelProvider::OpenCode, true).unwrap();
        s.set_agent_path(ModelProvider::OpenCode, None).unwrap();
        s.set_agent_enabled(ModelProvider::ClaudeCode, true)
            .unwrap();
        assert!(s.load().unwrap().agents.is_empty());
    }

    #[test]
    fn onboarding_flag_wins_else_inferred_from_existing_setup() {
        let none = Settings::default();
        assert!(none.needs_onboarding(false, false));
        assert!(!none.needs_onboarding(true, false));
        assert!(!none.needs_onboarding(false, true));
        let done = Settings {
            onboarded: Some(true),
            ..Settings::default()
        };
        assert!(!done.needs_onboarding(false, false));
        let cli_provider = Settings {
            provider: Some("claude-code".into()),
            ..Settings::default()
        };
        assert!(!cli_provider.needs_onboarding(false, false));
        // A wipe records Some(false): a kept key/provider must not hide the wizard.
        let wiped = Settings {
            onboarded: Some(false),
            provider: Some("claude-code".into()),
            ..Settings::default()
        };
        assert!(wiped.needs_onboarding(true, true));
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        s.set_onboarded(true).unwrap();
        assert_eq!(s.load().unwrap().onboarded, Some(true));
        s.set_onboarded(false).unwrap();
        assert_eq!(s.load().unwrap().onboarded, Some(false));
    }

    #[test]
    fn missing_file_means_defaults_and_roundtrips() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path().join("cfg"));
        assert_eq!(s.load().unwrap(), Settings::default());
        assert_eq!(s.load().unwrap().model_or_fallback(), FALLBACK_MODEL);

        s.set_default_model("glm-5.4").unwrap();
        assert_eq!(s.load().unwrap().default_model.as_deref(), Some("glm-5.4"));
        assert_eq!(s.load().unwrap().model_or_fallback(), "glm-5.4");
        assert!(!s.path().with_extension("json.tmp").exists());
    }

    #[test]
    fn effort_roundtrips_and_can_be_cleared() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        s.set_default_model("m").unwrap();
        s.set_default_effort(Some(Effort::High)).unwrap();
        let loaded = s.load().unwrap();
        assert_eq!(
            (loaded.default_model.as_deref(), loaded.default_effort),
            (Some("m"), Some(Effort::High))
        );
        assert!(
            std::fs::read_to_string(s.path())
                .unwrap()
                .contains("\"high\"")
        );
        s.set_default_effort(None).unwrap();
        assert_eq!(s.load().unwrap().default_effort, None);
        assert!(
            !std::fs::read_to_string(s.path())
                .unwrap()
                .contains("effort")
        );
        assert_eq!(s.load().unwrap().default_model.as_deref(), Some("m"));
    }

    #[test]
    fn corrupt_file_errors_instead_of_resetting() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        std::fs::write(s.path(), "{nope").unwrap();
        assert!(s.load().is_err());
        assert!(s.set_default_model("x").is_err());
    }

    #[test]
    fn unknown_fields_are_tolerated() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        std::fs::write(s.path(), r#"{"default_model":"a","future_flag":true}"#).unwrap();
        assert_eq!(s.load().unwrap().default_model.as_deref(), Some("a"));
    }

    #[test]
    fn provider_roundtrips_and_picks_its_model() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        assert_eq!(s.load().unwrap().provider_kind(), ModelProvider::Api);
        assert_eq!(s.load().unwrap().model_or_fallback(), FALLBACK_MODEL);

        s.set_provider(ModelProvider::ClaudeCode).unwrap();
        assert_eq!(s.load().unwrap().provider_kind(), ModelProvider::ClaudeCode);
        assert_eq!(
            s.load().unwrap().model_or_fallback(),
            CLAUDE_CODE_FALLBACK_MODEL
        );
        s.set_cli_model(ModelProvider::ClaudeCode, "opus").unwrap();
        assert_eq!(s.load().unwrap().model_or_fallback(), "opus");

        s.set_provider(ModelProvider::OpenCode).unwrap();
        assert_eq!(s.load().unwrap().provider_kind(), ModelProvider::OpenCode);
        assert_eq!(
            s.load().unwrap().model_or_fallback(),
            OPENCODE_FALLBACK_MODEL
        );
        s.set_cli_model(ModelProvider::OpenCode, "opencode-go/kimi-k3")
            .unwrap();
        assert_eq!(s.load().unwrap().model_or_fallback(), "opencode-go/kimi-k3");

        // API model is kept separately when switching back.
        s.set_default_model("glm-5.4").unwrap();
        s.set_provider(ModelProvider::Api).unwrap();
        assert_eq!(s.load().unwrap().model_or_fallback(), "glm-5.4");
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(s.path()).unwrap()).unwrap();
        assert!(raw.get("provider").is_none());
        assert_eq!(raw["claude_code_model"], "opus");
    }

    #[test]
    fn web_search_config_defaults_auto_and_off_unregisters() {
        // Unset = auto free chain, no secret.
        let s = Settings::default();
        let cfg = s.web_search_config().expect("auto by default");
        assert_eq!(cfg.provider, "auto");
        assert_eq!(cfg.secret, None);
        assert_eq!(cfg.searxng_endpoint, None);

        // Explicit provider + secret name + endpoint resolve (trimmed).
        let s: Settings = serde_json::from_str(
            r#"{"web_search":{"provider":" Tavily ","secret":" SEARCH_KEY ","searxng_endpoint":"https://searx.example"}}"#,
        )
        .unwrap();
        let cfg = s.web_search_config().unwrap();
        assert_eq!(cfg.provider, "tavily");
        assert_eq!(cfg.secret.as_deref(), Some("SEARCH_KEY"));
        assert_eq!(
            cfg.searxng_endpoint.as_deref(),
            Some("https://searx.example")
        );

        // Off = no registration.
        let s: Settings = serde_json::from_str(r#"{"web_search":{"provider":"off"}}"#).unwrap();
        assert!(s.web_search_config().is_none());

        // Unknown providers fall back to auto rather than breaking the tool.
        let s: Settings = serde_json::from_str(r#"{"web_search":{"provider":"yahoo"}}"#).unwrap();
        assert_eq!(s.web_search_config().unwrap().provider, "auto");

        // Round-trip through the store.
        let d = TempDir::new();
        let store = SettingsStore::at(d.path());
        let s = Settings {
            web_search: Some(WebSearchSettings {
                provider: Some("exa".into()),
                secret: Some("EXA_KEY".into()),
                searxng_endpoint: None,
            }),
            ..Settings::default()
        };
        store.save(&s).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.web_search_config().unwrap().provider, "exa");
        assert_eq!(loaded.web_search, s.web_search);
    }

    #[test]
    fn global_prompt_roundtrips_clears_and_enforces_cap() {
        let d = TempDir::new();
        let s = SettingsStore::at(d.path());
        assert_eq!(s.load().unwrap().global_prompt, None);

        let saved = s
            .set_global_prompt(Some("  Always reply in English. \n"))
            .unwrap();
        assert_eq!(saved.as_deref(), Some("Always reply in English."));
        assert_eq!(
            s.load().unwrap().global_prompt.as_deref(),
            Some("Always reply in English.")
        );

        // Blank clears the field cleanly.
        assert_eq!(s.set_global_prompt(Some("   ")).unwrap(), None);
        assert_eq!(s.load().unwrap().global_prompt, None);
        assert!(
            !std::fs::read_to_string(s.path())
                .unwrap()
                .contains("global_prompt")
        );

        // Oversized prompt is rejected.
        let big = "x".repeat(MAX_GLOBAL_PROMPT_BYTES + 1);
        let err = s.set_global_prompt(Some(&big)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
}
