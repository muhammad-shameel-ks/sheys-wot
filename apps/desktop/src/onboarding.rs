//! First-run onboarding: a full-window multi-step wizard shown instead of the quick-chat
//! launch screen until the install is set up (see `Settings::needs_onboarding` in
//! `wot-core`; this module mirrors that rule over the raw `settings.json`, since the desktop
//! has no `wot-core` dependency). A data wipe re-arms it daemon-side (`onboarded: false`) and
//! the wipe ack re-opens it here. Steps: provider / API key, default wot, preferences, done.
use crate::settings_page::{
    CliModelRow, check_icon, cli_model_inputs, cli_model_options, cli_model_rows, dropdown_menu,
    dropdown_pill, dropdown_pill_enabled, effort_after_model_change_for,
    effort_options_for_provider, effort_wire_label, field_border, first_ready_agent, hairline,
    model_options, preferred_provider_model, provider_icon, provider_models_for,
    provider_status_text, searchable_cli_model_menu, segmented,
};
use crate::*;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

const STEPS: usize = 4;
const STEP_KEY: usize = 0;
const STEP_WOT: usize = 1;
const STEP_PREFS: usize = 2;
const STEP_DONE: usize = 3;
const PROVIDER: &str = "opencode-go";
const KEY_ENV: &str = "OPENCODE_API_KEY";
const MAX_GLOBAL_PROMPT_BYTES: usize = 64 * 1024;
const STARTER: &str = "A dependable all-around teammate for everyday tasks, writing, research, and code. Keep replies clear, direct, and easy to follow, and check your work before sharing it.";

pub(crate) const ONB_MODEL_MENU_OPEN: &str = "onboarding/model-menu/open";
pub(crate) const ONB_EFFORT_MENU_OPEN: &str = "onboarding/effort-menu/open";

pub struct OnboardState {
    /// The wizard is showing (replaces the whole app window).
    pub active: bool,
    /// The one-time "is this install set up?" check ran (live daemon only).
    pub checked: bool,
    pub step: usize,
    /// `"api"` or `"installed"`.
    pub provider_tab: String,
    /// Chosen backend provider (`None` = OpenCode Go API, `Some(...)` = CLI agent id).
    pub provider: Option<String>,
    /// Selected installed agent id on the Installed agents tab.
    pub selected_agent: Option<String>,
    pub key: TextEdit,
    pub key_saved: bool,
    pub has_key: bool,
    pub key_in_env: bool,
    pub verifying_key: bool,
    /// Key held after a network verification error so the user can choose "Save anyway".
    pub unverified_key: Option<String>,
    pub initial_default: String,
    pub created_in_wizard: Option<String>,
    pub name: TextEdit,
    pub persona: TextEdit,
    persona_loaded: bool,
    /// Last auto-generated starter persona; kept synced with `name` until edited manually.
    persona_auto: Option<String>,
    /// Unmodified persona loaded for `initial_default`, restored if user switches back to it.
    persona_existing: Option<(String, String)>,
    pub model: String,
    pub effort: Option<String>,
    pub effort_touched: bool,
    pub model_query: TextEdit,
    pub global: TextEdit,
    initial_global: String,
    pub passive: bool,
    pub status: String,
    pub error: bool,
    /// The default wot as finally chosen (shown on the last step).
    pub chosen: String,
}

impl Default for OnboardState {
    fn default() -> Self {
        Self {
            active: false,
            checked: false,
            step: 0,
            provider_tab: "api".to_string(),
            provider: None,
            selected_agent: None,
            key: TextEdit::new(""),
            key_saved: false,
            has_key: false,
            key_in_env: false,
            verifying_key: false,
            unverified_key: None,
            initial_default: "default".to_string(),
            created_in_wizard: None,
            name: TextEdit::new(""),
            persona: TextEdit::new(""),
            persona_loaded: false,
            persona_auto: None,
            persona_existing: None,
            model: String::new(),
            effort: None,
            effort_touched: false,
            model_query: TextEdit::new(""),
            global: TextEdit::new(""),
            initial_global: String::new(),
            passive: true,
            status: String::new(),
            error: false,
            chosen: "default".to_string(),
        }
    }
}

// ---------------------------------------------------------------- disk (pure, dir-parameterised)

fn normalize_provider(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim().to_ascii_lowercase();
    match raw.as_str() {
        "claude-code" | "claude" | "claude-code-cli" => Some("claude-code".to_string()),
        "opencode" | "opencode-cli" => Some("opencode".to_string()),
        "omp" | "oh-my-pi" | "oh-my-pi-cli" => Some("omp".to_string()),
        _ => None,
    }
}

/// The install counts as set up: the explicit flag wins, else a stored key, a configured
/// installed-agent provider, or a user-created wot means an existing install.
pub(crate) fn needs_onboarding(doc: &Value, has_key: bool, has_user_wots: bool) -> bool {
    match doc.get("onboarded").and_then(Value::as_bool) {
        Some(done) => !done,
        None => {
            let has_cli_provider =
                normalize_provider(doc.get("provider").and_then(Value::as_str)).is_some();
            !(has_key || has_user_wots || has_cli_provider)
        }
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn read_json_or_empty(path: &Path) -> std::io::Result<Value> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{} is not valid JSON ({e})", path.display()),
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Object(Map::new())),
        Err(e) => Err(e),
    }
}

pub(crate) fn stored_key_exists(dir: &Path) -> bool {
    read_json(&dir.join("credentials.json"))
        .and_then(|v| {
            v.get("providers")?
                .get(PROVIDER)?
                .get("api_key")?
                .as_str()
                .map(|k| !k.trim().is_empty())
        })
        .unwrap_or(false)
}

fn env_key_exists() -> bool {
    std::env::var(KEY_ENV).is_ok_and(|v| !v.trim().is_empty())
}

/// Windows: the profile directory's ACL already keeps other users out.
#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(bytes)?;
    drop(f);
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    std::fs::rename(&tmp, path)
}

/// Store the OpenCode Go key in `credentials.json`, the file `wot login` writes (same shape,
/// mode 0600; other providers' entries are kept).
pub(crate) fn save_key(dir: &Path, key: &str) -> std::io::Result<()> {
    let path = dir.join("credentials.json");
    let mut doc = read_json_or_empty(&path)?;
    let Some(root) = doc.as_object_mut() else {
        return Err(std::io::Error::other("credentials.json isn't an object"));
    };
    root.insert("version".into(), 1.into());
    let providers = root
        .entry("providers")
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(p) = providers.as_object_mut() {
        p.insert(
            PROVIDER.into(),
            serde_json::json!({ "api_key": key.trim() }),
        );
    }
    write_private(&path, serde_json::to_string_pretty(&doc)?.as_bytes())
}

/// Patch top-level keys of `settings.json`, keeping everything else. `Value::Null` deletes the key.
pub(crate) fn patch_settings(dir: &Path, patch: &[(&str, Value)]) -> std::io::Result<()> {
    let path = dir.join("settings.json");
    let mut doc = read_json_or_empty(&path)?;
    let Some(root) = doc.as_object_mut() else {
        return Err(std::io::Error::other("settings.json isn't an object"));
    };
    for (k, v) in patch {
        if v.is_null() {
            root.remove(*k);
        } else {
            root.insert((*k).to_string(), v.clone());
        }
    }
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&doc)?)?;
    std::fs::rename(&tmp, &path)
}

fn config_dir() -> PathBuf {
    crate::settings_page::config_dir()
}

/// Disk effects are skipped in the offline demo, headless snaps (unless `WOT_CONFIG_DIR` is
/// explicitly set), and unit tests (they must never touch the user's real config); pure helpers
/// are tested against a temp dir.
fn should_read_disk(s: &State) -> bool {
    (!cfg!(test)
        && !rune::is_headless()
        && std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_none()
        && !s.demo)
        || std::env::var_os("WOT_CONFIG_DIR").is_some()
}

fn persist(s: &State) -> bool {
    !s.demo && !cfg!(test)
}

fn model_settings_key(provider: Option<&str>) -> &'static str {
    match provider {
        Some("claude-code") => "claude_code_model",
        Some("opencode") => "opencode_model",
        Some("omp") => "omp_model",
        _ => "default_model",
    }
}

fn current_provider_model_from_doc(doc: &Value, provider: Option<&str>) -> String {
    doc.get(model_settings_key(provider))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

// ---------------------------------------------------------------- state transitions

/// One-time check on the first live roster: open the wizard when the install isn't set up.
pub fn on_roster(s: &mut State) {
    if s.onboarding.checked || s.demo || cfg!(test) {
        return;
    }
    s.onboarding.checked = true;
    let dir = config_dir();
    let doc = read_json(&dir.join("settings.json")).unwrap_or(Value::Null);
    let has_key = stored_key_exists(&dir) || env_key_exists();
    let has_user_wots = s.bots.iter().any(|b| b.id != "default");
    if needs_onboarding(&doc, has_key, has_user_wots) {
        open(s);
    }
}

fn close_dropdowns(s: &mut State) -> bool {
    let mut closed = false;
    for key in [ONB_MODEL_MENU_OPEN, ONB_EFFORT_MENU_OPEN] {
        closed |= s.expanded.remove(key);
    }
    closed
}

/// Start the wizard from step one.
pub fn open(s: &mut State) {
    close_dropdowns(s);
    let (has_key, key_in_env, doc) = if should_read_disk(s) {
        let dir = config_dir();
        let doc = read_json(&dir.join("settings.json")).unwrap_or(Value::Null);
        (stored_key_exists(&dir), env_key_exists(), doc)
    } else {
        (false, false, Value::Null)
    };
    let provider = normalize_provider(doc.get("provider").and_then(Value::as_str))
        .or_else(|| s.settings.provider.clone());
    let provider_tab = if provider.is_some() {
        "installed".to_string()
    } else {
        "api".to_string()
    };
    let selected_agent = provider.clone().or_else(|| {
        s.providers
            .iter()
            .find(|p| p.kind != "api" && p.ready)
            .map(|p| p.id.clone())
    });
    let initial_default = if s.bots.iter().any(|b| b.id == s.default_bot()) {
        s.default_bot()
    } else {
        "default".to_string()
    };
    let passive = doc
        .get("passive_learning")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| s.settings.passive_learning != Some(false));
    let global_text = doc
        .get("global_prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let model = if doc.is_object() {
        current_provider_model_from_doc(&doc, provider.as_deref())
    } else {
        match provider.as_deref() {
            Some("claude-code") => s.settings.claude_code_model.text.trim().to_string(),
            Some("opencode") => s.settings.opencode_model.text.trim().to_string(),
            Some("omp") => s.settings.omp_model.text.trim().to_string(),
            _ => s.settings.default_model.text.trim().to_string(),
        }
    };
    let effort = doc
        .get("default_effort")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| s.settings.default_effort.clone());

    let name_init = if initial_default == "default" {
        String::new()
    } else {
        initial_default.clone()
    };

    s.onboarding = OnboardState {
        active: true,
        checked: true,
        provider_tab,
        provider,
        selected_agent,
        has_key: has_key || key_in_env,
        key_in_env,
        initial_default: initial_default.clone(),
        name: TextEdit::new(name_init),
        model,
        effort,
        global: TextEdit::new(global_text.clone()),
        initial_global: global_text,
        passive,
        chosen: initial_default,
        ..OnboardState::default()
    };
    if s.connected && !s.demo {
        refresh_providers(s);
        request_models(s);
        let _ = send_op(s, serde_json::json!({ "type": "get_global_prompt" }));
    }
}

/// Open directly on `step` (snapshot scenes).
pub fn open_at(s: &mut State, step: usize) {
    open(s);
    s.onboarding.step = step.min(STEPS - 1);
    if step == STEP_WOT {
        enter_wot_step(s);
    } else if step == STEP_PREFS {
        enter_prefs_step(s);
    }
}

/// After a data wipe: the daemon cleared its flag; show the wizard again.
pub fn after_wipe(s: &mut State) {
    open(s);
}

/// Called when `providers` arrives from the daemon: preselects the first ready agent
/// if the user hasn't picked one yet.
pub fn on_providers(s: &mut State) {
    if !s.onboarding.active {
        return;
    }
    if s.onboarding.selected_agent.is_none() {
        let ready = s
            .providers
            .iter()
            .find(|p| p.kind != "api" && p.ready)
            .map(|p| p.id.clone());
        if let Some(id) = ready {
            s.onboarding.selected_agent = Some(id);
        }
    }
    if s.onboarding.step == STEP_PREFS {
        seed_prefs_model(s);
    }
}

/// Populate the onboarding global-prompt draft from `get_global_prompt` while untouched.
pub fn handle_global(s: &mut State, msg: &Value) -> bool {
    if !s.onboarding.active || msg.get("type").and_then(Value::as_str) != Some("global_prompt") {
        return false;
    }
    if s.onboarding.global.text == s.onboarding.initial_global {
        let prompt = msg
            .get("prompt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        s.onboarding.global = TextEdit::new(prompt.clone());
        s.onboarding.initial_global = prompt;
        return true;
    }
    false
}

fn fail(s: &mut State, msg: impl Into<String>) {
    s.onboarding.status = msg.into();
    s.onboarding.error = true;
}

fn finish_with(s: &mut State, completed: bool) {
    close_dropdowns(s);
    if persist(s) {
        if let Err(e) = patch_settings(&config_dir(), &[("onboarded", true.into())]) {
            fail(s, format!("Couldn't save settings: {e}"));
            return;
        }
        crate::settings_page::reload_saved_defaults(s);
    }
    let chosen = s.onboarding.chosen.clone();
    s.onboarding.active = false;
    s.onboarding.verifying_key = false;
    s.onboarding.status.clear();
    s.onboarding.error = false;
    if s.bots.iter().any(|b| b.id == chosen) {
        for b in s.bots.iter_mut() {
            b.is_default = b.id == chosen;
        }
    }
    let invalid_sel = !matches!(&s.sel, Sel::Session(id) if s.sessions.iter().any(|x| &x.id == id));
    if completed || s.sel == Sel::Draft || invalid_sel {
        s.selected_bot = chosen.clone();
        s.draft_bot = chosen;
        s.sel = Sel::Draft;
        s.draft.focused = true;
    }
    list_all(s);
    if s.connected && !s.demo {
        request_models(s);
        request_providers(s);
    }
}

fn finish(s: &mut State) {
    finish_with(s, true);
}

fn back(s: &mut State) {
    if s.onboarding.verifying_key {
        return;
    }
    close_dropdowns(s);
    s.onboarding.status.clear();
    s.onboarding.error = false;
    s.onboarding.unverified_key = None;
    s.onboarding.step = s.onboarding.step.saturating_sub(1);
}

fn starter_for(name: &str) -> String {
    let clean = name.trim();
    let heading = if clean.is_empty() { "default" } else { clean };
    format!("# {heading}\n\n{STARTER}\n")
}

/// Keep the Step 1 starter persona's `# <name>` heading synced with the Name field until
/// the user edits the persona text directly.
pub fn sync_starter(s: &mut State) {
    let o = &mut s.onboarding;
    if !o.active || o.step != STEP_WOT {
        return;
    }
    let typed = o.name.text.trim();
    let target = if typed.is_empty() { "default" } else { typed };
    if let Some(prev) = o.persona_auto.clone() {
        if o.persona.text != prev {
            o.persona_auto = None;
            o.persona_existing = None;
            return;
        }
        if let Some((orig_bot, orig_text)) = o.persona_existing.as_ref()
            && target == orig_bot
        {
            o.persona = TextEdit::new(orig_text.clone());
            o.persona_auto = None;
            return;
        }
        let want = starter_for(target);
        if want != prev {
            o.persona = TextEdit::new(want.clone());
            o.persona_auto = Some(want);
        }
        return;
    }
    if let Some((orig_bot, orig_text)) = o.persona_existing.as_ref() {
        if o.persona.text != *orig_text {
            o.persona_existing = None;
            return;
        }
        if target != orig_bot {
            let want = starter_for(target);
            o.persona = TextEdit::new(want.clone());
            o.persona_auto = Some(want);
        }
    }
}

fn enter_wot_step(s: &mut State) {
    if !s.onboarding.persona_loaded {
        let typed = s.onboarding.name.text.trim().to_string();
        let target = if typed.is_empty() {
            s.onboarding.initial_default.clone()
        } else {
            typed
        };
        let existing = s
            .bots
            .iter()
            .find(|b| b.id == target)
            .or_else(|| s.bots.iter().find(|b| b.id == "default"))
            .map(|b| b.agents_md.clone())
            .filter(|t| !t.trim().is_empty());
        match existing {
            Some(text) => {
                let target_starter = starter_for(&target);
                if text.trim() == target_starter.trim() {
                    s.onboarding.persona_auto = Some(text.clone());
                    s.onboarding.persona_existing = None;
                } else {
                    s.onboarding.persona_auto = None;
                    s.onboarding.persona_existing = Some((target.clone(), text.clone()));
                }
                s.onboarding.persona = TextEdit::new(text);
            }
            None => {
                let starter = starter_for(&target);
                s.onboarding.persona_auto = Some(starter.clone());
                s.onboarding.persona_existing = None;
                s.onboarding.persona = TextEdit::new(starter);
            }
        }
        s.onboarding.persona_loaded = true;
    }
    sync_starter(s);
}

fn active_provider_str(s: &State) -> &str {
    s.onboarding.provider.as_deref().unwrap_or("api")
}

fn seed_prefs_model(s: &mut State) {
    let prov = active_provider_str(s).to_string();
    if s.onboarding.model.trim().is_empty() {
        let from_settings = match prov.as_str() {
            "claude-code" => s.settings.claude_code_model.text.trim(),
            "opencode" => s.settings.opencode_model.text.trim(),
            "omp" => s.settings.omp_model.text.trim(),
            _ => s.settings.default_model.text.trim(),
        };
        if !from_settings.is_empty() {
            s.onboarding.model = from_settings.to_string();
        } else if prov != "api" {
            let pref = preferred_provider_model(s, &prov);
            if !pref.is_empty() {
                s.onboarding.model = pref;
            }
        }
    }
    let model_val = effective_onb_model(s);
    let prev = s.onboarding.effort.take();
    let models = prefs_effort_models(s);
    s.onboarding.effort = effort_after_model_change_for(Some(&prov), &model_val, models, prev);
}

fn enter_prefs_step(s: &mut State) {
    close_dropdowns(s);
    seed_prefs_model(s);
    if s.connected && !s.demo && s.models.is_empty() && s.onboarding.has_key {
        request_models(s);
    }
}

fn commit_api_key(
    s: &mut State,
    key: &str,
    models: Vec<ModelEntry>,
    advance: bool,
) -> Result<(), String> {
    if persist(s) {
        save_key(&config_dir(), key).map_err(|e| format!("Couldn't save the key: {e}"))?;
        patch_settings(&config_dir(), &[("provider", Value::Null)])
            .map_err(|e| format!("Couldn't save settings: {e}"))?;
        crate::settings_page::reload_saved_defaults(s);
    }
    s.onboarding.provider = None;
    s.onboarding.key = TextEdit::new("");
    s.onboarding.unverified_key = None;
    s.onboarding.verifying_key = false;
    s.onboarding.key_saved = true;
    s.onboarding.has_key = true;
    s.onboarding.status.clear();
    s.onboarding.error = false;
    if !models.is_empty() {
        s.models = models;
        s.models_requested = true;
        s.models_gen = s.models_gen.wrapping_add(1);
    }
    if s.connected && !s.demo {
        s.models_requested = true;
        let _ = send_op(s, serde_json::json!({ "type": "list_models" }));
        refresh_providers(s);
    }
    if advance {
        enter_wot_step(s);
        s.onboarding.step = STEP_WOT;
    }
    Ok(())
}

/// Fold `api_key_check` from `wotd`.
pub fn handle_api_key_check(s: &mut State, msg: &Value) -> bool {
    let req = get_str(msg, "req_id");
    let Some((kind, pending_key)) = s.pending.remove(&req) else {
        return false;
    };
    if kind != "check_api_key" {
        s.pending.insert(req, (kind, pending_key));
        return false;
    }
    s.onboarding.verifying_key = false;
    if !s.onboarding.active {
        return true;
    }
    let ok = get(msg, "ok").as_bool().unwrap_or(false);
    let status = get_str(msg, "status");
    let message = get_str(msg, "message");
    if ok {
        let models: Vec<ModelEntry> = get(msg, "models")
            .as_array()
            .map(|a| a.iter().filter_map(parse_model_entry).collect())
            .unwrap_or_default();
        if let Err(e) = commit_api_key(s, &pending_key, models, true) {
            fail(s, e);
        }
    } else if status == "network" {
        s.onboarding.unverified_key = Some(pending_key);
        fail(
            s,
            if message.is_empty() {
                "Couldn't reach OpenCode to verify the key.".to_string()
            } else {
                message
            },
        );
    } else {
        s.onboarding.unverified_key = None;
        fail(
            s,
            if message.is_empty() {
                "OpenCode rejected this API key.".to_string()
            } else {
                message
            },
        );
    }
    true
}

/// Handle `Error` for an in-flight `check_api_key`: an older daemon that doesn't know
/// `Op::CheckApiKey` answers `bad_request`, so fall back seamlessly to saving + `list_models`.
pub fn handle_api_key_error(s: &mut State, code: &str, why: &str) {
    s.onboarding.verifying_key = false;
    if !s.onboarding.active {
        return;
    }
    if code == "bad_request" {
        let key = s.onboarding.key.text.trim().to_string();
        if !key.is_empty()
            && let Err(e) = commit_api_key(s, &key, Vec::new(), true)
        {
            fail(s, e);
        }
        return;
    }
    fail(
        s,
        if why.is_empty() {
            "Couldn't verify the API key.".to_string()
        } else {
            why.to_string()
        },
    );
}

fn save_unverified_key(s: &mut State) {
    let Some(key) = s.onboarding.unverified_key.take() else {
        return;
    };
    if let Err(e) = commit_api_key(s, &key, Vec::new(), true) {
        fail(s, e);
    }
}

/// Apply the current step's choices, then move on. Empty fields are the skip.
fn next(s: &mut State) {
    if s.onboarding.verifying_key {
        return;
    }
    close_dropdowns(s);
    s.onboarding.status.clear();
    s.onboarding.error = false;
    match s.onboarding.step {
        STEP_KEY => {
            if s.onboarding.provider_tab == "installed" {
                let chosen_id = s.onboarding.selected_agent.clone().filter(|id| {
                    s.providers
                        .iter()
                        .any(|p| &p.id == id && p.kind != "api" && p.ready)
                });
                let Some(id) = chosen_id else {
                    return fail(
                        s,
                        "Pick a ready installed agent above, or switch to OpenCode Go API (or Skip setup).",
                    );
                };
                let prev_provider = s.onboarding.provider.clone();
                if prev_provider.as_deref() != Some(id.as_str()) {
                    s.onboarding.model.clear();
                    s.onboarding.effort = None;
                    s.onboarding.effort_touched = false;
                }
                s.onboarding.provider = Some(id.clone());
                let def_model = preferred_provider_model(s, &id);
                if s.onboarding.model.trim().is_empty() && !def_model.is_empty() {
                    s.onboarding.model = def_model.clone();
                }
                if persist(s) {
                    let mut patch: Vec<(&str, Value)> = vec![("provider", id.clone().into())];
                    if !def_model.is_empty() {
                        patch.push((model_settings_key(Some(&id)), def_model.into()));
                    }
                    if let Err(e) = patch_settings(&config_dir(), &patch) {
                        return fail(s, format!("Couldn't save settings: {e}"));
                    }
                    crate::settings_page::reload_saved_defaults(s);
                }
                enter_wot_step(s);
            } else {
                let key = s.onboarding.key.text.trim().to_string();
                if !key.is_empty() {
                    if key.chars().any(char::is_whitespace) || key.chars().count() < 8 {
                        return fail(
                            s,
                            "That doesn't look like an API key; no spaces, 8+ characters.",
                        );
                    }
                    if s.onboarding.provider.is_some() {
                        s.onboarding.model.clear();
                        s.onboarding.effort = None;
                        s.onboarding.effort_touched = false;
                    }
                    if s.connected && !s.demo {
                        let req_id = s.next_req();
                        if send_op_with_id(
                            s,
                            req_id.clone(),
                            serde_json::json!({ "type": "check_api_key", "key": key }),
                        ) {
                            s.pending.insert(req_id, ("check_api_key".to_string(), key));
                            s.onboarding.verifying_key = true;
                            s.onboarding.unverified_key = None;
                            s.onboarding.status = "Checking key with OpenCode\u{2026}".to_string();
                            s.onboarding.error = false;
                            return;
                        }
                        return fail(
                            s,
                            "Couldn't reach wotd — check that the daemon is running and try again.",
                        );
                    }
                    if let Err(e) = commit_api_key(s, &key, Vec::new(), false) {
                        return fail(s, e);
                    }
                } else {
                    let had_cli = s.onboarding.provider.take().is_some();
                    if had_cli {
                        s.onboarding.model.clear();
                        s.onboarding.effort = None;
                        s.onboarding.effort_touched = false;
                    }
                    if persist(s) && (had_cli || s.onboarding.has_key) {
                        if let Err(e) = patch_settings(&config_dir(), &[("provider", Value::Null)])
                        {
                            return fail(s, format!("Couldn't save settings: {e}"));
                        }
                        crate::settings_page::reload_saved_defaults(s);
                    }
                }
                enter_wot_step(s);
            }
        }
        STEP_WOT => {
            if let Err(e) = apply_wot(s) {
                return fail(s, e);
            }
            enter_prefs_step(s);
        }
        STEP_PREFS => {
            if let Err(e) = apply_prefs(s) {
                return fail(s, e);
            }
        }
        _ => return finish(s),
    }
    s.onboarding.step = (s.onboarding.step + 1).min(STEPS - 1);
}

/// Name empty / `default`: edit the built-in wot's persona. Any other name: create that wot
/// (or update it if it's the current default / already created in this wizard run) and make it
/// the default for quick chats.
fn apply_wot(s: &mut State) -> Result<(), String> {
    sync_starter(s);
    let typed = s.onboarding.name.text.trim().to_string();
    let name = if typed.is_empty() {
        "default".to_string()
    } else {
        typed
    };
    if !crate::wot_admin::valid_name(&name) {
        return Err("Name: lowercase letters, digits, - or _ (max 32).".into());
    }
    let body = s.onboarding.persona.text.replace("{name}", &name);
    let already_exists = s.bots.iter().any(|b| b.id == name);
    let editable_existing = name == "default"
        || name == s.onboarding.initial_default
        || s.onboarding.created_in_wizard.as_deref() == Some(name.as_str());

    if already_exists && !editable_existing {
        return Err(format!("@{name} already exists; pick another name."));
    }

    let agents_md = if body.trim().is_empty() {
        starter_for(&name)
    } else {
        body
    };

    if already_exists {
        let current = s
            .bots
            .iter()
            .find(|b| b.id == name)
            .map(|b| b.agents_md.clone())
            .unwrap_or_default();
        if agents_md.trim() != current.trim() && !agents_md.trim().is_empty() {
            let ok = send_op(
                s,
                serde_json::json!({ "type": "update_bot", "bot": name, "agents_md": agents_md }),
            );
            if !s.demo && !ok {
                return Err(
                    "Couldn't reach wotd — check that the daemon is running and try again.".into(),
                );
            }
            if s.demo
                && let Some(b) = s.bots.iter_mut().find(|b| b.id == name)
            {
                b.agents_md = agents_md.clone();
            }
        }
    } else {
        let ok = send_op(
            s,
            serde_json::json!({ "type": "create_bot", "name": name, "agents_md": agents_md }),
        );
        if !s.demo && !ok {
            return Err(
                "Couldn't reach wotd — check that the daemon is running and try again.".into(),
            );
        }
        if s.demo {
            s.bots.push(crate::Bot {
                id: name.clone(),
                preview: String::new(),
                status: "idle".to_string(),
                is_default: false,
                look: crate::Look::derived(&name),
                agents_md,
                model_role_default: String::new(),
            });
        }
        s.onboarding.created_in_wizard = Some(name.clone());
    }

    let ok = send_op(
        s,
        serde_json::json!({ "type": "set_default_bot", "bot": name }),
    );
    if !s.demo && !ok {
        return Err("Couldn't reach wotd — check that the daemon is running and try again.".into());
    }
    if s.demo {
        for b in s.bots.iter_mut() {
            b.is_default = b.id == name;
        }
    }
    let _ = send_op(s, serde_json::json!({ "type": "list_bots" }));
    s.onboarding.chosen = name;
    Ok(())
}

fn apply_prefs(s: &mut State) -> Result<(), String> {
    let global = s.onboarding.global.text.trim().to_string();
    if global.len() > MAX_GLOBAL_PROMPT_BYTES {
        return Err(format!(
            "Global prompt is too large (max {} KiB).",
            MAX_GLOBAL_PROMPT_BYTES / 1024
        ));
    }
    if global != s.onboarding.initial_global || !global.is_empty() {
        let ok = send_op(
            s,
            serde_json::json!({ "type": "set_global_prompt", "prompt": global }),
        );
        if !s.demo && !ok {
            return Err(
                "Couldn't reach wotd — check that the daemon is running and try again.".into(),
            );
        }
        s.onboarding.initial_global = global;
    }
    if persist(s) {
        let prov = s.onboarding.provider.as_deref();
        let model_key = model_settings_key(prov);
        let model_val = s.onboarding.model.trim().to_string();
        let mut patch: Vec<(&str, Value)> = vec![("passive_learning", s.onboarding.passive.into())];
        if !model_val.is_empty() {
            patch.push((model_key, model_val.into()));
        }
        if let Some(eff) = &s.onboarding.effort {
            patch.push(("default_effort", eff.clone().into()));
        } else if s.onboarding.effort_touched {
            patch.push(("default_effort", Value::Null));
        }
        patch_settings(&config_dir(), &patch)
            .map_err(|e| format!("Couldn't save settings: {e}"))?;
        crate::settings_page::reload_saved_defaults(s);
    }
    Ok(())
}

fn skip(s: &mut State) {
    if s.onboarding.verifying_key {
        return;
    }
    finish_with(s, false);
}

// ---------------------------------------------------------------- view

fn field(label: &str, key: &str, input: El) -> El {
    col()
        .key(format!("onb-field-{key}"))
        .w_full()
        .gap(6.0)
        .child(
            text(label.to_string())
                .key(format!("onb-label-{key}"))
                .font(body(13.0, 500.0))
                .color(c(TEXT2)),
        )
        .child(input)
}

fn single_input_box(value: &TextEdit, key: &str, label: &str, placeholder: &str, h: f32) -> El {
    let (bw, bc) = field_border(value.focused, false);
    text_input(value, body(14.0, 400.0))
        .key(key.to_string())
        .label(label.to_string())
        .placeholder(placeholder.to_string(), c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .single_line()
        .w_full()
        .h(h)
        .px(12.0)
        .radius(12.0)
        .fill(c(SURFACE))
        .border(bw, c(bc))
        .motion(motion::SNAP)
}

fn multiline_input_box(value: &TextEdit, key: &str, label: &str, placeholder: &str, h: f32) -> El {
    let (bw, bc) = field_border(value.focused, false);
    text_input(value, body(14.0, 400.0))
        .key(key.to_string())
        .label(label.to_string())
        .placeholder(placeholder.to_string(), c(TEXT3))
        .color(c(TEXT))
        .return_inserts_newline(true)
        .w_full()
        .h(h)
        .px(12.0)
        .py(10.0)
        .radius(12.0)
        .fill(c(SURFACE))
        .border(bw, c(bc))
        .motion(motion::SNAP)
}

fn dots(step: usize) -> El {
    let mut r = row().key("onb-dots").gap(8.0).center_y();
    for i in 0..STEPS {
        r = r.child(
            el().key(format!("onb-dot-{i}"))
                .w(if i == step { 20.0 } else { 8.0 })
                .h(8.0)
                .radius(4.0)
                .fill(c(if i == step {
                    TEXT
                } else if i < step {
                    TEXT3
                } else {
                    BORDER3
                }))
                .motion(motion::SNAP),
        );
    }
    r
}

fn set_provider_tab(s: &mut State, v: &str) {
    s.onboarding.provider_tab = v.to_string();
    s.onboarding.status.clear();
    s.onboarding.error = false;
    s.onboarding.unverified_key = None;
    if v == "installed" && s.onboarding.selected_agent.is_none() {
        let ready = first_ready_agent(s);
        if s.providers.iter().any(|p| p.id == ready && p.ready) {
            s.onboarding.selected_agent = Some(ready);
        }
    }
}

fn pick_agent(s: &mut State, id: &str) {
    s.onboarding.selected_agent = Some(id.to_string());
    s.onboarding.status.clear();
    s.onboarding.error = false;
}

fn passive_set(s: &mut State, on: bool) {
    s.onboarding.passive = on;
}

fn set_passive_seg(s: &mut State, v: &str) {
    passive_set(s, v == "on");
}

fn effective_onb_model(s: &State) -> String {
    let cur = s.onboarding.model.trim();
    if !cur.is_empty() {
        return cur.to_string();
    }
    match active_provider_str(s) {
        "claude-code" => "sonnet".to_string(),
        "opencode" => "opencode/big-pickle".to_string(),
        "omp" => "anthropic/claude-sonnet-5-5".to_string(),
        _ => "kimi-k3".to_string(),
    }
}

fn prefs_effort_models(s: &State) -> &[ModelEntry] {
    let prov = active_provider_str(s);
    if prov != "api" {
        let p_models = provider_models_for(s, prov);
        if !p_models.is_empty() {
            return p_models;
        }
    }
    &s.models
}

fn pick_onb_model(s: &mut State, v: &str) {
    let prov = active_provider_str(s).to_string();
    s.onboarding.model = v.to_string();
    let prev = s.onboarding.effort.take();
    let models = prefs_effort_models(s);
    s.onboarding.effort = effort_after_model_change_for(Some(&prov), v, models, prev);
    s.expanded.remove(ONB_MODEL_MENU_OPEN);
    s.expanded.remove(ONB_EFFORT_MENU_OPEN);
}

fn set_onb_effort(s: &mut State, v: &str) {
    s.onboarding.effort_touched = true;
    s.onboarding.effort = match v {
        "auto" => None,
        other => Some(other.to_string()),
    };
}

fn provider_display_name(s: &State, id: &str) -> String {
    s.providers
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| match id {
            "claude-code" => "Claude Code".to_string(),
            "opencode" => "OpenCode".to_string(),
            "omp" => "Oh My Pi".to_string(),
            _ => id.to_string(),
        })
}

fn agent_list_card(s: &State) -> El {
    let agents: Vec<&ProviderEntry> = s.providers.iter().filter(|p| p.kind != "api").collect();
    let selected = s.onboarding.selected_agent.as_deref();
    let mut card = col()
        .key("onb-agent-card")
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER));

    if agents.is_empty() {
        card = card.child(
            row()
                .key("onb-agent-empty")
                .w_full()
                .h(56.0)
                .px(14.0)
                .center_y()
                .child(
                    text(if s.providers_loading {
                        "Scanning installed agents\u{2026}".to_string()
                    } else {
                        "No installed agents found (Claude Code, OpenCode, Oh My Pi).".to_string()
                    })
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3)),
                ),
        );
    } else {
        for (i, p) in agents.iter().enumerate() {
            if i > 0 {
                card = card.child(hairline(&format!("onb-agent-sep-{i}")));
            }
            let sel = selected == Some(p.id.as_str()) && p.ready;
            let id = p.id.clone();
            let mut title_row = row()
                .key(format!("onb-agent-{}-title", p.id))
                .center_y()
                .gap(6.0)
                .child(
                    text(p.name.clone())
                        .font(body(14.0, 600.0))
                        .color(c(if p.ready { TEXT } else { TEXT2 })),
                );
            if let Some(v) = &p.version
                && !v.is_empty()
            {
                title_row = title_row.child(
                    text(format!("v{v}"))
                        .font(body(12.0, 500.0))
                        .color(c(TEXT3)),
                );
            }
            let mut row_el = row()
                .key(format!("onb-agent-row-{}", p.id))
                .w_full()
                .min_h(56.0)
                .px(14.0)
                .py(10.0)
                .gap(12.0)
                .center_y()
                .opacity(if p.ready { 1.0 } else { 0.65 });
            if p.ready {
                row_el = row_el
                    .role("button")
                    .label(format!("Use {}", p.name))
                    .focus_ring(1.5, 2.0, c(TEXT))
                    .hover_fill(c(if sel { BUBBLE_BOT } else { SURFACE2 }))
                    .press_scale(0.995)
                    .motion(motion::SNAP)
                    .on_press(move |st: &mut State| pick_agent(st, &id));
                if sel {
                    row_el = row_el.fill(c(BUBBLE_BOT));
                }
            }
            row_el = row_el
                .child(
                    row()
                        .key(format!("onb-agent-{}-icon-slot", p.id))
                        .size(24.0, 24.0)
                        .center()
                        .shrink()
                        .child(provider_icon(
                            Some(&p.id),
                            &format!("onb-agent-{}-icon", p.id),
                            sel,
                        )),
                )
                .child(
                    col()
                        .key(format!("onb-agent-{}-body", p.id))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(title_row)
                        .child(
                            text(provider_status_text(p))
                                .font(body(12.5, 400.0))
                                .color(c(TEXT3)),
                        ),
                );
            if sel {
                row_el = row_el.child(check_icon(&format!("onb-agent-{}-check", p.id), TEXT));
            }
            card = card.child(row_el);
        }
    }

    card = card.child(hairline("onb-agent-rescan-sep"));
    let busy = s.providers_loading;
    let mut rescan = row()
        .key("onb-agent-rescan")
        .w_full()
        .h(42.0)
        .px(14.0)
        .center_y()
        .gap(8.0);
    if !busy {
        rescan = rescan
            .role("button")
            .label("Rescan installed agents".to_string())
            .focus_ring(1.5, 2.0, c(TEXT))
            .hover_fill(c(SURFACE2))
            .on_press(|st: &mut State| refresh_providers(st));
    }
    rescan = rescan
        .child(icons::icon(
            "onb-agent-rescan-icon",
            icons::Icon::Plus,
            15.0,
            c(TEXT3),
        ))
        .child(
            text(if busy {
                "Scanning installed agents\u{2026}".to_string()
            } else {
                "Rescan installed agents".to_string()
            })
            .font(body(13.0, 500.0))
            .color(c(TEXT3)),
        );
    card.child(rescan)
}

fn onb_model_field(s: &State) -> El {
    let prov = active_provider_str(s);
    let current = effective_onb_model(s);
    let open = s.expanded.contains(ONB_MODEL_MENU_OPEN);

    let (pill_label, pill_icon, enabled, menu) = if prov == "api" {
        let opts = model_options(&s.onboarding.model, &s.models);
        let display = super::model_label(s, "api", &current);
        let icon = Some(provider_icon(
            Some(super::model_icon_provider("api", &current)),
            "onb-model/icon",
            true,
        ));
        let enabled = dropdown_pill_enabled(opts.len(), false);
        let menu = if open {
            let menu_opts: Vec<(String, String)> = opts
                .into_iter()
                .map(|m| {
                    let lbl = super::model_label(s, "api", &m);
                    (m, lbl)
                })
                .collect();
            Some(dropdown_menu(
                "onb-model-menu",
                &menu_opts,
                &current,
                pick_onb_model,
                ONB_MODEL_MENU_OPEN,
            ))
        } else {
            None
        };
        (display, icon, enabled, menu)
    } else {
        let known = provider_models_for(s, prov);
        let fallback: &[&str] = match prov {
            "claude-code" => &["sonnet", "opus", "haiku"],
            "opencode" => &["opencode/big-pickle"],
            "omp" => &["anthropic/claude-sonnet-5-5"],
            _ => &[],
        };
        let options = cli_model_options(&current, known, fallback);
        let rows: Vec<CliModelRow> = cli_model_rows(&cli_model_inputs(s, prov, &options));
        let pill_label = rows
            .iter()
            .find(|r| r.ids.contains(&current))
            .map(|r| r.label.clone())
            .unwrap_or_else(|| current.clone());
        let icon_id = rows
            .iter()
            .find(|r| r.ids.contains(&current))
            .map_or(current.as_str(), |r| r.ids[0].as_str());
        let icon = Some(provider_icon(
            Some(super::model_icon_provider(prov, icon_id)),
            "onb-model/icon",
            true,
        ));
        let enabled = dropdown_pill_enabled(options.len(), false);
        let menu = if open {
            Some(searchable_cli_model_menu(
                "onb-model-menu",
                &s.onboarding.model_query,
                |st: &mut State| &mut st.onboarding.model_query,
                prov,
                &rows,
                &current,
                pick_onb_model,
                ONB_MODEL_MENU_OPEN,
            ))
        } else {
            None
        };
        (pill_label, icon, enabled, menu)
    };

    field(
        "Default model",
        "model",
        dropdown_pill(
            "onb-model",
            "Default model",
            &pill_label,
            pill_icon,
            ONB_MODEL_MENU_OPEN,
            open,
            enabled,
            menu,
        ),
    )
}

fn onb_effort_field(s: &State) -> El {
    let prov = active_provider_str(s);
    let current_model = effective_onb_model(s);
    let models = prefs_effort_models(s);
    let opts = effort_options_for_provider(
        Some(prov),
        &current_model,
        models,
        s.onboarding.effort.as_deref(),
    );
    let control = if opts.len() > 4 {
        let selected = opts.iter().find(|o| o.active).unwrap_or(&opts[0]);
        let open = s.expanded.contains(ONB_EFFORT_MENU_OPEN);
        let menu = if open {
            let menu_opts: Vec<(String, String)> = opts
                .iter()
                .map(|o| (o.value.clone(), o.label.clone()))
                .collect();
            Some(dropdown_menu(
                "onb-effort-menu",
                &menu_opts,
                &selected.value,
                set_onb_effort,
                ONB_EFFORT_MENU_OPEN,
            ))
        } else {
            None
        };
        dropdown_pill(
            "onb-effort",
            "Thinking effort",
            &selected.label,
            None,
            ONB_EFFORT_MENU_OPEN,
            open,
            dropdown_pill_enabled(opts.len(), false),
            menu,
        )
    } else {
        let tuples: Vec<(&str, &str, bool)> = opts
            .iter()
            .map(|o| (o.value.as_str(), o.label.as_str(), o.active))
            .collect();
        segmented("onb-effort", &tuples, set_onb_effort)
    };
    field("Thinking effort", "effort", control)
}

/// Escape closes any open onboarding dropdown first; otherwise returns to the previous step
/// (unless a key verification request is in flight). Step 0 stays put.
fn onboarding_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if !matches!(ev.key, Key::Escape) {
        return false;
    }
    if close_dropdowns(s) {
        return true;
    }
    if s.onboarding.step > 0 && !s.onboarding.verifying_key {
        back(s);
        true
    } else {
        false
    }
}

fn preview_bot(s: &State) -> Option<Bot> {
    let o = &s.onboarding;
    if o.step == STEP_WOT {
        let typed = o.name.text.trim();
        let target = if typed.is_empty() { "default" } else { typed };
        if let Some(existing) = s.bots.iter().find(|b| b.id == target) {
            let mut b = existing.clone();
            b.is_default = true;
            return Some(b);
        }
        return Some(Bot {
            id: target.to_string(),
            preview: String::new(),
            status: "idle".to_string(),
            is_default: true,
            look: crate::Look::derived(target),
            agents_md: String::new(),
            model_role_default: String::new(),
        });
    }
    s.bots
        .iter()
        .find(|b| b.id == o.chosen)
        .or_else(|| s.bots.iter().find(|b| b.is_default))
        .or(s.bots.first())
        .cloned()
}

pub fn view(s: &State) -> El {
    let o = &s.onboarding;
    let (title, lead): (String, &str) = match o.step {
        STEP_KEY => (
            "Welcome to sheys-wot".into(),
            "Choose how your wots think — connect an OpenCode Go key or an installed agent.",
        ),
        STEP_WOT => (
            "Your default wot".into(),
            "A wot is a named teammate. This one opens every new chat.",
        ),
        STEP_PREFS => (
            "A few preferences".into(),
            "All optional, and all changeable later in Settings.",
        ),
        _ => (
            "You're all set".into(),
            "Start a chat, or tune things later in Settings.",
        ),
    };

    let mut content = col()
        .key(format!("onb-content-{}", o.step))
        .w_full()
        .gap(16.0);
    match o.step {
        STEP_KEY => {
            let ready_count = s
                .providers
                .iter()
                .filter(|p| p.kind != "api" && p.ready)
                .count();
            let installed_label: &'static str = match ready_count {
                0 => "Installed agents",
                1 => "Installed agents (1 ready)",
                2 => "Installed agents (2 ready)",
                3 => "Installed agents (3 ready)",
                _ => "Installed agents (ready)",
            };
            let tier_opts = [
                ("api", "OpenCode Go API", o.provider_tab != "installed"),
                ("installed", installed_label, o.provider_tab == "installed"),
            ];
            content = content.child(segmented("onb-provider-tier", &tier_opts, set_provider_tab));

            if o.provider_tab == "installed" {
                content = content.child(agent_list_card(s)).child(
                    text("Uses your CLI's own sign-in and subscription — no OpenCode API key required.")
                        .key("onb-agent-help")
                        .font(body(13.0, 400.0))
                        .color(c(MUTED))
                        .w_full(),
                );
            } else {
                if o.has_key && !o.key_saved {
                    let note = if o.key_in_env {
                        "OPENCODE_API_KEY is set in your environment. Paste a key below only to store one in config."
                    } else {
                        "You're already signed in. Paste a new key only to replace it."
                    };
                    content = content.child(
                        text(note.to_string())
                            .key("onb-key-have")
                            .font(body(13.5, 400.0))
                            .color(c(TEXT2)),
                    );
                }
                content = content
                    .child(field(
                        "OpenCode Go API key",
                        "key",
                        single_input_box(
                            &o.key,
                            "onb-key",
                            "OpenCode Go API key",
                            "Paste your key (Enter skips)",
                            44.0,
                        )
                        .secure()
                        .autofocus()
                        .on_edit(|st: &mut State| &mut st.onboarding.key)
                        .on_submit(|st: &mut State, _tx: &mut Tx| next(st)),
                    ))
                    .child(
                        text("Get one at opencode.ai/console/go (API tab). It's stored only in your config folder.")
                            .key("onb-key-help")
                            .font(body(13.0, 400.0))
                            .color(c(MUTED))
                            .w_full(),
                    );
                if o.key_saved {
                    let ok = if s.models.is_empty() {
                        "Key saved.".to_string()
                    } else {
                        format!("Key saved and working ({} models).", s.models.len())
                    };
                    content = content.child(
                        text(ok)
                            .key("onb-key-ok")
                            .font(body(13.0, 500.0))
                            .color(c(GREEN_OK)),
                    );
                }
            }
        }
        STEP_WOT => {
            content = content
                .child(field(
                    "Name (empty keeps the built-in \"default\")",
                    "name",
                    single_input_box(&o.name, "onb-name", "Wot name", "default", 44.0)
                        .autofocus()
                        .on_edit(|st: &mut State| &mut st.onboarding.name)
                        .on_submit(|st: &mut State, _tx: &mut Tx| next(st)),
                ))
                .child(field(
                    "Persona (AGENTS.md)",
                    "persona",
                    multiline_input_box(
                        &o.persona,
                        "onb-persona",
                        "Persona",
                        "Who is this wot?",
                        164.0,
                    )
                    .on_edit(|st: &mut State| &mut st.onboarding.persona),
                ));
        }
        STEP_PREFS => {
            let passive_opts = [("on", "On", o.passive), ("off", "Off", !o.passive)];
            content = content
                .child(
                    row()
                        .key("onb-model-row")
                        .w_full()
                        .gap(12.0)
                        .child(
                            col()
                                .key("onb-model-col")
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .child(onb_model_field(s)),
                        )
                        .child(
                            col()
                                .key("onb-effort-col")
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .child(onb_effort_field(s)),
                        ),
                )
                .child(field(
                    "Global prompt (applied to every wot)",
                    "global",
                    multiline_input_box(
                        &o.global,
                        "onb-global",
                        "Global prompt",
                        "e.g. Reply concisely. (optional)",
                        84.0,
                    )
                    .on_edit(|st: &mut State| &mut st.onboarding.global),
                ))
                .child(field(
                    "Learn in the background (skills, memories, tidy-ups)",
                    "passive",
                    segmented("onb-passive", &passive_opts, set_passive_seg),
                ));
        }
        _ => {
            let account_line = if let Some(prov) = &o.provider {
                format!("Provider: {}", provider_display_name(s, prov))
            } else if o.has_key {
                if s.models.is_empty() {
                    "Account: OpenCode Go · Signed in".to_string()
                } else {
                    format!(
                        "Account: OpenCode Go · Signed in ({} models)",
                        s.models.len()
                    )
                }
            } else {
                "Account: Not signed in yet (run `wot login` or Run setup again from Settings)"
                    .to_string()
            };
            let eff_label = match &o.effort {
                Some(e) => effort_wire_label(e),
                None => "Auto".to_string(),
            };
            let model_line = format!(
                "Default model: {} \u{b7} Effort: {}",
                super::model_label(s, active_provider_str(s), &effective_onb_model(s)),
                eff_label
            );
            content = content.child(
                col()
                    .key("onb-summary")
                    .w_full()
                    .px(16.0)
                    .py(12.0)
                    .gap(8.0)
                    .radius(12.0)
                    .fill(c(SURFACE))
                    .border(1.0, c(BORDER2))
                    .child(
                        text(account_line)
                            .key("onb-sum-key")
                            .font(body(14.0, 400.0))
                            .color(c(TEXT)),
                    )
                    .child(
                        text(format!("Quick chats open with @{}", o.chosen))
                            .key("onb-sum-wot")
                            .font(body(14.0, 400.0))
                            .color(c(TEXT)),
                    )
                    .child(
                        text(model_line)
                            .key("onb-sum-model")
                            .font(body(14.0, 400.0))
                            .color(c(TEXT)),
                    )
                    .child(
                        text(format!(
                            "Background learning: {}",
                            if o.passive { "on" } else { "off" }
                        ))
                        .key("onb-sum-passive")
                        .font(body(14.0, 400.0))
                        .color(c(TEXT)),
                    ),
            );
        }
    }

    if !o.status.is_empty() {
        content = content.child(
            text(o.status.clone())
                .key("onb-status")
                .font(body(13.0, 400.0))
                .color(c(if o.error { RED } else { TEXT2 }))
                .w_full(),
        );
    }
    if o.step == STEP_KEY && o.unverified_key.is_some() {
        content = content.child(
            row().key("onb-unverified-row").w_full().child(
                pill_button(
                    "onb-save-unverified".into(),
                    "Save anyway (unverified)".into(),
                    false,
                    |st: &mut State| save_unverified_key(st),
                )
                .focusable(true)
                .press_on_return()
                .focus_ring(1.5, 2.0, c(TEXT)),
            ),
        );
    }

    let last = o.step == STEP_DONE;
    let mut actions = row().key("onb-actions").w_full().gap(8.0).center_y();
    if o.step > 0 {
        actions = actions.child(
            pill_button("onb-back".into(), "Back".into(), false, |st: &mut State| {
                back(st)
            })
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 2.0, c(TEXT)),
        );
    }
    actions = actions.child(el().key("onb-actions-fill").grow(1.0));
    if !last {
        actions = actions.child(
            pill_button(
                "onb-skip".into(),
                "Skip setup".into(),
                false,
                |st: &mut State| skip(st),
            )
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 2.0, c(TEXT)),
        );
    }
    let next_label = if o.verifying_key {
        "Checking\u{2026}"
    } else if last {
        "Start chatting"
    } else {
        "Continue"
    };
    let next_btn = pill_button(
        "onb-next".into(),
        next_label.into(),
        true,
        |st: &mut State| next(st),
    )
    .focusable(true)
    .default_button()
    .press_on_return()
    .focus_ring(1.5, 2.0, c(TEXT));
    actions = actions.child(next_btn);

    let mut card = col()
        .key("onb-card")
        .w_full()
        .max_w(560.0)
        .gap(20.0)
        .child(dots(o.step));
    if let Some(bot) = preview_bot(s) {
        card = card.child(avatar(&bot, 56.0, 0, false));
    }
    card = card
        .child(
            col()
                .key("onb-head")
                .w_full()
                .gap(8.0)
                .child(
                    text(title)
                        .key("onb-title")
                        .font(body(26.0, 600.0))
                        .color(c(TEXT)),
                )
                .child(
                    text(lead.to_string())
                        .key("onb-lead")
                        .font(body(15.0, 400.0))
                        .color(c(TEXT2))
                        .w_full()
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .child(content)
        .child(actions);

    let mut root = col()
        .key("onboarding")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .focusable(true)
        .on_key_preview(onboarding_key);
    if (o.step == STEP_KEY && o.provider_tab == "installed") || o.step == STEP_PREFS {
        root = root.autofocus();
    }
    root.child(el().key("onb-drag").h(40.0).w_full().shrink().window_drag())
        .child(
            col()
                .key("onb-scroll")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_edge_fade(16.0)
                .child(
                    row()
                        .key("onb-center")
                        .w_full()
                        .justify_center()
                        .px(24.0)
                        .pt(20.0)
                        .pb(36.0)
                        .child(card),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wot-onb-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn rule_flag_wins_else_existing_setup_counts() {
        let none = serde_json::json!({});
        assert!(needs_onboarding(&none, false, false));
        assert!(!needs_onboarding(&none, true, false));
        assert!(!needs_onboarding(&none, false, true));
        assert!(!needs_onboarding(
            &serde_json::json!({"provider": "claude-code"}),
            false,
            false
        ));
        assert!(needs_onboarding(
            &serde_json::json!({"provider": "api"}),
            false,
            false
        ));
        assert!(!needs_onboarding(
            &serde_json::json!({"onboarded": true}),
            false,
            false
        ));
        // A wipe leaves the key/provider behind but re-arms the wizard.
        assert!(needs_onboarding(
            &serde_json::json!({"onboarded": false, "provider": "claude-code"}),
            true,
            true
        ));
    }

    #[test]
    fn key_and_settings_files_roundtrip_and_keep_other_data() {
        let d = tmp("files");
        assert!(!stored_key_exists(&d));
        save_key(&d, " sk-abcdefgh ").unwrap();
        assert!(stored_key_exists(&d));
        let v = read_json(&d.join("credentials.json")).unwrap();
        assert_eq!(v["providers"]["opencode-go"]["api_key"], "sk-abcdefgh");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.join("credentials.json"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        std::fs::write(d.join("settings.json"), r#"{"default_model":"m","x":1}"#).unwrap();
        patch_settings(
            &d,
            &[
                ("onboarded", true.into()),
                ("passive_learning", false.into()),
                ("default_model", Value::Null),
            ],
        )
        .unwrap();
        let v = read_json(&d.join("settings.json")).unwrap();
        assert_eq!(v["onboarded"], true);
        assert_eq!(v["passive_learning"], false);
        assert!(v.get("default_model").is_none(), "Null removes key");
        assert_eq!(v["x"], 1);

        // Corrupt JSON is never silently wiped.
        std::fs::write(d.join("settings.json"), "{corrupt").unwrap();
        assert!(patch_settings(&d, &[("onboarded", true.into())]).is_err());
        assert_eq!(
            std::fs::read_to_string(d.join("settings.json")).unwrap(),
            "{corrupt"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn wizard_walks_the_steps_and_validates() {
        let mut s = crate::demo_state();
        open(&mut s);
        assert!(s.onboarding.active);
        assert_eq!(s.onboarding.step, 0);
        // Enter on an empty key skips.
        next(&mut s);
        assert_eq!(s.onboarding.step, 1);
        // Bad name stays put with an error.
        s.onboarding.name = TextEdit::new("Bad Name");
        next(&mut s);
        assert_eq!(s.onboarding.step, 1);
        assert!(s.onboarding.error);
        // An existing wot name (not created in wizard and not default) is refused.
        let existing = s
            .bots
            .iter()
            .find(|b| b.id != "default" && !b.is_default)
            .unwrap()
            .id
            .clone();
        s.onboarding.name = TextEdit::new(existing);
        next(&mut s);
        assert!(s.onboarding.error && s.onboarding.step == 1);
        s.onboarding.name = TextEdit::new("scout");
        next(&mut s);
        assert_eq!(s.onboarding.step, 2);
        assert_eq!(s.onboarding.chosen, "scout");
        // Going back to step 1 and continuing again on the just-created wot succeeds.
        back(&mut s);
        assert_eq!(s.onboarding.step, 1);
        next(&mut s);
        assert_eq!(s.onboarding.step, 2);
        assert_eq!(s.onboarding.chosen, "scout");
        passive_set(&mut s, false);
        next(&mut s);
        assert_eq!(s.onboarding.step, STEP_DONE);
        back(&mut s);
        assert_eq!(s.onboarding.step, STEP_PREFS);
        next(&mut s);
        next(&mut s);
        assert!(!s.onboarding.active, "finishing closes the wizard");
        assert_eq!(s.draft_bot, "scout", "quick chats open with chosen wot");
        assert_eq!(s.selected_bot, "scout");
        assert_eq!(s.sel, Sel::Draft);
    }

    #[test]
    fn starter_heading_tracks_typed_name_until_manually_edited() {
        // Fresh-install case: default bot starts with the built-in starter.
        let mut s = crate::demo_state();
        s.bots = vec![crate::Bot {
            id: "default".into(),
            preview: String::new(),
            status: "idle".into(),
            is_default: true,
            look: crate::Look::derived("default"),
            agents_md: starter_for("default"),
            model_role_default: String::new(),
        }];
        open_at(&mut s, STEP_WOT);
        assert!(s.onboarding.persona.text.starts_with("# default\n\n"));
        s.onboarding.name = TextEdit::new("scout");
        sync_starter(&mut s);
        assert!(
            s.onboarding.persona.text.starts_with("# scout\n\n"),
            "heading tracks typed name: {}",
            s.onboarding.persona.text
        );
        // Manual edit stops syncing.
        s.onboarding.persona = TextEdit::new("# Custom\n\nMy rules.\n");
        sync_starter(&mut s);
        s.onboarding.name = TextEdit::new("atlas");
        sync_starter(&mut s);
        assert_eq!(s.onboarding.persona.text, "# Custom\n\nMy rules.\n");

        // Re-running setup over a custom default wot preserves it unless renamed, and restores on switch back.
        let mut s2 = crate::demo_state();
        open_at(&mut s2, STEP_WOT);
        let orig = s2.onboarding.persona.text.clone();
        assert!(orig.starts_with("# launch-bot\n"));
        s2.onboarding.name = TextEdit::new("scout");
        sync_starter(&mut s2);
        assert!(s2.onboarding.persona.text.starts_with("# scout\n\n"));
        s2.onboarding.name = TextEdit::new("launch-bot");
        sync_starter(&mut s2);
        assert_eq!(s2.onboarding.persona.text, orig);
    }

    #[test]
    fn installed_provider_selection_sets_provider_and_model() {
        let mut s = crate::demo_state();
        s.providers = vec![ProviderEntry {
            id: "claude-code".into(),
            name: "Claude Code".into(),
            kind: "agent".into(),
            installed: true,
            ready: true,
            status: "authenticated".into(),
            detail: "Claude Pro".into(),
            models: vec![ModelEntry {
                id: "sonnet".into(),
                display_name: Some("Sonnet 5.5".into()),
                efforts: vec!["low".into(), "high".into()],
                reasoning: true,
                has_metadata: true,
                provider: Some("claude-code".into()),
                ..Default::default()
            }],
            ..Default::default()
        }];
        open(&mut s);
        set_provider_tab(&mut s, "installed");
        assert_eq!(s.onboarding.selected_agent.as_deref(), Some("claude-code"));
        next(&mut s);
        assert_eq!(s.onboarding.step, STEP_WOT);
        assert_eq!(s.onboarding.provider.as_deref(), Some("claude-code"));
        assert_eq!(s.onboarding.model, "sonnet");
    }

    #[test]
    fn bad_key_shape_is_rejected_and_skip_closes() {
        let mut s = crate::demo_state();
        open(&mut s);
        s.onboarding.key = TextEdit::new("short");
        next(&mut s);
        assert_eq!(s.onboarding.step, 0);
        assert!(s.onboarding.error);
        skip(&mut s);
        assert!(!s.onboarding.active);
    }

    #[test]
    fn live_offline_wot_step_surfaces_daemon_error() {
        let mut s = crate::demo_state();
        s.demo = false;
        s.connected = false;
        open_at(&mut s, STEP_WOT);
        s.onboarding.name = TextEdit::new("scout");
        next(&mut s);
        assert_eq!(s.onboarding.step, STEP_WOT);
        assert!(s.onboarding.error);
        assert!(s.onboarding.status.contains("wotd"));
    }

    #[test]
    fn api_key_check_reply_advances_or_preserves_draft_on_error() {
        let mut s = crate::demo_state();
        s.demo = false;
        s.connected = true;
        open(&mut s);
        s.onboarding.key = TextEdit::new("sk-wrong-1234");
        s.onboarding.verifying_key = true;
        s.pending.insert(
            "r1".into(),
            ("check_api_key".into(), "sk-wrong-1234".into()),
        );
        // 401 keeps key draft and shows error.
        assert!(handle_api_key_check(
            &mut s,
            &serde_json::json!({
                "type": "api_key_check",
                "req_id": "r1",
                "ok": false,
                "status": "invalid",
                "message": "OpenCode rejected this key (401)."
            })
        ));
        assert!(!s.onboarding.verifying_key);
        assert_eq!(s.onboarding.step, STEP_KEY);
        assert!(s.onboarding.error);
        assert_eq!(s.onboarding.key.text, "sk-wrong-1234");
        assert!(s.onboarding.unverified_key.is_none());

        // Network failure offers unverified save fallback.
        s.onboarding.verifying_key = true;
        s.pending.insert(
            "r2".into(),
            ("check_api_key".into(), "sk-offline-1234".into()),
        );
        assert!(handle_api_key_check(
            &mut s,
            &serde_json::json!({
                "type": "api_key_check",
                "req_id": "r2",
                "ok": false,
                "status": "network",
                "message": "Timed out"
            })
        ));
        assert_eq!(
            s.onboarding.unverified_key.as_deref(),
            Some("sk-offline-1234")
        );
    }

    #[test]
    fn wipe_ack_reopens_the_wizard() {
        let mut s = crate::demo_state();
        assert!(!s.onboarding.active);
        crate::reset_after_wipe(&mut s);
        assert!(s.onboarding.active && s.onboarding.step == 0);
    }

    fn runtime_at(s: crate::State, w: f32, h: f32) -> rune::Runtime<crate::State> {
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (w, h),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        r
    }

    fn focus_and_enter(r: &mut rune::Runtime<crate::State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} field"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..2 {
            r.frame(1.0 / 60.0);
        }
        r.key(rune::KeyEvent {
            key: Key::Enter,
            mods: rune::Mods::default(),
        });
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn enter_on_key_and_name_fields_advances_like_continue() {
        let mut s = crate::demo_state();
        open(&mut s);
        let mut r = runtime_at(s, 1280.0, 800.0);
        assert_eq!(r.state.onboarding.step, 0);
        // Empty key + Enter skips to the wot step.
        focus_and_enter(&mut r, "onb-key");
        assert_eq!(r.state.onboarding.step, 1, "empty key Enter advances");

        // Invalid name + Enter stays on the wot step with an error.
        r.update(|s, _| {
            s.onboarding.name = TextEdit::new("Bad Name");
        });
        r.frame(1.0 / 60.0);
        for _ in 0..2 {
            r.frame(1.0 / 60.0);
        }
        focus_and_enter(&mut r, "onb-name");
        assert_eq!(r.state.onboarding.step, 1);
        assert!(r.state.onboarding.error);
        assert!(r.state.onboarding.status.contains("Name"));

        // Valid name + Enter continues.
        r.update(|s, _| {
            s.onboarding.name = TextEdit::new("scout");
        });
        r.frame(1.0 / 60.0);
        for _ in 0..2 {
            r.frame(1.0 / 60.0);
        }
        focus_and_enter(&mut r, "onb-name");
        assert_eq!(r.state.onboarding.step, 2, "name Enter continues");
        assert_eq!(r.state.onboarding.chosen, "scout");
    }

    #[test]
    fn enter_on_valid_key_saves_and_advances() {
        let mut s = crate::demo_state();
        open(&mut s);
        s.onboarding.key = TextEdit::new("sk-testkey123");
        let mut r = runtime_at(s, 1280.0, 800.0);
        focus_and_enter(&mut r, "onb-key");
        assert_eq!(r.state.onboarding.step, 1);
        assert!(r.state.onboarding.key_saved);
        assert!(r.state.onboarding.has_key);
        assert!(r.state.onboarding.key.text.is_empty());
        assert!(!r.state.onboarding.error);
    }

    #[test]
    fn final_step_has_back_and_settings_copy() {
        let mut s = crate::demo_state();
        open(&mut s);
        s.onboarding.step = STEP_DONE;
        s.onboarding.has_key = false;
        s.onboarding.chosen = "scout".into();
        let mut r = runtime_at(s, 1280.0, 800.0);
        assert!(r.find("onb-back").is_some(), "Back shown on final step");
        assert!(r.find("onb-next").is_some(), "primary action shown");
        let next = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("onb-next") && !e.exiting)
            .expect("next button");
        assert_eq!(next.label.as_deref(), Some("Start chatting"));
        let summary = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("onb-sum-key") && !e.exiting)
            .expect("summary key line");
        let line = summary.text.unwrap_or_default();
        assert!(
            line.contains("Run setup again from Settings"),
            "final copy points at Settings setup entry: {line:?}"
        );
        assert!(
            !line.contains("add a key in Settings"),
            "outdated copy gone: {line:?}"
        );
        // Back returns to prefs while Start chatting stays the primary action.
        let (x, y) = r.find("onb-back").expect("back");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.onboarding.step, STEP_PREFS);
        assert!(r.find("onb-back").is_some());
        assert!(r.find("onb-next").is_some());
    }

    #[test]
    fn escape_from_a_focused_later_step_goes_back_and_step_zero_stays() {
        let mut s = crate::demo_state();
        open_at(&mut s, 1);
        let mut r = runtime_at(s, 1280.0, 800.0);
        let (x, y) = r.find("onb-name").expect("name field");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..2 {
            r.frame(1.0 / 60.0);
        }
        r.key(rune::KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.onboarding.step, 0, "Esc goes back");
        r.key(rune::KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.onboarding.step, 0, "Esc on step 0 stays put");
        assert!(r.state.onboarding.active, "wizard stays open");
    }

    #[test]
    fn every_step_fits_minimum_window_and_escape_closes_dropdown_first() {
        for step in 0..STEPS {
            let mut s = crate::demo_state();
            open_at(&mut s, step);
            let r = runtime_at(s, 900.0, 600.0);
            let next_btn = r
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("onb-next") && !e.exiting)
                .expect("onb-next mounted");
            assert!(
                next_btn.rect[1] + next_btn.rect[3] <= 600.0 + 0.5,
                "step {step} actions fit 900x600: {:?}",
                next_btn.rect
            );
        }

        let mut s = crate::demo_state();
        open_at(&mut s, STEP_PREFS);
        let mut r = runtime_at(s, 1280.0, 800.0);
        let (x, y) = r.find("onb-model").expect("model dropdown");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.state.expanded.contains(ONB_MODEL_MENU_OPEN));
        r.key(rune::KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert!(
            !r.state.expanded.contains(ONB_MODEL_MENU_OPEN),
            "Esc closes open dropdown first"
        );
        assert_eq!(
            r.state.onboarding.step, STEP_PREFS,
            "Esc on open dropdown stays on prefs step"
        );
    }

    #[test]
    fn switching_back_from_installed_to_api_clears_provider_and_cli_model() {
        let mut s = crate::demo_state();
        s.providers = vec![ProviderEntry {
            id: "claude-code".into(),
            name: "Claude Code".into(),
            kind: "agent".into(),
            installed: true,
            ready: true,
            status: "authenticated".into(),
            models: vec![ModelEntry {
                id: "sonnet".into(),
                provider: Some("claude-code".into()),
                ..Default::default()
            }],
            ..Default::default()
        }];
        open(&mut s);
        set_provider_tab(&mut s, "installed");
        next(&mut s);
        assert_eq!(s.onboarding.provider.as_deref(), Some("claude-code"));
        assert_eq!(s.onboarding.model, "sonnet");

        back(&mut s);
        set_provider_tab(&mut s, "api");
        next(&mut s);
        assert_eq!(s.onboarding.provider, None);
        assert!(
            s.onboarding.model.is_empty(),
            "CLI model cleared when switching back to API: {:?}",
            s.onboarding.model
        );
    }

    #[test]
    fn enter_on_done_finishes_and_multiline_persona_inserts_newline() {
        let mut s = crate::demo_state();
        open_at(&mut s, STEP_WOT);
        let mut r = runtime_at(s, 1280.0, 800.0);
        let before = r.state.onboarding.persona.text.clone();
        let (x, y) = r.find("onb-persona").expect("persona field");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..2 {
            r.frame(1.0 / 60.0);
        }
        r.key(rune::KeyEvent {
            key: Key::Enter,
            mods: rune::Mods::default(),
        });
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(
            r.state.onboarding.step, STEP_WOT,
            "Enter stays in multiline persona"
        );
        assert_eq!(
            r.state.onboarding.persona.text.matches('\n').count(),
            before.matches('\n').count() + 1,
            "Enter inserts newline in persona"
        );

        let mut s2 = crate::demo_state();
        open_at(&mut s2, STEP_DONE);
        s2.onboarding.chosen = "scout".into();
        let mut r2 = runtime_at(s2, 1280.0, 800.0);
        r2.key(rune::KeyEvent {
            key: Key::Enter,
            mods: rune::Mods::default(),
        });
        for _ in 0..4 {
            r2.frame(1.0 / 60.0);
        }
        assert!(
            !r2.state.onboarding.active,
            "Enter on final step starts chatting"
        );
        assert_eq!(r2.state.draft_bot, "scout");
    }

    #[test]
    fn view_builds_for_every_step() {
        let mut s = crate::demo_state();
        open(&mut s);
        for step in 0..STEPS {
            s.onboarding.step = step;
            let _ = view(&s);
        }
    }
}
