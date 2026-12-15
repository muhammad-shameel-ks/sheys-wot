//! `wot login | logout | status | models`

use std::io::{IsTerminal, Read};

use anyhow::{Context, Result, bail};
use clap::Args;
use wot_core::credentials::{
    self as creds, CredentialStore, KeySource, OPENCODE_GO, OPENCODE_KEY_ENV,
};
use wot_core::llm::Effort;
use wot_core::llm::opencode::{self, KeyCheckError, UsageReport};
use wot_core::settings::SettingsStore;
use wot_protocol::ApprovalMode;

use crate::ui;

const CONSOLE_URL: &str = "https://opencode.ai/console/go";

/// API root; `WOT_GO_ROOT` overrides it (tests, proxies).
pub fn go_root() -> String {
    opencode::go_root()
}

/// The key to use for requests, or a pointer to `wot login`.
pub fn require_key() -> Result<creds::ResolvedKey> {
    let store = CredentialStore::default_location();
    creds::resolve(&store, OPENCODE_GO, OPENCODE_KEY_ENV)
        .context("reading credentials")?
        .context("not signed in; run `wot login` first")
}

#[derive(Args)]
pub struct LoginArgs {
    /// Read the key from stdin instead of prompting (for scripts)
    #[arg(long)]
    key_stdin: bool,
    /// Store the key without checking it against OpenCode
    #[arg(long)]
    no_verify: bool,
}

impl LoginArgs {
    /// The plain interactive login (used by `wot setup`).
    pub fn interactive() -> Self {
        Self {
            key_stdin: false,
            no_verify: false,
        }
    }
}

/// The interactive model + effort picker (used by `wot setup`).
pub async fn choose_model() -> Result<()> {
    models(ModelsArgs { list: false }).await
}

fn key_shape_error(key: &str) -> Option<&'static str> {
    let key = key.trim();
    if key.is_empty() {
        Some("The key can't be empty")
    } else if key.chars().any(char::is_whitespace) {
        Some("Keys contain no spaces; did you paste extra text?")
    } else if key.chars().count() < 8 {
        Some("That looks too short to be an API key")
    } else {
        None
    }
}

fn usage_lines(u: &UsageReport) -> Vec<String> {
    [
        ("5-hour", &u.rolling),
        ("weekly", &u.weekly),
        ("monthly", &u.monthly),
    ]
    .into_iter()
    .filter_map(|(label, w)| {
        let w = w.as_ref()?;
        let state = if w.status == "ok" || w.status.is_empty() {
            String::new()
        } else {
            format!(" ({})", w.status)
        };
        let reset = w
            .resets_at
            .as_deref()
            .map(|r| format!(" · resets {r}"))
            .unwrap_or_default();
        Some(format!(
            "{label:<8}{} {:>3.0}% used{state}{reset}",
            ui::bar(w.percent),
            w.percent
        ))
    })
    .collect()
}

fn save(store: &CredentialStore, key: &str) -> Result<()> {
    store.set(OPENCODE_GO, key).context("saving the key")
}

pub async fn login(args: LoginArgs) -> Result<()> {
    if args.key_stdin {
        return login_stdin(args.no_verify).await;
    }
    if !std::io::stdin().is_terminal() {
        bail!("stdin is not a terminal; pass --key-stdin to read the key from stdin");
    }

    let store = CredentialStore::default_location();
    cliclack::intro(ui::bold(" sheys-wot · login "))?;

    if let Some(existing) = creds::resolve(&store, OPENCODE_GO, OPENCODE_KEY_ENV)? {
        match existing.source {
            KeySource::Env(var) => {
                cliclack::log::warning(format!(
                    "{var} is set in your environment and takes priority over any stored key."
                ))?;
            }
            KeySource::Stored => {
                cliclack::log::info(format!(
                    "A key ending {} is already stored.",
                    creds::mask(&existing.key)
                ))?;
                if !cliclack::confirm("Replace it?")
                    .initial_value(false)
                    .interact()?
                {
                    cliclack::outro("Kept the existing key")?;
                    return Ok(());
                }
            }
        }
    }

    cliclack::log::remark(format!("Get a key at {CONSOLE_URL}  (API tab → API keys)"))?;

    loop {
        let key = cliclack::password("Paste your OpenCode Go API key")
            .mask('▪')
            .validate(|s: &String| key_shape_error(s).map_or(Ok(()), Err))
            .interact()?;
        let key = key.trim().to_owned();

        if args.no_verify {
            save(&store, &key)?;
            cliclack::outro(format!("Saved (unverified) to {}", store.path().display()))?;
            return Ok(());
        }

        let spinner = cliclack::spinner();
        spinner.start("Checking the key with OpenCode…");
        match opencode::check_key(&go_root(), &key).await {
            Ok(usage) => {
                spinner.stop("Key verified");
                let lines = usage_lines(&usage);
                if !lines.is_empty() {
                    cliclack::note("Your OpenCode Go allowance", lines.join("\n"))?;
                }
                save(&store, &key)?;
                cliclack::log::success(format!(
                    "Saved key {} to {}",
                    creds::mask(&key),
                    store.path().display()
                ))?;
                cliclack::outro("You're set. Try: wot run \"say hello\"")?;
                return Ok(());
            }
            Err(KeyCheckError::Invalid) => {
                spinner.error("OpenCode rejected this key (401)");
                if !cliclack::confirm("Try again?")
                    .initial_value(true)
                    .interact()?
                {
                    cliclack::outro_cancel("Nothing was saved")?;
                    return Ok(());
                }
            }
            Err(KeyCheckError::NoSubscription(msg)) => {
                spinner.error(msg);
                cliclack::log::remark(format!("Check your plan at {CONSOLE_URL}"))?;
                cliclack::outro_cancel("Nothing was saved")?;
                bail!("the key has no active OpenCode Go subscription");
            }
            Err(e @ (KeyCheckError::Network(_) | KeyCheckError::Unexpected { .. })) => {
                spinner.error(format!("Couldn't verify the key: {e}"));
                if cliclack::confirm("Save it anyway (unverified)?")
                    .initial_value(false)
                    .interact()?
                {
                    save(&store, &key)?;
                    cliclack::outro(format!("Saved (unverified) to {}", store.path().display()))?;
                } else {
                    cliclack::outro_cancel("Nothing was saved")?;
                }
                return Ok(());
            }
        }
    }
}

async fn login_stdin(no_verify: bool) -> Result<()> {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .context("reading the key from stdin")?;
    let key = input.trim().to_owned();
    if let Some(problem) = key_shape_error(&key) {
        bail!("{problem}");
    }
    if !no_verify {
        match opencode::check_key(&go_root(), &key).await {
            Ok(_) => {}
            Err(KeyCheckError::Invalid) => {
                bail!("OpenCode rejected this key (401); nothing was saved")
            }
            Err(KeyCheckError::NoSubscription(msg)) => bail!("{msg} Nothing was saved."),
            Err(e) => bail!("could not verify the key: {e}; use --no-verify to store it anyway"),
        }
    }
    let store = CredentialStore::default_location();
    save(&store, &key)?;
    outln!(
        "Saved key {} to {}",
        creds::mask(&key),
        store.path().display()
    );
    Ok(())
}

pub fn logout() -> Result<()> {
    let store = CredentialStore::default_location();
    if store.remove(OPENCODE_GO).context("updating credentials")? {
        outln!("Removed the stored key.");
    } else {
        outln!("No stored key to remove.");
    }
    if std::env::var(OPENCODE_KEY_ENV).is_ok_and(|v| !v.trim().is_empty()) {
        outln!(
            "{}",
            ui::yellow(&format!(
                "Note: {OPENCODE_KEY_ENV} is still set in your environment."
            ))
        );
    }
    Ok(())
}

pub async fn status() -> Result<()> {
    let store = CredentialStore::default_location();
    let Some(key) = creds::resolve(&store, OPENCODE_GO, OPENCODE_KEY_ENV)? else {
        bail!("not signed in; run `wot login`");
    };
    let source = match key.source {
        KeySource::Env(var) => format!("environment variable {var}"),
        KeySource::Stored => format!("{}", store.path().display()),
    };
    outln!("{}  {}", ui::bold("OpenCode Go"), creds::mask(&key.key));
    outln!("{}  {source}", ui::dim("source"));

    match opencode::check_key(&go_root(), &key.key).await {
        Ok(usage) => {
            outln!("{}  {}", ui::dim("status"), ui::green("key accepted"));
            for line in usage_lines(&usage) {
                outln!("  {line}");
            }
            Ok(())
        }
        Err(KeyCheckError::Invalid) => {
            bail!("OpenCode rejected this key (401); run `wot login` to replace it")
        }
        Err(e) => bail!("could not check the key: {e}"),
    }
}

#[derive(Args)]
pub struct ModelsArgs {
    /// Print the model ids instead of opening the picker (also the default when piped)
    #[arg(long)]
    list: bool,
}

pub async fn models(args: ModelsArgs) -> Result<()> {
    let key = require_key()?;
    let interactive =
        !args.list && std::io::stdin().is_terminal() && std::io::stdout().is_terminal();

    let detailed = if interactive {
        let spinner = cliclack::spinner();
        spinner.start("Loading models…");
        match opencode::list_models_detailed(&go_root(), &key.key).await {
            Ok(models) => {
                spinner.clear();
                models
            }
            Err(e) => {
                spinner.error("Couldn't load the model list");
                return Err(e).context("fetching the model list");
            }
        }
    } else {
        opencode::list_models_detailed(&go_root(), &key.key)
            .await
            .context("fetching the model list")?
    };
    if detailed.is_empty() {
        bail!("OpenCode returned no models");
    }

    if !interactive {
        for m in &detailed {
            outln!("{}", m.id);
        }
        return Ok(());
    }

    let settings = SettingsStore::default_location();
    let current = settings.load()?.default_model;
    pick_model(&settings, &detailed, current.as_deref())
}

/// Reasoning-effort levels accepted on the command line. Mirrors the full
/// vocabulary a model may advertise (core `Effort`); availability is
/// per-model — `wot models` / `wot effort` offer only the chosen model's
/// ladder when the provider metadata is available.
#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum)]
pub enum EffortArg {
    /// Don't send the parameter; the model uses its own default
    Auto,
    /// Explicitly off (wire `none`)
    None,
    Minimal,
    Low,
    Medium,
    High,
    #[value(name = "xhigh", alias = "x-high")]
    XHigh,
    Max,
}

impl EffortArg {
    pub fn into_choice(self) -> wot_protocol::EffortChoice {
        use wot_protocol::EffortChoice as C;
        match self {
            EffortArg::Auto => C::Auto,
            EffortArg::None => C::None,
            EffortArg::Minimal => C::Minimal,
            EffortArg::Low => C::Low,
            EffortArg::Medium => C::Medium,
            EffortArg::High => C::High,
            EffortArg::XHigh => C::XHigh,
            EffortArg::Max => C::Max,
        }
    }

    pub fn into_effort(self) -> Option<Effort> {
        match self {
            EffortArg::Auto => None,
            EffortArg::None => Some(Effort::None),
            EffortArg::Minimal => Some(Effort::Minimal),
            EffortArg::Low => Some(Effort::Low),
            EffortArg::Medium => Some(Effort::Medium),
            EffortArg::High => Some(Effort::High),
            EffortArg::XHigh => Some(Effort::XHigh),
            EffortArg::Max => Some(Effort::Max),
        }
    }
}

fn effort_label(e: Option<Effort>) -> &'static str {
    match e {
        None => "auto",
        Some(e) => e.as_str(),
    }
}

fn effort_display(e: Effort) -> &'static str {
    match e {
        Effort::None => "Off",
        Effort::Minimal => "Minimal",
        Effort::Low => "Low",
        Effort::Medium => "Medium",
        Effort::High => "High",
        Effort::XHigh => "XHigh",
        Effort::Max => "Max",
    }
}

fn effort_hint_text(e: Effort) -> &'static str {
    match e {
        Effort::None => "thinking explicitly off",
        Effort::Minimal => "barely thinking",
        Effort::Low => "fastest, least thinking",
        Effort::Medium => "balanced",
        Effort::High => "most thorough, slower and costlier",
        Effort::XHigh => "extra thorough, slower and costlier",
        Effort::Max => "maximum thinking",
    }
}

/// The efforts to offer for `model_id` given the provider's detailed list:
/// that model's advertised ladder (parsed via core `Effort::from_str`),
/// Auto-only for toggle-only/non-reasoning models, and the generic ladder
/// when the model is absent from the metadata. Pure, so it is unit-testable.
fn cli_effort_ladder(detailed: &[opencode::ModelInfo], model_id: &str) -> Vec<Option<Effort>> {
    match detailed.iter().find(|m| m.id == model_id) {
        Some(m) => {
            let mut out = vec![None];
            for wire in &m.efforts {
                if let Ok(e) = wire.parse::<Effort>() {
                    out.push(Some(e));
                }
            }
            out
        }
        None => generic_effort_ladder(),
    }
}

/// Fallback when no per-model metadata is available: Auto plus the broad
/// ladder (a superset is friendlier than hiding supported levels).
fn generic_effort_ladder() -> Vec<Option<Effort>> {
    let mut out = vec![None];
    out.extend(Effort::ALL.into_iter().map(Some));
    out
}

/// Arrow-key chooser for the thinking effort over an explicit ladder
/// (`None` entry = Auto). The current value is preselected when offered.
fn pick_effort_for(current: Option<Effort>, ladder: &[Option<Effort>]) -> Result<Option<Effort>> {
    let mut prompt = cliclack::select("Thinking effort");
    for entry in ladder {
        let (label, hint) = match entry {
            None => ("Auto".to_string(), "the model's own default".to_string()),
            Some(e) => (
                effort_display(*e).to_string(),
                effort_hint_text(*e).to_string(),
            ),
        };
        let hint = if *entry == current {
            format!("{hint} · current")
        } else {
            hint
        };
        prompt = prompt.item(*entry, label, hint);
    }
    if ladder.contains(&current) {
        prompt = prompt.initial_value(current);
    }
    Ok(prompt.interact()?)
}

/// Type-to-search model picker, then the effort chooser. Both choices become the
/// saved defaults used by `wot run`.
fn pick_model(
    settings: &SettingsStore,
    detailed: &[opencode::ModelInfo],
    current: Option<&str>,
) -> Result<()> {
    cliclack::intro(ui::bold(" sheys-wot · models "))?;

    let items: Vec<(String, String, &str)> = detailed
        .iter()
        .map(|m| {
            let hint = if Some(m.id.as_str()) == current {
                "current default"
            } else {
                ""
            };
            (m.id.clone(), m.id.clone(), hint)
        })
        .collect();
    let mut prompt = cliclack::select(format!(
        "Pick a model  {}",
        ui::dim("(just start typing to search)")
    ))
    .items(&items)
    .filter_mode()
    .max_rows(12);
    if let Some(cur) = current.filter(|c| detailed.iter().any(|m| m.id == *c)) {
        prompt = prompt.initial_value(cur.to_owned());
    }
    let model = prompt.interact()?;
    settings
        .set_default_model(&model)
        .context("saving the default model")?;

    // Offer THAT model's advertised ladder (generic fallback when absent).
    let ladder = cli_effort_ladder(detailed, &model);
    let effort = pick_effort_for(settings.load()?.default_effort, &ladder)?;
    settings
        .set_default_effort(effort)
        .context("saving the default effort")?;

    cliclack::outro(format!(
        "Default: {}  {}  {}",
        ui::bold(&model),
        ui::dim(&format!("· effort {}", effort_label(effort))),
        ui::dim("· used by `wot run`")
    ))?;
    Ok(())
}

/// Approval modes accepted on the command line.
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum ModeArg {
    /// Read-only commands run freely; edits and other commands ask
    Ask,
    /// Also let file edits inside the workspace run freely
    Auto,
    /// Never ask (disposable, sandboxed workspaces only)
    Yolo,
}

impl ModeArg {
    pub fn into_mode(self) -> ApprovalMode {
        match self {
            ModeArg::Ask => ApprovalMode::Ask,
            ModeArg::Auto => ApprovalMode::Auto,
            ModeArg::Yolo => ApprovalMode::Yolo,
        }
    }
}

pub fn mode_name(mode: ApprovalMode) -> &'static str {
    match mode {
        ApprovalMode::Ask => "ask",
        ApprovalMode::Auto => "auto",
        ApprovalMode::Yolo => "yolo",
    }
}

#[derive(Args)]
pub struct ModeCmdArgs {
    /// Set directly (ask, auto, yolo); omit to choose interactively
    #[arg(value_enum)]
    mode: Option<ModeArg>,
}

/// `wot mode [mode]`: choose how much the agent may do without asking.
pub fn mode(args: ModeCmdArgs) -> Result<()> {
    let settings = SettingsStore::default_location();
    let current = settings.load()?.default_mode.unwrap_or(ApprovalMode::Ask);
    let chosen = match args.mode {
        Some(m) => m.into_mode(),
        None => {
            if !std::io::stdin().is_terminal() {
                bail!("stdin is not a terminal; pass a mode: wot mode ask|auto|yolo");
            }
            cliclack::intro(ui::bold(" sheys-wot · approval mode "))?;
            let chosen = cliclack::select("How much may the agent do without asking?")
                .initial_value(current)
                .item(
                    ApprovalMode::Ask,
                    "ask",
                    "read-only commands run freely; edits and other commands ask",
                )
                .item(
                    ApprovalMode::Auto,
                    "auto",
                    "also edits files in the workspace freely; other commands ask",
                )
                .item(
                    ApprovalMode::Yolo,
                    "yolo",
                    "never asks — only for disposable, sandboxed workspaces",
                )
                .interact()?;
            settings
                .set_default_mode(chosen)
                .context("saving the approval mode")?;
            cliclack::outro(format!("Approval mode: {}", ui::bold(mode_name(chosen))))?;
            return Ok(());
        }
    };
    settings
        .set_default_mode(chosen)
        .context("saving the approval mode")?;
    outln!("Approval mode: {}", mode_name(chosen));
    Ok(())
}

#[derive(Args)]
pub struct EffortCmdArgs {
    /// Set directly (auto, none, minimal, low, medium, high, xhigh, max); omit to choose interactively
    #[arg(value_enum)]
    level: Option<EffortArg>,
}

/// `wot effort [level]`: change just the thinking effort. Interactively it
/// offers the saved default model's advertised ladder when metadata is
/// reachable, else the generic ladder.
pub async fn effort(args: EffortCmdArgs) -> Result<()> {
    let settings = SettingsStore::default_location();
    let loaded = settings.load()?;
    let current = loaded.default_effort;
    let chosen = match args.level {
        Some(level) => level.into_effort(),
        None => {
            if !std::io::stdin().is_terminal() {
                bail!(
                    "stdin is not a terminal; pass a level: wot effort auto|none|minimal|low|medium|high|xhigh|max"
                );
            }
            cliclack::intro(ui::bold(" sheys-wot · effort "))?;
            let ladder = match (loaded.default_model.as_deref(), require_key()) {
                (Some(model), Ok(key)) => {
                    match opencode::list_models_detailed(&go_root(), &key.key).await {
                        Ok(detailed) => cli_effort_ladder(&detailed, model),
                        Err(_) => generic_effort_ladder(),
                    }
                }
                _ => generic_effort_ladder(),
            };
            let chosen = pick_effort_for(current, &ladder)?;
            settings
                .set_default_effort(chosen)
                .context("saving the default effort")?;
            cliclack::outro(format!(
                "Thinking effort: {}",
                ui::bold(effort_label(chosen))
            ))?;
            return Ok(());
        }
    };
    settings
        .set_default_effort(chosen)
        .context("saving the default effort")?;
    outln!("Thinking effort: {}", effort_label(chosen));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_shape_checks() {
        assert!(key_shape_error("").is_some());
        assert!(key_shape_error("   ").is_some());
        assert!(key_shape_error("abc").is_some());
        assert!(key_shape_error("has space inside").is_some());
        assert!(key_shape_error("  sk-abcdefghijkl  ").is_none());
    }

    #[test]
    fn usage_lines_skip_missing_windows() {
        use wot_core::llm::opencode::Window;
        let u = UsageReport {
            rolling: Some(Window {
                status: "ok".into(),
                percent: 20.0,
                resets_at: None,
            }),
            weekly: None,
            monthly: Some(Window {
                status: "rate-limited".into(),
                percent: 100.0,
                resets_at: Some("soon".into()),
            }),
        };
        let lines = usage_lines(&u);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("5-hour") && lines[0].contains("20% used"));
        assert!(lines[1].contains("rate-limited") && lines[1].contains("resets soon"));
    }

    #[test]
    fn effort_arg_covers_full_vocabulary() {
        use clap::ValueEnum;
        for (name, arg, effort) in [
            ("none", EffortArg::None, Some(Effort::None)),
            ("minimal", EffortArg::Minimal, Some(Effort::Minimal)),
            ("low", EffortArg::Low, Some(Effort::Low)),
            ("medium", EffortArg::Medium, Some(Effort::Medium)),
            ("high", EffortArg::High, Some(Effort::High)),
            ("xhigh", EffortArg::XHigh, Some(Effort::XHigh)),
            ("max", EffortArg::Max, Some(Effort::Max)),
            ("auto", EffortArg::Auto, None),
        ] {
            assert_eq!(EffortArg::from_str(name, false).unwrap(), arg, "{name}");
            assert_eq!(arg.into_effort(), effort, "{name}");
            // Non-auto names also parse through core `Effort::from_str`.
            if name != "auto" {
                assert_eq!(name.parse::<Effort>().unwrap().as_str(), name);
            }
        }
        assert_eq!(
            EffortArg::None.into_choice(),
            wot_protocol::EffortChoice::None
        );
        assert_eq!(
            EffortArg::XHigh.into_choice(),
            wot_protocol::EffortChoice::XHigh
        );
        assert_eq!(
            EffortArg::Max.into_choice(),
            wot_protocol::EffortChoice::Max
        );
    }

    #[test]
    fn cli_ladder_follows_model_metadata() {
        use wot_core::llm::opencode::ModelInfo;
        let detailed = vec![
            ModelInfo {
                id: "deepseek-v4.1-flash".into(),
                efforts: vec!["low".into(), "high".into(), "max".into()],
                reasoning: true,
                context: Some(1_000_000),
            },
            ModelInfo {
                id: "toggle".into(),
                efforts: vec![],
                reasoning: true,
                context: None,
            },
        ];
        assert_eq!(
            cli_effort_ladder(&detailed, "deepseek-v4.1-flash"),
            [
                None,
                Some(Effort::Low),
                Some(Effort::High),
                Some(Effort::Max)
            ]
        );
        // Toggle-only reasoning: Auto only.
        assert_eq!(cli_effort_ladder(&detailed, "toggle"), [None]);
        // Absent metadata: generic ladder.
        assert_eq!(
            cli_effort_ladder(&detailed, "unknown"),
            generic_effort_ladder()
        );
        assert!(generic_effort_ladder().contains(&Some(Effort::XHigh)));
    }
}

#[derive(Args)]
pub struct PassiveArgs {
    /// `on` or `off`; omit to show the current setting
    #[arg(value_parser = ["on", "off"])]
    state: Option<String>,
}

/// `wot passive [on|off]`: background learning (the daemon reads the setting on every pass).
pub fn passive(args: PassiveArgs) -> Result<()> {
    let settings = SettingsStore::default_location();
    if let Some(state) = args.state {
        settings.set_passive_learning(state == "on")?;
    }
    let on = settings.load()?.passive_enabled();
    outln!("Background learning is {}.", if on { "on" } else { "off" });
    Ok(())
}

#[derive(Args)]
pub struct GuardArgs {
    /// `stuck on|off` or `run-tokens <N|off>`; omit to show the settings
    #[arg(num_args = 0..=2)]
    setting: Vec<String>,
}

/// `wot guard`: runaway protection. A paused session continues with `wot run -c` / Resume.
pub fn guard(args: GuardArgs) -> Result<()> {
    let store = SettingsStore::default_location();
    match args.setting.as_slice() {
        [] => {}
        [k, v] if k == "stuck" && (v == "on" || v == "off") => {
            store.update_guard(|g| g.stuck = Some(v == "on"))?;
        }
        [k, v] if k == "run-tokens" => {
            let cap = if v == "off" {
                None
            } else {
                Some(
                    v.parse::<u64>()
                        .map_err(|_| anyhow::anyhow!("run-tokens takes a number or `off`"))?,
                )
            };
            store.update_guard(|g| g.max_run_tokens = cap)?;
        }
        _ => anyhow::bail!("usage: wot guard [stuck on|off] [run-tokens <N|off>]"),
    }
    let g = store.load()?.guard.unwrap_or_default();
    outln!(
        "Stuck detector: {}",
        if g.stuck.unwrap_or(true) { "on" } else { "off" }
    );
    match g.max_run_tokens {
        Some(n) => outln!("Run token cap: {n}"),
        None => outln!("Run token cap: none"),
    }
    Ok(())
}
