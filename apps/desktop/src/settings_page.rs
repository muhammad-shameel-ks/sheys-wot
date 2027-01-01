//! Settings page: edits `<config_dir>/settings.json` — the same file the
//! daemon and the `wot` CLI read, so writing it *is* the integration (there
//! are no ops for guard/compaction/passive settings).
//!
//! Loading keeps the whole JSON document in [`SettingsState::doc`]; saving
//! patches the known keys into it ([`apply_to_doc`]) and writes it back
//! atomically (tmp + rename, mirroring `SettingsStore::save`). Unknown keys —
//! including `default_bot` and `global_prompt`, which other surfaces own —
//! are preserved untouched. Unset/`None` options delete their key, mirroring
//! the `skip_serializing_if = "Option::is_none"` attributes in
//! `crates/core/src/settings.rs`.

use crate::*;
use rune::SurfaceFit;
use rune::tok::motion;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::OnceLock;

// ---------------------------------------------------------------- plain fields

/// Plain, UI-free snapshot of every settings field this page edits.
/// Strings are the raw text-field contents (trimmed/emptied at save time);
/// `None` options mean "unset" and delete the key on save. Enum-ish options
/// store their wire values: effort `none|minimal|low|medium|high|xhigh|max`
/// (core `Effort` serde is lowercase; `None` = auto, distinct from the
/// explicit `none`), approval mode `ask|auto|yolo` (`None` = ask),
/// compaction method `auto|summary|snap` (`None` = auto). Boolean toggles
/// that default to on use `None` = on, `Some(false)` = off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SettingsFields {
    pub default_model: String,
    /// `None` = the API flow (OpenCode Go / compatible endpoint).
    pub provider: Option<String>,
    pub claude_code_model: String,
    pub opencode_model: String,
    pub omp_model: String,
    /// Installed agents the user turned off (`agents.<id>.enabled = false`).
    pub agents_off: BTreeSet<String>,
    pub default_effort: Option<String>,
    pub default_mode: Option<String>,
    pub passive_learning: Option<bool>,
    // guard
    pub guard_stuck: Option<bool>,
    pub guard_max_run_tokens: Option<u64>,
    // compaction
    pub compaction_enabled: Option<bool>,
    pub compaction_method: Option<String>,
    pub compaction_window: Option<u64>,
    pub compaction_summary_model: String,
    pub compaction_precompact: Option<bool>,
    pub compaction_snap_scale: Option<u64>,
    pub compaction_vision: Option<bool>,
    // embeddings
    pub embeddings_url: String,
    pub embeddings_model: String,
    pub embeddings_api_key_env: String,
    // web search (`None` provider = auto free chain)
    pub web_search_provider: Option<String>,
    pub web_search_secret: String,
    pub web_search_searxng_endpoint: String,
}

/// Fill the plain fields from a parsed `settings.json` value. Missing or
/// mistyped keys yield the unset/default fill; unrecognised enum strings
/// (effort/mode/method/scale) fall back to unset rather than round-tripping
/// a value this build cannot display.
pub(crate) fn fields_from_doc(doc: &Value) -> SettingsFields {
    let txt = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_string();
    let boolean = |v: Option<&Value>| v.and_then(Value::as_bool);
    let whole = |v: Option<&Value>| v.and_then(Value::as_u64);
    let nested = |key: &str| doc.get(key);
    let sub = |key: &str, field: &str| nested(key).and_then(|o| o.get(field));

    let snap_scale = whole(sub("compaction", "snap_scale")).filter(|n| *n == 1 || *n == 2);
    SettingsFields {
        default_model: txt(doc.get("default_model")),
        provider: doc.get("provider").and_then(Value::as_str).and_then(|s| {
            match s.trim().to_ascii_lowercase().as_str() {
                "claude-code" | "claude" | "claude-code-cli" => Some("claude-code".to_string()),
                "opencode" | "opencode-cli" => Some("opencode".to_string()),
                "omp" | "oh-my-pi" | "oh-my-pi-cli" => Some("omp".to_string()),
                _ => None,
            }
        }),
        claude_code_model: txt(doc.get("claude_code_model")),
        opencode_model: txt(doc.get("opencode_model")),
        omp_model: txt(doc.get("omp_model")),
        agents_off: doc
            .get("agents")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(_, a)| a.get("enabled").and_then(Value::as_bool) == Some(false))
            .map(|(id, _)| id.clone())
            .collect(),
        default_effort: doc
            .get("default_effort")
            .and_then(Value::as_str)
            .filter(|s| {
                matches!(
                    *s,
                    "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
                )
            })
            .map(str::to_string),
        default_mode: doc
            .get("default_mode")
            .and_then(Value::as_str)
            .filter(|s| matches!(*s, "ask" | "auto" | "yolo"))
            .map(str::to_string),
        passive_learning: boolean(doc.get("passive_learning")),
        guard_stuck: boolean(sub("guard", "stuck")),
        guard_max_run_tokens: whole(sub("guard", "max_run_tokens")),
        compaction_enabled: boolean(sub("compaction", "enabled")),
        compaction_method: sub("compaction", "method")
            .and_then(Value::as_str)
            .filter(|s| matches!(*s, "auto" | "summary" | "snap"))
            .map(str::to_string),
        compaction_window: whole(sub("compaction", "window")),
        compaction_summary_model: txt(sub("compaction", "summary_model")),
        compaction_precompact: boolean(sub("compaction", "precompact")),
        compaction_snap_scale: snap_scale,
        compaction_vision: boolean(sub("compaction", "vision")),
        embeddings_url: txt(sub("embeddings", "url")),
        embeddings_model: txt(sub("embeddings", "model")),
        embeddings_api_key_env: txt(sub("embeddings", "api_key_env")),
        web_search_provider: sub("web_search", "provider")
            .and_then(Value::as_str)
            .filter(|s| {
                matches!(
                    *s,
                    "auto"
                        | "parallel"
                        | "exa"
                        | "keenable"
                        | "hackernews"
                        | "tavily"
                        | "brave"
                        | "searxng"
                        | "off"
                )
            })
            .and_then(|s| (s != "auto").then(|| s.to_string())),
        web_search_secret: txt(sub("web_search", "secret")),
        web_search_searxng_endpoint: txt(sub("web_search", "searxng_endpoint")),
    }
}

// ---------------------------------------------------------------- doc patching

fn put_str(map: &mut Map<String, Value>, key: &str, val: &str) {
    let t = val.trim();
    if t.is_empty() {
        map.remove(key);
    } else {
        map.insert(key.to_string(), Value::String(t.to_string()));
    }
}

fn put_opt_str(map: &mut Map<String, Value>, key: &str, val: &Option<String>) {
    match val {
        Some(s) => put_str(map, key, s),
        None => {
            map.remove(key);
        }
    }
}

fn put_opt_bool(map: &mut Map<String, Value>, key: &str, val: Option<bool>) {
    match val {
        Some(b) => {
            map.insert(key.to_string(), Value::Bool(b));
        }
        None => {
            map.remove(key);
        }
    }
}

fn put_opt_u64(map: &mut Map<String, Value>, key: &str, val: Option<u64>) {
    match val {
        Some(n) => {
            map.insert(key.to_string(), Value::Number(n.into()));
        }
        None => {
            map.remove(key);
        }
    }
}

/// Patch a nested settings object in place, preserving unknown keys inside
/// it. If nothing remains, the whole key is removed (as `skip_serializing_if`
/// on the parent `Option` would).
fn with_child(
    map: &mut Map<String, Value>,
    key: &str,
    f: &SettingsFields,
    patch: fn(&mut Map<String, Value>, &SettingsFields),
) {
    let mut child = match map.get(key) {
        Some(Value::Object(o)) => o.clone(),
        _ => Map::new(),
    };
    patch(&mut child, f);
    if child.is_empty() {
        map.remove(key);
    } else {
        map.insert(key.to_string(), Value::Object(child));
    }
}

fn patch_guard(map: &mut Map<String, Value>, f: &SettingsFields) {
    put_opt_bool(map, "stuck", f.guard_stuck);
    put_opt_u64(map, "max_run_tokens", f.guard_max_run_tokens);
}

fn patch_compaction(map: &mut Map<String, Value>, f: &SettingsFields) {
    put_opt_bool(map, "enabled", f.compaction_enabled);
    put_opt_str(map, "method", &f.compaction_method);
    put_opt_u64(map, "window", f.compaction_window);
    put_str(map, "summary_model", &f.compaction_summary_model);
    put_opt_bool(map, "precompact", f.compaction_precompact);
    put_opt_u64(map, "snap_scale", f.compaction_snap_scale);
    put_opt_bool(map, "vision", f.compaction_vision);
}

fn patch_web_search(map: &mut Map<String, Value>, f: &SettingsFields) {
    put_opt_str(map, "provider", &f.web_search_provider);
    put_str(map, "secret", &f.web_search_secret);
    put_str(map, "searxng_endpoint", &f.web_search_searxng_endpoint);
}

fn patch_embeddings(map: &mut Map<String, Value>, f: &SettingsFields) {
    put_str(map, "url", &f.embeddings_url);
    put_str(map, "model", &f.embeddings_model);
    put_str(map, "api_key_env", &f.embeddings_api_key_env);
}

/// Only `enabled` is ours; a custom `path` (set with `wot provider --path`)
/// stays.
fn patch_agents(map: &mut Map<String, Value>, off: &BTreeSet<String>) {
    let mut agents = match map.remove("agents") {
        Some(Value::Object(o)) => o,
        _ => Map::new(),
    };
    for agent in agents.values_mut().filter_map(Value::as_object_mut) {
        agent.remove("enabled");
    }
    for id in off {
        let agent = agents
            .entry(id.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(agent) = agent.as_object_mut() {
            agent.insert("enabled".to_string(), Value::Bool(false));
        }
    }
    agents.retain(|_, a| a.as_object().is_none_or(|a| !a.is_empty()));
    if !agents.is_empty() {
        map.insert("agents".to_string(), Value::Object(agents));
    }
}

/// Patch the known settings keys from `f` into a clone of `doc` (a
/// non-object `doc` starts from `{}`). Unknown keys are preserved;
/// `default_bot` and `global_prompt` are never touched — the daemon and the
/// global-prompt editor own those.
pub(crate) fn apply_to_doc(doc: &Value, f: &SettingsFields) -> Value {
    let mut out = match doc {
        Value::Object(_) => doc.clone(),
        _ => Value::Object(Map::new()),
    };
    let map = out.as_object_mut().expect("object just ensured");
    put_str(map, "default_model", &f.default_model);
    put_opt_str(map, "provider", &f.provider);
    put_str(map, "claude_code_model", &f.claude_code_model);
    put_str(map, "opencode_model", &f.opencode_model);
    put_str(map, "omp_model", &f.omp_model);
    patch_agents(map, &f.agents_off);
    put_opt_str(map, "default_effort", &f.default_effort);
    put_opt_str(map, "default_mode", &f.default_mode);
    put_opt_bool(map, "passive_learning", f.passive_learning);
    with_child(map, "guard", f, patch_guard);
    with_child(map, "compaction", f, patch_compaction);
    with_child(map, "embeddings", f, patch_embeddings);
    with_child(map, "web_search", f, patch_web_search);
    out
}

// ---------------------------------------------------------------- paths

/// Where `settings.json` lives (same rules as `core::paths::config_dir`).
pub(crate) fn config_dir() -> PathBuf {
    crate::ipc::config_dir()
}

fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

// ---------------------------------------------------------------- page state

pub struct SettingsState {
    /// The loaded `settings.json` document (object). Unknown keys ride along
    /// here so a save never drops them.
    pub doc: Value,
    pub default_model: TextEdit,
    pub provider: Option<String>,
    pub claude_code_model: TextEdit,
    pub opencode_model: TextEdit,
    pub omp_model: TextEdit,
    pub agents_off: BTreeSet<String>,
    /// Search box inside the open agent-model dropdown.
    pub cli_model_query: TextEdit,
    pub default_effort: Option<String>,
    pub default_mode: Option<String>,
    pub passive_learning: Option<bool>,
    pub guard_stuck: Option<bool>,
    pub guard_max_run_tokens: TextEdit,
    pub compaction_enabled: Option<bool>,
    pub compaction_method: Option<String>,
    pub compaction_window: TextEdit,
    pub compaction_summary_model: TextEdit,
    pub compaction_precompact: Option<bool>,
    pub compaction_snap_scale: Option<u64>,
    pub compaction_vision: Option<bool>,
    pub embeddings_url: TextEdit,
    pub embeddings_model: TextEdit,
    pub embeddings_api_key_env: TextEdit,
    pub web_search_provider: Option<String>,
    pub web_search_secret: TextEdit,
    pub web_search_searxng_endpoint: TextEdit,
    /// Dedicated max-run-tokens text (S23): the committed mirror of
    /// `guard_max_run_tokens.text`, synced on load, blur, revert and save.
    /// While the field is being typed in, the `TextEdit` is the live source
    /// and this holds the last committed (comma-grouped) text; the pure
    /// [`parse_tokens`] strips commas, so either form parses identically.
    pub max_run_tokens_text: String,
    /// True after a blur or a save attempt left the tokens field invalid;
    /// drives the red helper text and error border until the next valid blur.
    pub tokens_error: bool,
    /// Bumped on every invalid blur/save so the field remounts (new key)
    /// and its shake sequence replays; only on invalid submit/edit-exit.
    pub tokens_shake: u64,
    /// True only inside the synchronous save handler (set, save, cleared),
    /// so the footer can show the Saving… state if a frame lands mid-save.
    pub saving: bool,
    pub status: String,
    /// Render `status` red (load/save/validation errors) instead of muted.
    pub status_error: bool,
    /// Show the "Saved" pill until the next open or segmented change.
    pub saved_flash: bool,
    /// Danger zone: the inline wipe confirm panel is expanded.
    pub wipe_open: bool,
    /// Danger zone: the typed confirmation (must equal `DELETE` exactly).
    pub wipe_text: TextEdit,
    /// Danger zone: a wipe op is in flight; confirm shows progress and
    /// ignores further presses until the ack (or an error) lands.
    pub wipe_busy: bool,
    /// Wots section: the wot whose delete confirm panel is open.
    pub wot_delete: Option<String>,
    /// Wots section: the typed confirmation (must equal the wot's name).
    pub wot_delete_text: TextEdit,
    /// Wots section: a `delete_bot` op is in flight.
    pub wot_delete_busy: bool,
    /// Wots section: the daemon's refusal (busy wot, ...), shown inline.
    pub wot_delete_error: String,
    /// Wots page: the wot picked in the roster (falls back to the default).
    pub wots_sel: Option<String>,
    /// Wots page: persona editor for `persona_for`, loaded from `persona_base`.
    pub persona_draft: TextEdit,
    pub persona_base: String,
    pub persona_for: String,
    /// Wots page: display-name field for `persona_for`.
    pub name_draft: TextEdit,
    pub name_error: String,
    /// Unsaved persona drafts of other wots: id -> (base, draft text).
    pub persona_stash: std::collections::HashMap<String, (String, String)>,
    /// An `update_bot` is in flight.
    pub persona_busy: bool,
    pub persona_status: String,
    pub persona_error: bool,
    /// Model-options cache (F10): computed once per (models
    /// generation, current-model text) by `ensure_model_options` in
    /// poll, instead of the O(n²) dedup+clone per view. The gen
    /// counter bumps on every recompute (tests assert steady polls
    /// are cache hits).
    pub model_opts_cache: Vec<String>,
    pub model_opts_key_gen: u64,
    pub model_opts_key_current: String,
    pub model_opts_valid: bool,
    pub model_opts_cache_gen: u64,
    /// Last selected non-page settings section, so the page back arrow
    /// returns there (defaults to General).
    pub last_section: String,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            doc: Value::Object(Map::new()),
            default_model: TextEdit::new(""),
            provider: None,
            claude_code_model: TextEdit::new(""),
            opencode_model: TextEdit::new(""),
            omp_model: TextEdit::new(""),
            agents_off: BTreeSet::new(),
            cli_model_query: TextEdit::new(""),
            default_effort: None,
            default_mode: None,
            passive_learning: None,
            guard_stuck: None,
            guard_max_run_tokens: TextEdit::new(""),
            compaction_enabled: None,
            compaction_method: None,
            compaction_window: TextEdit::new(""),
            compaction_summary_model: TextEdit::new(""),
            compaction_precompact: None,
            compaction_snap_scale: None,
            compaction_vision: None,
            embeddings_url: TextEdit::new(""),
            embeddings_model: TextEdit::new(""),
            embeddings_api_key_env: TextEdit::new(""),
            web_search_provider: None,
            web_search_secret: TextEdit::new(""),
            web_search_searxng_endpoint: TextEdit::new(""),
            max_run_tokens_text: String::new(),
            tokens_error: false,
            tokens_shake: 0,
            saving: false,
            status: String::new(),
            status_error: false,
            saved_flash: false,
            wipe_open: false,
            wipe_text: TextEdit::new(""),
            wipe_busy: false,
            wot_delete: None,
            wot_delete_text: TextEdit::new(""),
            wot_delete_busy: false,
            wot_delete_error: String::new(),
            wots_sel: None,
            persona_draft: TextEdit::new(""),
            persona_base: String::new(),
            persona_for: String::new(),
            name_draft: TextEdit::new(""),
            name_error: String::new(),
            persona_stash: std::collections::HashMap::new(),
            persona_busy: false,
            persona_status: String::new(),
            persona_error: false,
            model_opts_cache: Vec::new(),
            model_opts_key_gen: 0,
            model_opts_key_current: String::new(),
            model_opts_valid: false,
            model_opts_cache_gen: 0,
            last_section: "General".to_string(),
        }
    }
}

fn fill_settings(st: &mut SettingsState, f: &SettingsFields) {
    st.default_model.text = f.default_model.clone();
    st.provider = f.provider.clone();
    st.claude_code_model.text = f.claude_code_model.clone();
    st.opencode_model.text = f.opencode_model.clone();
    st.omp_model.text = f.omp_model.clone();
    st.agents_off = f.agents_off.clone();
    st.default_effort = f.default_effort.clone();
    st.default_mode = f.default_mode.clone();
    st.passive_learning = f.passive_learning;
    st.guard_stuck = f.guard_stuck;
    st.guard_max_run_tokens.text = format_opt_tokens(f.guard_max_run_tokens);
    st.max_run_tokens_text = st.guard_max_run_tokens.text.clone();
    st.tokens_error = false;
    st.saving = false;
    st.compaction_enabled = f.compaction_enabled;
    st.compaction_method = f.compaction_method.clone();
    st.compaction_window.text = f
        .compaction_window
        .map(|n| n.to_string())
        .unwrap_or_default();
    st.compaction_summary_model.text = f.compaction_summary_model.clone();
    st.compaction_precompact = f.compaction_precompact;
    st.compaction_snap_scale = f.compaction_snap_scale;
    st.compaction_vision = f.compaction_vision;
    st.embeddings_url.text = f.embeddings_url.clone();
    st.embeddings_model.text = f.embeddings_model.clone();
    st.embeddings_api_key_env.text = f.embeddings_api_key_env.clone();
    st.web_search_provider = f.web_search_provider.clone();
    st.web_search_secret.text = f.web_search_secret.clone();
    st.web_search_searxng_endpoint.text = f.web_search_searxng_endpoint.clone();
}

/// Parse the dedicated max-run-tokens text (S23): commas and whitespace
/// are grouping noise (`120,000` == `120000`); empty means no cap. Pure so
/// the blur formatting, the save validation and the tests share one rule.
pub(crate) fn parse_tokens(text: &str) -> Result<Option<u64>, String> {
    parse_opt_u64(
        &text
            .chars()
            .filter(|c| *c != ',' && !c.is_whitespace())
            .collect::<String>(),
        "Max run tokens",
    )
}

/// Comma-group a token count for display (`120000` -> `120,000`).
pub(crate) fn format_tokens(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn format_opt_tokens(n: Option<u64>) -> String {
    n.map(format_tokens).unwrap_or_default()
}

fn parse_opt_u64(text: &str, name: &str) -> Result<Option<u64>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    t.parse::<u64>()
        .map(Some)
        .map_err(|_| format!("{name} must be a whole number, or empty"))
}

fn fields_from_state(s: &State) -> Result<SettingsFields, String> {
    let st = &s.settings;
    Ok(SettingsFields {
        default_model: st.default_model.text.clone(),
        provider: st.provider.clone(),
        claude_code_model: st.claude_code_model.text.clone(),
        opencode_model: st.opencode_model.text.clone(),
        omp_model: st.omp_model.text.clone(),
        agents_off: st.agents_off.clone(),
        default_effort: st.default_effort.clone(),
        default_mode: st.default_mode.clone(),
        passive_learning: st.passive_learning,
        guard_stuck: st.guard_stuck,
        guard_max_run_tokens: parse_tokens(&st.guard_max_run_tokens.text)?,
        compaction_enabled: st.compaction_enabled,
        compaction_method: st.compaction_method.clone(),
        compaction_window: parse_opt_u64(&st.compaction_window.text, "Context window")?,
        compaction_summary_model: st.compaction_summary_model.text.clone(),
        compaction_precompact: st.compaction_precompact,
        compaction_snap_scale: st.compaction_snap_scale,
        compaction_vision: st.compaction_vision,
        embeddings_url: st.embeddings_url.text.clone(),
        embeddings_model: st.embeddings_model.text.clone(),
        embeddings_api_key_env: st.embeddings_api_key_env.text.clone(),
        web_search_provider: st.web_search_provider.clone(),
        web_search_secret: st.web_search_secret.text.clone(),
        web_search_searxng_endpoint: st.web_search_searxng_endpoint.text.clone(),
    })
}

/// Sanitize the just-loaded saved effort (and any armed one-shot picker
/// effort, against the model it belongs to) for the effective default
/// model: a level the model doesn't offer resets to Auto (`None`).
fn sanitize_saved_defaults(s: &mut State) {
    let all = all_model_entries(s);
    let def_provider = effective_default_provider(s);
    let model = effective_default_model(s);
    let prev = s.settings.default_effort.take();
    s.settings.default_effort =
        effort_after_model_change_for(Some(&def_provider), &model, &all, prev);
    let draft_model = picker_chosen_model(s);
    let draft_prov = active_provider(s);
    let prev_draft = s.draft_effort.take();
    s.draft_effort = if prev_draft.as_deref() == Some("auto") {
        Some("auto".to_string())
    } else {
        effort_after_model_change_for(Some(&draft_prov), &draft_model, &all, prev_draft)
    };
}

/// Reload the saved defaults from a parsed `settings.json` document into
/// the form fields, then sanitize the effort for the effective model.
/// Split from [`reload_saved_defaults`] so tests can drive the reload
/// (the same code `open_panel` runs before the picker) without touching
/// the real settings file.
pub(crate) fn reload_saved_defaults_from_doc(s: &mut State, v: &Value) {
    let f = fields_from_doc(v);
    s.settings.doc = v.clone();
    fill_settings(&mut s.settings, &f);
    s.settings.status.clear();
    s.settings.status_error = false;
    sanitize_saved_defaults(s);
}

/// Reload the saved defaults from `settings.json` into the form fields
/// and sanitize the effort. Used by [`on_open`] and by the `/models`
/// picker (`open_panel`, before it asks for models) so a chat opened
/// before Settings ever was still sees the saved model/effort. A missing
/// file means the built-in defaults. A broken file keeps `doc = {}` in
/// memory and reports the error — the file itself is only replaced when
/// the user presses Save.
pub(crate) fn reload_saved_defaults(s: &mut State) {
    if (cfg!(test) || rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some())
        && std::env::var_os("WOT_CONFIG_DIR").is_none()
    {
        sanitize_saved_defaults(s);
        return;
    }
    let load_defaults = |s: &mut State, status: String, error: bool| {
        s.settings.doc = Value::Object(Map::new());
        fill_settings(&mut s.settings, &SettingsFields::default());
        s.settings.status = status;
        s.settings.status_error = error;
    };
    match std::fs::read_to_string(settings_path()) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(v) if v.is_object() => reload_saved_defaults_from_doc(s, &v),
            Ok(_) => load_defaults(
                s,
                "settings.json isn't a JSON object — it's left untouched until you press Save."
                    .to_string(),
                true,
            ),
            Err(e) => load_defaults(
                s,
                format!(
                    "Couldn't parse settings.json ({e}). It's left untouched until you press Save."
                ),
                true,
            ),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            load_defaults(s, String::new(), false)
        }
        Err(e) => load_defaults(s, format!("Couldn't read settings.json: {e}"), true),
    }
    sanitize_saved_defaults(s);
}

/// Open the Settings modal over Chat (the chat stays mounted underneath
/// instead of being replaced).
pub(crate) fn open(s: &mut State) {
    if s.shell.page {
        // From a page: Settings itself, not that page inside the modal.
        s.shell.page = false;
        back_to_settings(s);
    }
    s.settings_open = true;
}

/// Open a specific destination: as a page inside the shell when it has its
/// own rail item there, else in the Settings modal. With the modal already
/// open it stays the modal and only swaps its pane.
pub(crate) fn open_at(s: &mut State, dest: RailDest) {
    s.shell.page = crate::shell::has_page(dest) && (s.shell.page || !s.settings_open);
    select_dest(s, dest);
    s.settings_open = true;
}

/// Toggle the Settings modal (sidebar gear): open when closed, close when
/// already open.
pub(crate) fn toggle(s: &mut State) {
    if s.settings_open && !s.shell.page {
        close(s);
    } else {
        open(s);
    }
}

/// Close any open Settings dropdown/popover. Returns true when one was
/// open (the modal's Escape preview consumes the key then).
fn close_dropdowns(s: &mut State) -> bool {
    let mut closed = false;
    for key in [
        MODEL_MENU_OPEN,
        WOT_MENU_OPEN,
        EFFORT_MENU_OPEN,
        WEB_SEARCH_MENU_OPEN,
        CLI_MODEL_MENU_OPEN,
    ] {
        closed |= s.expanded.remove(key);
    }
    closed
}

/// Close the Settings modal and clear transient dropdown state so a reopen
/// starts clean.
pub(crate) fn close(s: &mut State) {
    s.settings_open = false;
    if s.shell.page {
        s.shell.page = false;
        back_to_settings(s);
    }
    close_dropdowns(s);
}

/// Escape preview on the modal card: close an open Settings dropdown first;
/// otherwise let the modal layer dismiss the whole Settings modal.
fn modal_escape_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if !matches!(ev.key, Key::Escape) {
        return false;
    }
    close_dropdowns(s)
}

/// Open hook with an injectable saved-file loader: refresh the form from
/// disk only while it is clean, so a dirty draft survives closing and
/// reopening the Settings modal (closing never discards unsaved
/// `settings.json` edits). Split from [`on_open`] so tests can supply a
/// saved document without touching the real config dir.
fn on_open_with(s: &mut State, reload: impl FnOnce(&mut State)) {
    s.settings.saved_flash = false;
    // The danger zone always starts closed and untyped on a fresh open.
    s.settings.wipe_open = false;
    s.settings.wipe_text = TextEdit::new("");
    s.settings.wipe_busy = false;
    cancel_delete_wot(s);
    if !is_dirty(s) {
        reload(s);
    }
    request_models(s);
    request_providers(s);
}

/// Load `settings.json` into the form fields (see
/// [`reload_saved_defaults`]) when the form has no unsaved draft.
pub fn on_open(s: &mut State) {
    on_open_with(s, reload_saved_defaults);
}

/// Validate the form and atomically write the patched document. Invalid
/// numbers abort the save with a status error and write nothing.
fn save_settings(s: &mut State) {
    let fields = match fields_from_state(s) {
        Ok(f) => f,
        Err(e) => {
            s.settings.status = e;
            s.settings.status_error = true;
            s.settings.saved_flash = false;
            return;
        }
    };
    let new_doc = apply_to_doc(&s.settings.doc, &fields);
    let path = settings_path();
    let write = |path: &PathBuf, doc: &Value| -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        Ok(())
    };
    match write(&path, &new_doc) {
        Ok(()) => {
            s.settings.doc = new_doc;
            // Re-fill from what was written so the fields show the trimmed,
            // comma-grouped saved values and dirty compares clean.
            let saved = fields_from_doc(&s.settings.doc);
            fill_settings(&mut s.settings, &saved);
            s.settings.saved_flash = true;
            s.settings.status.clear();
            s.settings.status_error = false;
        }
        Err(e) => {
            s.settings.status = format!("Couldn't save settings: {e}");
            s.settings.status_error = true;
            s.settings.saved_flash = false;
        }
    }
}

/// True when the form differs from the loaded document. An unparseable
/// numeric field counts as dirty (it must be fixed or reverted). The
/// default wot is daemon-owned and applies immediately, so it is not
/// part of the dirty check.
fn is_dirty(s: &State) -> bool {
    match fields_from_state(s) {
        Ok(f) => f != fields_from_doc(&s.settings.doc),
        Err(_) => true,
    }
}

/// Footer Save press: validate the dedicated tokens field first (invalid
/// sets the field error and shakes it, writing nothing), then run the
/// synchronous save between the saving flag being set and cleared.
fn save_flow(s: &mut State) {
    if s.settings.saving || !is_dirty(s) {
        return;
    }
    s.settings.max_run_tokens_text = s.settings.guard_max_run_tokens.text.clone();
    if parse_tokens(&s.settings.max_run_tokens_text).is_err() {
        s.settings.tokens_error = true;
        s.settings.tokens_shake = s.settings.tokens_shake.wrapping_add(1);
        s.settings.status =
            "Max run tokens must be a whole number, or empty to remove the cap.".to_string();
        s.settings.status_error = true;
        s.settings.saved_flash = false;
        return;
    }
    s.settings.tokens_error = false;
    s.settings.saving = true;
    save_settings(s);
    s.settings.saving = false;
}

/// Footer Revert press: restore the loaded document's values into every
/// field and clear load/save status and the tokens error. Guarded like
/// Save (S-B2): a clean form has nothing to revert, so this is a no-op
/// even if a handler were ever wired up while clean.
fn revert_settings(s: &mut State) {
    if s.settings.saving || !is_dirty(s) {
        return;
    }
    let doc = s.settings.doc.clone();
    fill_settings(&mut s.settings, &fields_from_doc(&doc));
    s.settings.status.clear();
    s.settings.status_error = false;
    s.settings.saved_flash = false;
}

// ---------------------------------------------------------------- danger zone
//
// Debug reset (`Op::WipeAllData`): the one irreversible action in the app.
// The confirm panel demands the exact word `DELETE` typed into its field
// before the confirm button enables; Cancel sends nothing. A confirmed
// wipe is tracked in `State.pending` under kind `wipe_all`, and the ack
// fold in `main.rs` resets the local app state (see `reset_after_wipe`).

/// The exact confirmation word for the danger-zone wipe.
pub(crate) const WIPE_CONFIRM_WORD: &str = "DELETE";

/// What the wipe deletes, stated plainly (also the daemon's scope).
pub(crate) const WIPE_DELETED_COPY: &str = "Deletes every wot and its workspace, memories and skills; all sessions (wot chats, quick chats with their scratch folders, and sub-agent/job transcripts); jobs and run history; background task logs; shared memory and skills; each wot's MCP config; and every vault secret. This cannot be undone.";

/// What the wipe deliberately keeps, so a debug reset never forces a
/// re-login: credentials and config-dir settings live outside the data dir.
pub(crate) const WIPE_KEPT_COPY: &str = "Kept: your sign-in and API credentials and config-dir settings (global MCP servers, model settings), so you don't have to sign in again. The built-in Default wot reappears fresh afterwards.";

/// The confirm button is armed only by the exact word (case-sensitive,
/// no trimming) — pure so the button state and the send guard share it.
pub(crate) fn wipe_confirm_ready(text: &str) -> bool {
    text == WIPE_CONFIRM_WORD
}

/// Open the inline confirm panel (nothing is sent).
pub(crate) fn open_wipe(s: &mut State) {
    s.settings.wipe_open = true;
}

/// Close the confirm panel, forget the typed word, send nothing.
pub(crate) fn cancel_wipe(s: &mut State) {
    s.settings.wipe_open = false;
    s.settings.wipe_text = TextEdit::new("");
    s.settings.wipe_busy = false;
}

/// Send the wipe op exactly once: guarded by the typed word and the busy
/// flag, tracked in `pending` so the ack reset knows it is ours. A failed
/// send (offline/demo) reports in the footer status and sends nothing.
pub(crate) fn confirm_wipe(s: &mut State) {
    if s.settings.wipe_busy || !wipe_confirm_ready(&s.settings.wipe_text.text) {
        return;
    }
    let req_id = s.next_req();
    if send_op_with_id(
        s,
        req_id.clone(),
        serde_json::json!({ "type": "wipe_all_data" }),
    ) {
        s.pending
            .insert(req_id, ("wipe_all".to_string(), String::new()));
        s.settings.wipe_busy = true;
    } else {
        s.settings.status = "Couldn't reach wotd — nothing was deleted.".to_string();
        s.settings.status_error = true;
    }
}

// ---------------------------------------------------------------- wots
//
// Wots section (General tab): list, edit persona, make default, delete.
// Deleting is irreversible (persona, workspace, sessions, jobs, memory), so
// it follows the wipe pattern: a second inline step where the wot's exact
// name must be typed. The default wot has no delete (hint instead). The op
// is tracked in `State.pending` under kind `delete_bot`.

/// Typed confirmation for deleting `name`: its exact name, case-sensitive.
pub(crate) fn wot_delete_ready(text: &str, name: &str) -> bool {
    !name.is_empty() && text == name
}

/// Open the inline confirm panel for `name` (never for the default wot).
pub(crate) fn request_delete_wot(s: &mut State, name: &str) {
    if s.bots.iter().any(|b| b.id == name && b.is_default) {
        return;
    }
    s.settings.wot_delete = Some(name.to_string());
    s.settings.wot_delete_text = TextEdit::new("");
    s.settings.wot_delete_busy = false;
    s.settings.wot_delete_error.clear();
}

/// Close the confirm panel and send nothing.
pub(crate) fn cancel_delete_wot(s: &mut State) {
    s.settings.wot_delete = None;
    s.settings.wot_delete_text = TextEdit::new("");
    s.settings.wot_delete_busy = false;
    s.settings.wot_delete_error.clear();
}

/// Send `delete_bot` once: guarded by the typed name, the busy flag and the
/// default-wot rule. A failed send reports inline and deletes nothing.
pub(crate) fn confirm_delete_wot(s: &mut State) {
    let Some(name) = s.settings.wot_delete.clone() else {
        return;
    };
    if s.settings.wot_delete_busy
        || !wot_delete_ready(&s.settings.wot_delete_text.text, &name)
        || s.bots.iter().any(|b| b.id == name && b.is_default)
    {
        return;
    }
    let req_id = s.next_req();
    if send_op_with_id(
        s,
        req_id.clone(),
        serde_json::json!({ "type": "delete_bot", "bot": name }),
    ) {
        s.pending.insert(req_id, ("delete_bot".to_string(), name));
        s.settings.wot_delete_busy = true;
        s.settings.wot_delete_error.clear();
    } else {
        s.settings.wot_delete_error = "Couldn't reach wotd \u{2014} nothing was deleted.".into();
    }
}

/// The ack of a tracked `delete_bot`: forget the wot locally (roster,
/// sessions, selection) and refetch.
pub(crate) fn after_delete_wot(s: &mut State, name: &str) {
    cancel_delete_wot(s);
    let label = s.bot_label(name);
    s.bots.retain(|b| b.id != name);
    s.sessions.retain(|x| x.bot != name);
    let fallback = s.default_bot();
    s.each_pane(false, |s| {
        if s.selected_bot == name {
            s.selected_bot = fallback.clone();
            s.sel = Sel::Draft;
        }
        if s.draft_bot == name {
            s.draft_bot = fallback.clone();
        }
        if let Sel::Session(id) = &s.sel
            && !s.sessions.iter().any(|x| &x.id == id)
        {
            s.sel = Sel::Draft;
        }
        false
    });
    s.settings.status = format!("Deleted {label}");
    s.settings.status_error = false;
    list_all(s);
}

/// A refused or failed `delete_bot`: unbusy and say why, inline.
pub(crate) fn delete_wot_failed(s: &mut State, message: &str) {
    s.settings.wot_delete_busy = false;
    s.settings.wot_delete_error = message.to_string();
}

// ---------------------------------------------------------------- setters

fn touched(s: &mut State) {
    s.settings.saved_flash = false;
}

fn set_effort(s: &mut State, v: &str) {
    touched(s);
    s.settings.default_effort = match v {
        "auto" => None,
        other => Some(other.to_string()),
    };
}

fn set_mode(s: &mut State, v: &str) {
    touched(s);
    s.settings.default_mode = match v {
        "ask" => None,
        other => Some(other.to_string()),
    };
}

/// Switch setters: on maps to `None` (the built-in default), off to
/// `Some(false)`, exactly as the old On/Off segments stored it.
fn set_passive_on(s: &mut State, on: bool) {
    touched(s);
    s.settings.passive_learning = if on { None } else { Some(false) };
}

fn set_guard_stuck_on(s: &mut State, on: bool) {
    touched(s);
    s.settings.guard_stuck = if on { None } else { Some(false) };
}

fn set_web_search_provider(s: &mut State, v: &str) {
    touched(s);
    // "auto" is the built-in default: stored as unset, like effort Auto.
    s.settings.web_search_provider = match v {
        "auto" => None,
        other => Some(other.to_string()),
    };
}

pub(crate) fn first_ready_agent(s: &State) -> String {
    s.providers
        .iter()
        .find(|p| p.kind != "api" && p.ready && !p.off)
        .map(|p| p.id.clone())
        .unwrap_or_else(|| "claude-code".to_string())
}

pub(crate) fn preferred_provider_model(s: &State, id: &str) -> String {
    let models = s
        .providers
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.models.clone())
        .unwrap_or_default();
    let pick = |preferred: &str| -> String {
        models
            .iter()
            .find(|m| m.id == preferred)
            .or_else(|| models.first())
            .map(|m| m.id.clone())
            .unwrap_or_default()
    };
    match id {
        "claude-code" => pick("sonnet"),
        "opencode" => pick("opencode/big-pickle"),
        "omp" => pick("anthropic/claude-sonnet-5-5"),
        _ => String::new(),
    }
}

/// Fill an empty per-provider model with the provider's default/first
/// discovered model, so toggling a provider on immediately has a valid model.
fn ensure_provider_model(s: &mut State, id: &str) {
    let m = preferred_provider_model(s, id);
    if m.is_empty() {
        return;
    }
    match id {
        "claude-code" if s.settings.claude_code_model.text.trim().is_empty() => {
            s.settings.claude_code_model.text = m;
        }
        "opencode" if s.settings.opencode_model.text.trim().is_empty() => {
            s.settings.opencode_model.text = m;
        }
        "omp" if s.settings.omp_model.text.trim().is_empty() => {
            s.settings.omp_model.text = m;
        }
        _ => {}
    }
}

/// Make a provider the default for new chats (and turn it on).
fn set_default_provider(s: &mut State, id: &str) {
    if id == "api" {
        s.settings.provider = None;
    } else {
        ensure_provider_model(s, id);
        s.settings.agents_off.remove(id);
        s.settings.provider = Some(id.to_string());
    }
    apply_providers(s);
}

/// Turn a detected agent on or off. The default can't be an agent that is
/// off: it moves to the API, or without a key to another agent that works.
fn toggle_agent(s: &mut State, id: &str) {
    if s.settings.agents_off.remove(id) {
        apply_providers(s);
        return;
    }
    s.settings.agents_off.insert(id.to_string());
    if s.settings.provider.as_deref() == Some(id) {
        let usable = |p: &&ProviderEntry| p.ready && !s.settings.agents_off.contains(&p.id);
        let api = s.providers.iter().any(|p| p.kind == "api" && p.ready);
        let next = s
            .providers
            .iter()
            .filter(usable)
            .find(|p| p.kind != "api")
            .filter(|_| !api)
            .map(|p| p.id.clone());
        if let Some(next) = &next {
            ensure_provider_model(s, next);
        }
        s.settings.provider = next;
    }
    apply_providers(s);
}

/// Provider choices apply at once, like the default wot: they are switches,
/// and the model picker must agree with them. Only their own keys are
/// written, so other unsaved edits in the form stay unsaved.
fn apply_providers(s: &mut State) {
    s.expanded.remove(CLI_MODEL_MENU_OPEN);
    let mut fields = fields_from_doc(&s.settings.doc);
    fields.provider = s.settings.provider.clone();
    fields.claude_code_model = s.settings.claude_code_model.text.clone();
    fields.opencode_model = s.settings.opencode_model.text.clone();
    fields.omp_model = s.settings.omp_model.text.clone();
    fields.agents_off = s.settings.agents_off.clone();
    let doc = apply_to_doc(&s.settings.doc, &fields);
    let patch: Vec<(&str, Value)> = [
        "provider",
        "claude_code_model",
        "opencode_model",
        "omp_model",
        "agents",
    ]
    .into_iter()
    .map(|k| (k, doc.get(k).cloned().unwrap_or(Value::Null)))
    .collect();
    if !(cfg!(test) || rune::is_headless() || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some())
        && let Err(e) = crate::onboarding::patch_settings(&config_dir(), &patch)
    {
        s.settings.status = format!("Couldn't save the provider: {e}");
        s.settings.status_error = true;
        return;
    }
    s.settings.doc = doc;
    s.settings.status.clear();
    s.settings.status_error = false;
    // Show the change now; the daemon's answer below confirms it.
    let current = s.settings.provider.clone().unwrap_or_else(|| "api".into());
    for p in &mut s.providers {
        p.selected = p.id == current;
        let off = s.settings.agents_off.contains(&p.id);
        if off != p.off && p.installed {
            p.off = off;
            p.ready = false;
            p.status = if off { "disabled" } else { "checking" }.to_string();
            p.detail.clear();
        }
    }
    s.providers_loading = false;
    request_providers(s);
    super::list_all(s);
}

/// Decode a bundled 128 px provider logo into an RGBA image handle once.
fn decode_logo(bytes: &[u8]) -> Pixels {
    match rune::image::png_rgba8(bytes) {
        Ok(rgba) => {
            let (w, h) = (rgba.width(), rgba.height());
            Pixels::from_rgba(w, h, rgba.into_raw())
        }
        Err(_) => Pixels::new(),
    }
}

fn cached_logo(cell: &'static OnceLock<Pixels>, bytes: &'static [u8]) -> &'static Pixels {
    cell.get_or_init(|| decode_logo(bytes))
}

fn claude_logo() -> &'static Pixels {
    static PIXELS: OnceLock<Pixels> = OnceLock::new();
    cached_logo(&PIXELS, include_bytes!("../assets/providers/claude.png"))
}

fn openai_logo() -> &'static Pixels {
    static PIXELS: OnceLock<Pixels> = OnceLock::new();
    cached_logo(&PIXELS, include_bytes!("../assets/providers/openai.png"))
}

fn opencode_logo() -> &'static Pixels {
    static PIXELS: OnceLock<Pixels> = OnceLock::new();
    cached_logo(&PIXELS, include_bytes!("../assets/providers/opencode.png"))
}

fn omp_logo() -> &'static Pixels {
    static PIXELS: OnceLock<Pixels> = OnceLock::new();
    cached_logo(&PIXELS, include_bytes!("../assets/providers/omp.png"))
}

macro_rules! brand_logo {
    ($name:ident, $file:literal) => {
        fn $name() -> &'static Pixels {
            static PIXELS: OnceLock<Pixels> = OnceLock::new();
            cached_logo(
                &PIXELS,
                include_bytes!(concat!("../assets/providers/", $file)),
            )
        }
    };
}

brand_logo!(google_logo, "google.png");
brand_logo!(xai_logo, "xai.png");
brand_logo!(deepseek_logo, "deepseek.png");
brand_logo!(qwen_logo, "qwen.png");
brand_logo!(alibaba_logo, "alibaba.png");
brand_logo!(moonshot_logo, "moonshot.png");
brand_logo!(minimax_logo, "minimax.png");
brand_logo!(meta_logo, "meta.png");
brand_logo!(mistral_logo, "mistral.png");
brand_logo!(nvidia_logo, "nvidia.png");

/// One 18 px brand logo, optionally drawn as an alpha mask tinted to the
/// surrounding ink (monochrome marks adapt to active/inactive states).
fn logo_icon(key: &str, pixels: &'static Pixels, tint: Option<Color>) -> El {
    let slot = el()
        .key(key.to_string())
        .size(18.0, 18.0)
        .shrink()
        .pixels_fit(pixels, SurfaceFit::Fit);
    match tint {
        Some(color) => slot.pixels_tint(color),
        None => slot,
    }
}

/// Claude Code icon: the Claude starburst in Anthropic's orange.
pub(crate) fn claude_icon(key: &str, _active: bool) -> El {
    logo_icon(key, claude_logo(), Some(c("#d97757")))
}

/// OpenCode icon: the OpenCode block mark.
pub(crate) fn opencode_icon(key: &str, active: bool) -> El {
    let fg = if active { TEXT } else { TEXT2 };
    logo_icon(key, opencode_logo(), Some(c(fg)))
}

/// OpenCode Go / API icon: same OpenCode mark (it is the same product).
pub(crate) fn api_provider_icon(key: &str, active: bool) -> El {
    let fg = if active { TEXT } else { TEXT2 };
    logo_icon(key, opencode_logo(), Some(c(fg))).child(
        el().key(format!("{key}-go-dot"))
            .absolute(12.4, 12.4)
            .size(5.6, 5.6)
            .radius(2.8)
            .fill(c("#f97316")),
    )
}

/// Oh My Pi (`omp`) icon: the published white-pi + orange-plugin mark.
pub(crate) fn omp_icon(key: &str, _active: bool) -> El {
    logo_icon(key, omp_logo(), None)
}

/// Codex icon: the OpenAI knot (Codex is OpenAI's agent).
fn codex_icon(key: &str, active: bool) -> El {
    let fg = if active { TEXT } else { TEXT2 };
    logo_icon(key, openai_logo(), Some(c(fg)))
}

/// Uniform provider icon dispatcher across Settings, composer, and `/model`.
pub(crate) fn provider_icon(provider: Option<&str>, key: &str, active: bool) -> El {
    match provider.map(|p| p.trim().to_ascii_lowercase()).as_deref() {
        Some("claude-code" | "claude" | "claude-code-cli") => claude_icon(key, active),
        Some("opencode" | "opencode-cli") => opencode_icon(key, active),
        Some("omp" | "oh-my-pi" | "oh-my-pi-cli") => omp_icon(key, active),
        Some("codex") => codex_icon(key, active),
        Some("google" | "gemini" | "googlegemini") => logo_icon(key, google_logo(), Some(c(TEXT2))),
        Some("xai" | "grok" | "x") => logo_icon(key, xai_logo(), Some(c(TEXT2))),
        Some("deepseek") => logo_icon(key, deepseek_logo(), Some(c(TEXT2))),
        Some("qwen") => logo_icon(key, qwen_logo(), Some(c(TEXT2))),
        Some("alibaba" | "alibabacloud") => logo_icon(key, alibaba_logo(), Some(c(TEXT2))),
        Some("moonshot" | "moonshotai" | "kimi") => logo_icon(key, moonshot_logo(), Some(c(TEXT2))),
        Some("minimax") => logo_icon(key, minimax_logo(), Some(c(TEXT2))),
        Some("meta" | "llama") => logo_icon(key, meta_logo(), Some(c(TEXT2))),
        Some("mistral" | "mistralai") => logo_icon(key, mistral_logo(), Some(c(TEXT2))),
        Some("nvidia") => logo_icon(key, nvidia_logo(), Some(c(TEXT2))),
        _ => api_provider_icon(key, active),
    }
}

fn provider_status_word(status: &str) -> &'static str {
    match status {
        "authenticated" => "Authenticated",
        "available" => "Available",
        "signed_out" => "Not signed in",
        "not_installed" => "Not installed",
        "missing_key" => "Not signed in",
        "unsupported" => "Unavailable",
        "disabled" => "Off",
        "checking" => "Checking\u{2026}",
        "error" => "Not working",
        _ => "Unknown",
    }
}

pub(crate) fn provider_status_text(p: &ProviderEntry) -> String {
    let mut out = provider_status_line(p);
    if p.ready && !p.models.is_empty() {
        out.push_str(&format!(" · {} models", p.models.len()));
    }
    out
}

fn provider_status_line(p: &ProviderEntry) -> String {
    let status = provider_status_word(&p.status);
    let detail = if p.status == "not_installed" && p.detail == "Not installed" {
        ""
    } else {
        p.detail.as_str()
    };
    if detail.is_empty() {
        status.to_string()
    } else {
        format!("{status} · {detail}")
    }
}

/// On/off switch of one agent.
fn provider_switch(key: &str, label: &str, on: bool, enabled: bool, id: &str) -> El {
    let id = id.to_string();
    let mut track = el()
        .key(key.to_string())
        .role("button")
        .label(format!("{label}, {}", if on { "on" } else { "off" }))
        .focus_ring(1.5, 2.0, c(TEXT))
        .w(46.0)
        .h(26.0)
        .radius(13.0)
        .fill(c(if on { super::SWITCH_ON_TRACK } else { SURFACE2 }))
        .border(1.0, c(if on { super::SWITCH_ON_TRACK } else { BORDER2 }))
        .press_scale(if enabled { 0.97 } else { 1.0 })
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::MORPH)
        .opacity(if enabled { 1.0 } else { 0.55 });
    if enabled {
        track = track
            .hover_fill(c(if on {
                super::SWITCH_ON_TRACK_HOVER
            } else {
                BUBBLE_BOT
            }))
            .on_press(move |st: &mut State| toggle_agent(st, &id));
    }
    if on {
        track = track.child(
            el().key(format!("{key}/rim"))
                .absolute(6.0, 1.0)
                .size(34.0, 1.0)
                .radius(0.5)
                .fill(c(TEXT2)),
        );
    }
    track.child(
        el().key(format!("{key}/thumb"))
            .absolute(if on { 23.0 } else { 3.0 }, 3.0)
            .size(20.0, 20.0)
            .radius(10.0)
            .gradient(tc(Role::SwitchThumbTop), tc(Role::SwitchThumbBottom))
            .border(1.0, tc(Role::SwitchThumbBorder))
            .motion(motion::MORPH),
    )
}

/// One provider: what it is and whether it works, whether new chats use it,
/// and (agents) whether it is offered at all.
fn provider_row(p: &ProviderEntry, is_default: bool, on: bool) -> El {
    let mut name_row = row()
        .key(format!("settings-provider-{}-title", p.id))
        .center_y()
        .gap(7.0)
        .child(
            text(p.name.clone())
                .font(body(15.0, 600.0))
                .color(c(if p.ready { TEXT } else { TEXT2 })),
        );
    if let Some(v) = &p.version
        && !v.is_empty()
    {
        name_row = name_row.child(
            text(format!("v{v}"))
                .font(body(12.0, 500.0))
                .color(c(TEXT3)),
        );
    }
    let mut row_el = row()
        .key(format!("settings-provider-row-{}", p.id))
        .w_full()
        .min_h(66.0)
        .px(14.0)
        .py(11.0)
        .gap(12.0)
        .center_y()
        .child(
            row()
                .key(format!("settings-provider-{}-icon-slot", p.id))
                .size(26.0, 26.0)
                .center()
                .shrink()
                .child(provider_icon(
                    Some(&p.id),
                    &format!("settings-provider-{}-icon", p.id),
                    p.ready,
                )),
        )
        .child(
            col()
                .key(format!("settings-provider-{}-body", p.id))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(name_row)
                .child(
                    text(provider_status_text(p))
                        .key(format!("settings-provider-{}-status", p.id))
                        .font(body(12.5, 400.0))
                        .color(c(TEXT3)),
                ),
        );
    if is_default {
        row_el = row_el.child(
            el().key(format!("settings-provider-default-{}", p.id))
                .h(24.0)
                .px(9.0)
                .center()
                .shrink()
                .radius(7.0)
                .fill(c(SURFACE2))
                .child(text("Default").font(body(12.0, 600.0)).color(c(TEXT))),
        );
    } else if p.ready {
        let id = p.id.clone();
        row_el = row_el.child(
            el().key(format!("settings-provider-make-default-{}", p.id))
                .role("button")
                .label(format!("Use {} for new chats", p.name))
                .focus_ring(1.5, 2.0, c(TEXT))
                .h(26.0)
                .px(9.0)
                .center()
                .shrink()
                .radius(7.0)
                .border(1.0, c(BORDER2))
                .hover_fill(c(SURFACE2))
                .press_scale(0.97)
                .on_press(move |st: &mut State| set_default_provider(st, &id))
                .child(text("Make default").font(body(12.0, 500.0)).color(c(TEXT2))),
        );
    }
    if p.kind != "api" && p.installed && p.status != "unsupported" {
        row_el = row_el.child(provider_switch(
            &format!("settings-provider-toggle-{}", p.id),
            &p.name,
            on,
            true,
            &p.id,
        ));
    }
    row_el
}

fn provider_card(entries: Vec<El>, footer: El) -> El {
    let mut card = col()
        .key("settings-provider-list")
        .w_full()
        .radius(14.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER));
    let any = !entries.is_empty();
    for (i, entry) in entries.into_iter().enumerate() {
        if i > 0 {
            card = card.child(hairline_key(&format!("settings-provider-sep-{i}")));
        }
        card = card.child(entry);
    }
    if any {
        card = card.child(hairline_key("settings-provider-sep-final"));
    }
    card.child(footer)
}

/// Keyed hairline used between provider rows.
fn hairline_key(key: &str) -> El {
    el().key(key.to_string()).w_full().h(1.0).fill(c(BORDER))
}

fn provider_rescan_row(s: &State) -> El {
    let busy = s.providers_loading;
    let mut row_el = row()
        .key("settings-provider-rescan")
        .w_full()
        .h(46.0)
        .px(14.0)
        .center_y()
        .gap(10.0);
    if !busy {
        row_el = row_el
            .role("button")
            .label("Rescan installed agents".to_string())
            .focus_ring(1.5, 2.0, c(TEXT))
            .hover_fill(c(SURFACE2))
            .on_press(|st: &mut State| refresh_providers(st));
    }
    row_el
        .child(icons::icon(
            "settings-provider-rescan-icon",
            icons::Icon::Plus,
            16.0,
            c(TEXT3),
        ))
        .child(
            text(if busy {
                "Scanning installed agents…".to_string()
            } else {
                "Rescan installed agents".to_string()
            })
            .font(body(13.0, 500.0))
            .color(c(TEXT3)),
        )
}

fn provider_empty_row(s: &State) -> El {
    row()
        .key("settings-provider-empty")
        .w_full()
        .h(58.0)
        .px(14.0)
        .center_y()
        .child(
            text(if s.providers_loading {
                "Scanning installed agents and models…".to_string()
            } else {
                "No providers discovered yet — press Rescan.".to_string()
            })
            .font(body(13.0, 400.0))
            .color(c(TEXT3)),
        )
}

fn provider_block(s: &State) -> El {
    let st = &s.settings;
    let default = st.provider.as_deref().unwrap_or("api");
    let mut entries: Vec<El> = s
        .providers
        .iter()
        .map(|p| provider_row(p, p.id == default, !st.agents_off.contains(&p.id)))
        .collect();
    if entries.is_empty() {
        entries.push(provider_empty_row(s));
    }
    labelled_block(
        "settings/provider-block",
        "Providers",
        "Everything that is on shows up in the model picker, so each chat can use a different one. Agents are found on this machine and use their own sign-in. New chats start with the default. Changes here apply right away.",
        provider_card(entries, provider_rescan_row(s)),
    )
}

pub(crate) fn provider_models_for<'a>(s: &'a State, id: &str) -> &'a [ModelEntry] {
    s.providers
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.models.as_slice())
        .unwrap_or(&[])
}

pub(crate) fn cli_model_options(
    current: &str,
    known: &[ModelEntry],
    fallback: &[&str],
) -> Vec<String> {
    let mut out = Vec::new();
    let push = |m: &str, out: &mut Vec<String>| {
        let m = m.trim();
        if !m.is_empty() && !out.iter().any(|x| x == m) {
            out.push(m.to_string());
        }
    };
    push(current, &mut out);
    if known.is_empty() {
        for m in fallback {
            push(m, &mut out);
        }
    } else {
        for m in known {
            push(&m.id, &mut out);
        }
    }
    out
}

fn pick_claude_model(s: &mut State, v: &str) {
    s.settings.claude_code_model.text = v.to_string();
    apply_providers(s);
}

fn pick_opencode_model(s: &mut State, v: &str) {
    s.settings.opencode_model.text = v.to_string();
    apply_providers(s);
}

fn pick_omp_model(s: &mut State, v: &str) {
    s.settings.omp_model.text = v.to_string();
    apply_providers(s);
}

/// One merged row in the agent-model dropdown: aliases (`sonnet`) fold into
/// the concrete model that carries the same friendly label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CliModelRow {
    pub(crate) label: String,
    /// Raw ids, first is what gets saved when the row is picked.
    pub(crate) ids: Vec<String>,
}

/// Drop a trailing `-YYYYMMDD` snapshot date from an id.
fn strip_date_suffix(id: &str) -> &str {
    match id.rsplit_once('-') {
        Some((head, tail)) if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => id,
    }
}

/// Friendly name for an id: the provider's display name when known (alias
/// `sonnet` -> `Sonnet 5.5`), else derived from the id with any date removed.
fn cli_model_label(id: &str, display: Option<&str>, provider: &str) -> String {
    let raw = match display.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => super::friendly_model_label(n, provider),
        None => super::model_display_name(strip_date_suffix(id), Some(provider)),
    };
    super::short_model_label(&raw)
}

fn is_model_alias(id: &str) -> bool {
    !id.contains('/') && !id.bytes().any(|b| b.is_ascii_digit())
}

/// `(id, provider display name)` for each option.
pub(crate) fn cli_model_inputs(
    s: &State,
    provider: &str,
    options: &[String],
) -> Vec<(String, String)> {
    options
        .iter()
        .map(|id| {
            let label = cli_model_label(
                id,
                super::model_raw_display_name(s, provider, id).as_deref(),
                provider,
            );
            (id.clone(), label)
        })
        .collect()
}

/// Merge same-label ids into one row; alias rows sort first.
pub(crate) fn cli_model_rows(inputs: &[(String, String)]) -> Vec<CliModelRow> {
    let mut rows: Vec<CliModelRow> = Vec::new();
    for (id, label) in inputs {
        if let Some(r) = rows.iter_mut().find(|r| r.label == *label) {
            if is_model_alias(id) && !is_model_alias(&r.ids[0]) {
                r.ids.insert(0, id.clone());
            } else {
                r.ids.push(id.clone());
            }
        } else {
            rows.push(CliModelRow {
                label: label.clone(),
                ids: vec![id.clone()],
            });
        }
    }
    rows.sort_by_key(|r| !r.ids.iter().any(|i| is_model_alias(i)));
    rows
}

/// Case-insensitive filter on friendly name and any raw id.
pub(crate) fn filter_cli_model_rows(rows: &[CliModelRow], query: &str) -> Vec<CliModelRow> {
    let q = query.trim().to_lowercase();
    rows.iter()
        .filter(|r| {
            q.is_empty()
                || r.label.to_lowercase().contains(&q)
                || r.ids.iter().any(|i| i.to_lowercase().contains(&q))
        })
        .cloned()
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn searchable_cli_model_menu(
    key: &str,
    query: &TextEdit,
    query_edit: fn(&mut State) -> &mut TextEdit,
    provider: &str,
    rows: &[CliModelRow],
    selected: &str,
    pick: fn(&mut State, &str),
    close_key: &'static str,
) -> El {
    let shown = filter_cli_model_rows(rows, &query.text);
    let search = row()
        .key(format!("{key}/search"))
        .w_full()
        .h(36.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .child(library::mem_search_icon(&format!("{key}/search-icon")))
        .child(
            text_input(query, body(13.5, 400.0))
                .key(format!("{key}/search-input"))
                .label("Search models")
                .placeholder("Search models\u{2026}", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .single_line()
                .shrink()
                .min_w(0.0)
                .grow(1.0)
                .h(32.0)
                .autofocus()
                .on_edit(query_edit),
        );
    let list_h = if shown.is_empty() {
        36.0
    } else {
        (shown.len() as f32 * 38.0 - 2.0).min(DROPDOWN_MENU_LIST_MAX_H)
    };
    let mut list = col()
        .key(format!("{key}/list"))
        .w_full()
        .gap(2.0)
        .min_h(0.0)
        .h(list_h)
        .max_h(DROPDOWN_MENU_LIST_MAX_H)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if shown.is_empty() {
        list = list.child(
            text(format!("No models match \"{}\"", query.text.trim()))
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .px(10.0)
                .py(8.0),
        );
    }
    for (i, r) in shown.iter().enumerate() {
        let sel = r.ids.iter().any(|id| id == selected);
        let value = r.ids[0].clone();
        let okey = format!("{key}/opt-{i}");
        let mut opt = el()
            .key(okey.clone())
            .role("button")
            .label(format!("{} ({})", r.label, r.ids.join(", ")))
            .focus_ring(1.5, 2.0, c(TEXT))
            .w_full()
            .h(36.0)
            .px(10.0)
            .center_y()
            .radius(8.0)
            .hover_fill(c(BUBBLE_BOT))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(move |st: &mut State| {
                pick(st, &value);
                st.expanded.remove(close_key);
            });
        if sel {
            opt = opt.fill(c(BUBBLE_BOT));
        }
        let mut inner = row()
            .key(format!("{okey}/inner"))
            .w_full()
            .center_y()
            .gap(8.0)
            .child(provider_icon(
                Some(super::model_icon_provider(provider, &r.ids[0])),
                &format!("{okey}/icon"),
                true,
            ))
            .child(
                text(r.label.clone())
                    .shrink()
                    .min_w(0.0)
                    .truncate()
                    .font(body(13.0, if sel { 600.0 } else { 500.0 }))
                    .color(c(if sel { TEXT } else { TEXT2 })),
            )
            .child(
                text(r.ids.join(" \u{b7} "))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate()
                    .font(body(11.5, 400.0))
                    .color(c(TEXT3)),
            );
        if sel {
            inner = inner.child(check_icon(&format!("{okey}/check"), TEXT));
        }
        list = list.child(opt.child(inner));
    }
    let menu = col()
        .key(key.to_string())
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .px(6.0)
        .py(6.0)
        .gap(4.0)
        .transition(enter_snap())
        .child(search)
        .child(el().w_full().h(1.0).fill(c(BORDER)))
        .child(list);
    dismiss_keys_outside(
        menu,
        |p: PointerEvent| p.y < 0.0 && p.y >= -40.0,
        vec![close_key.to_string()],
    )
}

fn cli_model_menu(
    s: &State,
    provider: &str,
    rows: &[CliModelRow],
    selected: &str,
    pick: fn(&mut State, &str),
) -> El {
    let key = format!("settings-{provider}-model-menu");
    searchable_cli_model_menu(
        &key,
        &s.settings.cli_model_query,
        |st: &mut State| &mut st.settings.cli_model_query,
        provider,
        rows,
        selected,
        pick,
        CLI_MODEL_MENU_OPEN,
    )
}

fn cli_model_field(
    s: &State,
    provider: &str,
    label: &str,
    current: &str,
    fallback: &str,
    fallback_models: &[&str],
    pick: fn(&mut State, &str),
) -> El {
    let known = provider_models_for(s, provider);
    let options = cli_model_options(current, known, fallback_models);
    let value = if current.trim().is_empty() {
        fallback.to_string()
    } else {
        current.trim().to_string()
    };
    let rows = cli_model_rows(&cli_model_inputs(s, provider, &options));
    let pill_label = rows
        .iter()
        .find(|r| r.ids.contains(&value))
        .map(|r| r.label.clone())
        .unwrap_or_else(|| value.clone());
    let open = s.expanded.contains(CLI_MODEL_MENU_OPEN);
    let enabled = dropdown_pill_enabled(options.len(), s.settings.saving);
    let menu = if open {
        Some(cli_model_menu(s, provider, &rows, &value, pick))
    } else {
        None
    };
    col()
        .key(format!("settings-field-{provider}-model"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text(label.to_string())
                .font(body(13.0, 500.0))
                .color(c(TEXT3)),
        )
        .child(
            dropdown_pill(
                &format!("settings-val-{provider}-model"),
                label,
                &pill_label,
                Some(provider_icon(
                    Some(super::model_icon_provider(
                        provider,
                        rows.iter()
                            .find(|r| r.ids.contains(&value))
                            .map_or(value.as_str(), |r| r.ids[0].as_str()),
                    )),
                    &format!("settings-val-{provider}-model/icon"),
                    true,
                )),
                CLI_MODEL_MENU_OPEN,
                open,
                enabled,
                menu,
            )
            .mt(6.0),
        )
}

fn provider_model_field(s: &State) -> El {
    let st = &s.settings;
    match st.provider.as_deref() {
        Some("claude-code") => cli_model_field(
            s,
            "claude-code",
            "Claude Code model",
            &st.claude_code_model.text,
            "sonnet",
            &["sonnet", "opus", "fable"],
            pick_claude_model,
        ),
        Some("opencode") => cli_model_field(
            s,
            "opencode",
            "OpenCode model",
            &st.opencode_model.text,
            "opencode/big-pickle",
            &["opencode/big-pickle"],
            pick_opencode_model,
        ),
        Some("omp") => cli_model_field(
            s,
            "omp",
            "Oh My Pi model",
            &st.omp_model.text,
            "anthropic/claude-sonnet-5-5",
            &["anthropic/claude-sonnet-5-5"],
            pick_omp_model,
        ),
        _ => default_model_field(s),
    }
}

fn provider_model_summary(s: &State) -> String {
    let st = &s.settings;
    match st.provider.as_deref() {
        Some("claude-code") | Some("opencode") | Some("omp") => {
            let id = st.provider.as_deref().unwrap_or("api");
            let info = s.providers.iter().find(|p| p.id == id);
            let count = info.map(|p| p.models.len()).unwrap_or(0);
            let mut detail = String::new();
            if let Some(p) = info {
                let status = provider_status_text(p);
                detail.push_str(&status);
                if let Some(v) = &p.version {
                    detail.push_str(&format!(" · v{v}"));
                }
            }
            let source = match id {
                "claude-code" => "`claude`",
                "opencode" => "`opencode`",
                "omp" => "`omp`",
                _ => "the CLI",
            };
            let models = if count > 0 {
                format!("{count} models auto-pulled")
            } else {
                "models auto-pulled when available".to_string()
            };
            if detail.is_empty() {
                format!("Uses your installed {source} sign-in, not an API key. {models}.")
            } else {
                format!(
                    "Uses your installed {source} sign-in, not an API key ({detail}). {models}."
                )
            }
        }
        _ => "Used when a chat doesn't name a model. Empty uses the built-in fallback (kimi-k3)."
            .to_string(),
    }
}

fn set_compaction_enabled_on(s: &mut State, on: bool) {
    touched(s);
    s.settings.compaction_enabled = if on { None } else { Some(false) };
}

fn set_compaction_method(s: &mut State, v: &str) {
    touched(s);
    s.settings.compaction_method = match v {
        "auto" => None,
        other => Some(other.to_string()),
    };
}

fn set_precompact_on(s: &mut State, on: bool) {
    touched(s);
    s.settings.compaction_precompact = if on { None } else { Some(false) };
}

fn set_snap_scale(s: &mut State, v: &str) {
    touched(s);
    s.settings.compaction_snap_scale = match v {
        "1" => Some(1),
        _ => None, // 2 is the built-in default
    };
}

fn set_vision(s: &mut State, v: &str) {
    touched(s);
    s.settings.compaction_vision = match v {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
}

// ---------------------------------------------------------------- view pieces
//
// Settings A winner (round7 8.1) ported onto the real fields:
// - 200px rail with drawn-shape 16px icons; selecting a rail item filters
//   the pane to its group. The shared model/default-wot dropdown fields
//   render in both General and Basics (same builders/handlers; the
//   rail filter means they never render together); effort/approval
//   controls live in Basics (read-only values on General), and the
//   rest show their own group.
// - Matched-pill segmented controls, label-above dropdown pills with a
//   floating popover menu, neutral switches on `super::SWITCH_ON_TRACK`,
//   hairline groups, and a pinned footer save bar (status / Revert / Save).

/// Every selectable Settings rail destination, in rail order. Settings
/// sections come first; the six product pages live under the Pages caption.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RailDest {
    General,
    Appearance,
    Wots,
    Basics,
    Learning,
    Guard,
    Compaction,
    Embeddings,
    Memory,
    Skills,
    Mcp,
    Jobs,
    Secrets,
    Phones,
    Updates,
}

impl RailDest {
    const ALL: [RailDest; 15] = [
        RailDest::General,
        RailDest::Appearance,
        RailDest::Wots,
        RailDest::Basics,
        RailDest::Learning,
        RailDest::Guard,
        RailDest::Compaction,
        RailDest::Embeddings,
        RailDest::Memory,
        RailDest::Skills,
        RailDest::Mcp,
        RailDest::Jobs,
        RailDest::Secrets,
        RailDest::Phones,
        RailDest::Updates,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            RailDest::General => "General",
            RailDest::Appearance => "Appearance",
            RailDest::Wots => "Wots",
            RailDest::Basics => "Basics",
            RailDest::Learning => "Learning",
            RailDest::Guard => "Guard",
            RailDest::Compaction => "Compaction",
            RailDest::Embeddings => "Embeddings",
            RailDest::Memory => "Memory",
            RailDest::Skills => "Skills",
            RailDest::Mcp => "MCP Servers",
            RailDest::Jobs => "Jobs & Runs",
            RailDest::Secrets => "Secrets",
            RailDest::Phones => "Phones",
            RailDest::Updates => "Updates",
        }
    }

    pub(crate) fn from_label(label: &str) -> RailDest {
        Self::ALL
            .into_iter()
            .find(|d| d.label() == label)
            .unwrap_or(RailDest::General)
    }

    pub(crate) fn is_page(self) -> bool {
        matches!(
            self,
            RailDest::Memory
                | RailDest::Skills
                | RailDest::Mcp
                | RailDest::Jobs
                | RailDest::Secrets
                | RailDest::Phones
                | RailDest::Updates
        )
    }

    pub(crate) fn sel_key(self) -> String {
        format!("settings-rail/sel/{}", self.label())
    }
}

const RAIL_LABELS: [&str; 15] = [
    "General",
    "Appearance",
    "Wots",
    "Basics",
    "Learning",
    "Guard",
    "Compaction",
    "Embeddings",
    "Memory",
    "Skills",
    "MCP Servers",
    "Jobs & Runs",
    "Secrets",
    "Phones",
    "Updates",
];

#[cfg(test)]
const SETTINGS_RAIL_LABELS: [&str; 8] = [
    "General",
    "Appearance",
    "Wots",
    "Basics",
    "Learning",
    "Guard",
    "Compaction",
    "Embeddings",
];

pub(crate) const MODEL_MENU_OPEN: &str = "settings/model-menu/open";
pub(crate) const WOT_MENU_OPEN: &str = "settings/wot-menu/open";
pub(crate) const EFFORT_MENU_OPEN: &str = "settings/effort-menu/open";
pub(crate) const CLI_MODEL_MENU_OPEN: &str = "settings/cli-model-menu/open";
pub(crate) const WEB_SEARCH_MENU_OPEN: &str = "settings/web-search-menu/open";

pub(crate) fn wrap(key: &str, s: &str) -> El {
    rich_text(s, c(TEXT3), body(13.0, 400.0)).key(key.to_string())
}

pub(crate) fn hairline(key: &str) -> El {
    el().key(key.to_string()).w_full().h(1.0).fill(c(BORDER))
}

fn toggle_expanded(s: &mut State, key: &str) {
    if !s.expanded.remove(key) {
        s.expanded.insert(key.to_string());
        if key == CLI_MODEL_MENU_OPEN {
            // Fresh search, caret ready to type.
            s.settings.cli_model_query.clear();
            s.settings.cli_model_query.focused = true;
        } else if key == crate::onboarding::ONB_MODEL_MENU_OPEN {
            s.onboarding.model_query.clear();
            s.onboarding.model_query.focused = true;
        }
    }
}

/// Display label for one effort wire value.
pub(crate) fn effort_wire_label(wire: &str) -> String {
    match wire {
        "none" => "Off".to_string(),
        "minimal" => "Minimal".to_string(),
        "xhigh" => "XHigh".to_string(),
        "max" => "Max".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
    }
}

/// Built-in ladder used while the daemon's model metadata hasn't arrived
/// (offline / old daemon): exact verified ladders for the models we know,
/// else the broad generic ladder. Fallback-until-reply — the connected
/// path (`ModelEntry` metadata) is exact.
fn fallback_efforts(model_id: &str) -> Vec<&'static str> {
    match model_id {
        "deepseek-v4.1-flash" => vec!["low", "high", "max"],
        "deepseek-v4-pro" => vec!["high", "max"],
        _ => vec!["low", "medium", "high", "xhigh", "max"],
    }
}

/// The effective effort ladder for a model: its advertised efforts when
/// metadata is present, the fallback table otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EffortLadder {
    pub(crate) wires: Vec<String>,
    /// Metadata from the provider was used (vs the fallback table).
    known: bool,
    /// Reasoning model with no effort list ("toggle-only").
    toggle_only: bool,
    /// Model that does not reason at all.
    non_reasoning: bool,
}

pub(crate) fn effort_ladder_for(
    provider: Option<&str>,
    model_id: &str,
    models: &[ModelEntry],
) -> EffortLadder {
    let id = {
        let t = model_id.trim();
        if t.is_empty() { "kimi-k3" } else { t }
    };
    let found = provider
        .and_then(|p| {
            models
                .iter()
                .find(|m| m.id == id && m.provider.as_deref() == Some(p))
        })
        .or_else(|| models.iter().find(|m| m.id == id));
    if let Some(m) = found {
        if m.has_metadata {
            return EffortLadder {
                toggle_only: m.reasoning && m.efforts.is_empty(),
                non_reasoning: !m.reasoning,
                wires: m.efforts.clone(),
                known: true,
            };
        }
    }
    EffortLadder {
        wires: fallback_efforts(id)
            .into_iter()
            .map(str::to_string)
            .collect(),
        known: false,
        toggle_only: false,
        non_reasoning: false,
    }
}

pub(crate) fn model_reasoning_flags(
    provider: Option<&str>,
    model_id: &str,
    models: &[ModelEntry],
) -> (bool, bool) {
    let l = effort_ladder_for(provider, model_id, models);
    (l.toggle_only, l.non_reasoning)
}

/// One selectable effort entry. `value` is the wire string (`"auto"` for
/// the unset/Auto entry, which is distinct from the explicit `"none"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EffortOption {
    pub(crate) value: String,
    pub(crate) label: String,
    pub(crate) active: bool,
    /// The stored effort isn't offered by this model (stale setting).
    pub(crate) unsupported: bool,
}

/// Effort options for the SELECTED model (pure, unit-testable): Auto plus
/// that model's ladder. A stored effort outside the ladder is appended,
/// flagged unsupported, and active — so the control says so honestly
/// instead of silently pretending Auto (or some other level) is selected.
pub(crate) fn effort_options(
    model_id: &str,
    models: &[ModelEntry],
    current: Option<&str>,
) -> Vec<EffortOption> {
    effort_options_for_provider(None, model_id, models, current)
}

pub(crate) fn effort_options_for_provider(
    provider: Option<&str>,
    model_id: &str,
    models: &[ModelEntry],
    current: Option<&str>,
) -> Vec<EffortOption> {
    let ladder = effort_ladder_for(provider, model_id, models);
    let mut out = vec![EffortOption {
        value: "auto".to_string(),
        label: "Auto".to_string(),
        active: current.is_none(),
        unsupported: false,
    }];
    for w in &ladder.wires {
        out.push(EffortOption {
            value: w.clone(),
            label: effort_wire_label(w),
            active: current == Some(w.as_str()),
            unsupported: false,
        });
    }
    if let Some(cur) = current {
        if !ladder.wires.iter().any(|w| w == cur) {
            out.push(EffortOption {
                label: format!("{} (unsupported for this model)", effort_wire_label(cur)),
                value: cur.to_string(),
                active: true,
                unsupported: true,
            });
        }
    }
    out
}

/// The effort block's summary line for the selected model/current effort.
#[cfg(test)]
fn effort_summary(model_id: &str, models: &[ModelEntry], current: Option<&str>) -> String {
    effort_summary_for(None, model_id, models, current)
}

fn effort_summary_for(
    provider: Option<&str>,
    model_id: &str,
    models: &[ModelEntry],
    current: Option<&str>,
) -> String {
    let ladder = effort_ladder_for(provider, model_id, models);
    if let Some(cur) = current {
        if !ladder.wires.iter().any(|w| w == cur) {
            return format!(
                "{} isn't offered by this model — pick a supported level or Auto.",
                effort_wire_label(cur)
            );
        }
    }
    if ladder.toggle_only {
        return "This model manages its own thinking level.".to_string();
    }
    if ladder.non_reasoning {
        return "Auto only — this model doesn't support thinking levels.".to_string();
    }
    "How hard the model thinks by default. Auto leaves it to the model.".to_string()
}

/// Switching the default model resets an effort the new model doesn't
/// offer back to Auto (`None`); a supported effort carries over.
pub(crate) fn effort_after_model_change(
    new_model: &str,
    models: &[ModelEntry],
    current: Option<String>,
) -> Option<String> {
    effort_after_model_change_for(None, new_model, models, current)
}

pub(crate) fn effort_after_model_change_for(
    provider: Option<&str>,
    new_model: &str,
    models: &[ModelEntry],
    current: Option<String>,
) -> Option<String> {
    let cur = current?;
    let ladder = effort_ladder_for(provider, new_model, models);
    if ladder.wires.iter().any(|w| w == &cur) {
        Some(cur)
    } else {
        None
    }
}

fn mode_segments(v: Option<&str>) -> [(&'static str, &'static str, bool); 3] {
    [
        ("ask", "Ask", v.is_none() || v == Some("ask")),
        ("auto", "Auto", v == Some("auto")),
        ("yolo", "Yolo", v == Some("yolo")),
    ]
}

fn method_segments(v: Option<&str>) -> [(&'static str, &'static str, bool); 3] {
    [
        ("auto", "Auto", v.is_none() || v == Some("auto")),
        ("summary", "Summary", v == Some("summary")),
        ("snap", "Snap", v == Some("snap")),
    ]
}

fn vision_segments(v: Option<bool>) -> [(&'static str, &'static str, bool); 3] {
    [
        ("auto", "Auto", v.is_none()),
        ("on", "On", v == Some(true)),
        ("off", "Off", v == Some(false)),
    ]
}

fn snap_scale_segments(v: Option<u64>) -> [(&'static str, &'static str, bool); 2] {
    [("1", "1×", v == Some(1)), ("2", "2×", v != Some(1))]
}

/// Model options for the Default-model pill. When the daemon has given
/// us a list (`State.models`), the menu is that list (plus the
/// currently-set model first, so a custom saved value stays selectable).
/// While the list is empty, fall back to the currently-set model plus the
/// two known fallbacks; new custom names still cannot be typed either way.
pub(crate) fn model_options(current: &str, known: &[ModelEntry]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let cur = current.trim();
    if !cur.is_empty() {
        out.push(cur.to_string());
    }
    let push = |m: &str, out: &mut Vec<String>| {
        if !m.is_empty() && !out.iter().any(|x| x == m) {
            out.push(m.to_string());
        }
    };
    let api_known: Vec<&ModelEntry> = known
        .iter()
        .filter(|m| m.provider.as_deref().is_none_or(|p| p == "api"))
        .collect();
    if api_known.is_empty() {
        for m in ["kimi-k3", "deepseek-v4.1-flash"] {
            push(m, &mut out);
        }
    } else {
        for m in api_known {
            push(m.id.trim(), &mut out);
        }
    }
    out
}

/// Poll-time model-options cache (F10): recompute only when the
/// models generation or the current-model text changed. Called from
/// `main::poll` only on the Settings page; the view reads the cache
/// (and builds the dropdown menu only when open).
pub fn ensure_model_options(s: &mut State) {
    let current = s.settings.default_model.text.trim().to_string();
    if s.settings.model_opts_valid
        && s.settings.model_opts_key_gen == s.models_gen
        && s.settings.model_opts_key_current == current
    {
        return;
    }
    let opts = model_options(&s.settings.default_model.text, &s.models);
    let mgen = s.models_gen;
    let st = &mut s.settings;
    st.model_opts_cache = opts;
    st.model_opts_key_gen = mgen;
    st.model_opts_key_current = current;
    st.model_opts_valid = true;
    st.model_opts_cache_gen = st.model_opts_cache_gen.wrapping_add(1);
}

/// Whether the cached model options match the current inputs.
fn model_opts_fresh(s: &State) -> bool {
    s.settings.model_opts_valid
        && s.settings.model_opts_key_gen == s.models_gen
        && s.settings.model_opts_key_current == s.settings.default_model.text.trim()
}

/// Options for the view: the poll cache when fresh, else a direct
/// compute (a view rendered before any poll). Only the open-menu
/// path clones the cached strings.
fn model_options_for_view(s: &State) -> Vec<String> {
    if model_opts_fresh(s) {
        s.settings.model_opts_cache.clone()
    } else {
        model_options(&s.settings.default_model.text, &s.models)
    }
}

pub(crate) fn model_display(current: &str) -> String {
    let cur = current.trim();
    if cur.is_empty() {
        "kimi-k3".to_string()
    } else {
        cur.to_string()
    }
}

/// Lucide down-chevron in a 16 px slot; the slot rotates on SNAP.
fn chevron_icon(key: &str, open: bool, colour: &str) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .rotate(if open { std::f32::consts::PI } else { 0.0 })
        .motion(motion::SNAP)
        .child(icons::icon(
            &format!("{key}/chevron"),
            icons::Icon::ChevronDown,
            16.0,
            c(colour),
        ))
}

/// Lucide check in a 16 px slot.
pub(crate) fn check_icon(key: &str, colour: &str) -> El {
    icons::icon(key, icons::Icon::Check, 16.0, c(colour)).transition(enter_snap())
}

/// A dropdown pill is enabled only with something to pick and not
/// mid-save (S-C2): the Default wot pill therefore renders its disabled,
/// plain state on a real field whenever no wots have loaded yet, and the
/// Default model pill disables while a save is in flight.
pub(crate) fn dropdown_pill_enabled(option_count: usize, saving: bool) -> bool {
    option_count > 0 && !saving
}

/// Label-above dropdown pill: outlined h36 pill, value left (truncates
/// before the chevron), chevron pinned right. Press toggles `toggle_key`
/// in `expanded` (pressing again closes); when open, `menu` sits
/// IN FLOW 4px under the pill at pill width, pushing the fields below
/// down. (It used to float absolutely over them — but later siblings
/// paint above an absolute overflow in Rune tree order, so following
/// labels/inputs drew over the open menu: the reported overlap bug.)
/// Disabled pills are plain:
/// no button role, no press, and no focus ring (S-C1/S-C2).
#[allow(clippy::too_many_arguments)]
pub(crate) fn dropdown_pill(
    key: &str,
    field: &str,
    value: &str,
    leading: Option<El>,
    toggle_key: &str,
    open: bool,
    enabled: bool,
    menu: Option<El>,
) -> El {
    let toggle_key = toggle_key.to_string();
    let mut inner = row()
        .key(format!("{key}/inner"))
        .w_full()
        .center_y()
        .gap(8.0);
    if let Some(blob) = leading {
        inner = inner.child(blob);
    }
    inner = inner
        .child(
            text(value.to_string())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate()
                .font(body(13.5, 500.0))
                .color(c(if enabled { TEXT } else { TEXT3 })),
        )
        .child(chevron_icon(
            &format!("{key}/chev"),
            open,
            if enabled { TEXT3 } else { BORDER3 },
        ));
    let mut pill = el()
        .key(key.to_string())
        .w_full()
        .h(36.0)
        .px(12.0)
        .center_y()
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2));
    let pill_key = key.to_string();
    if enabled {
        pill = pill
            .role("button")
            .label(format!("{field}, currently {value}"))
            .focusable(true)
            .focus_ring(1.5, 2.0, c(TEXT))
            .hover_fill(c(BUBBLE_BOT))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(move |st: &mut State, tx: &mut Tx| {
                toggle_expanded(st, &toggle_key);
                tx.focus(&pill_key, false);
            });
    }
    let pill = pill.child(inner);
    let mut wrap_el = col().key(format!("{key}/wrap")).w_full().child(pill);
    if open && enabled {
        if let Some(menu) = menu {
            wrap_el = wrap_el.child(menu.mt(4.0));
        }
    }
    wrap_el
}

fn menu_option(
    key: &str,
    label: &str,
    selected: bool,
    value: &str,
    pick: fn(&mut State, &str),
    close_key: &str,
) -> El {
    let value = value.to_string();
    let close_key = close_key.to_string();
    let mut opt = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focus_ring(1.5, 2.0, c(TEXT))
        .w_full()
        .h(32.0)
        .px(10.0)
        .center_y()
        .radius(8.0)
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| {
            pick(st, &value);
            st.expanded.remove(&close_key);
        });
    if selected {
        opt = opt.fill(c(BUBBLE_BOT));
    }
    let mut inner = row()
        .key(format!("{key}/inner"))
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(label.to_string())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate()
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(c(if selected { TEXT } else { TEXT2 })),
        );
    if selected {
        inner = inner.child(check_icon(&format!("{key}/check"), TEXT));
    }
    opt.child(inner)
}

/// Tallest option list a Settings dropdown shows before scrolling (about
/// seven 32 px rows): long model/wot/effort lists stay capped so the fields
/// below and the pinned Save bar remain reachable.
const DROPDOWN_MENU_LIST_MAX_H: f32 = 240.0;

/// Floating pill menu: raised SURFACE2 card, radius 12, hairline border.
pub(crate) fn dropdown_menu(
    key: &str,
    options: &[(String, String)],
    selected: &str,
    pick: fn(&mut State, &str),
    close_key: &str,
) -> El {
    let list_h = (options.len() as f32 * 34.0 - 2.0).clamp(0.0, DROPDOWN_MENU_LIST_MAX_H);
    let mut list = col()
        .key(format!("{key}/list"))
        .w_full()
        .gap(2.0)
        .min_h(0.0)
        .h(list_h)
        .max_h(DROPDOWN_MENU_LIST_MAX_H)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    for (i, (value, label)) in options.iter().enumerate() {
        list = list.child(menu_option(
            &format!("{key}/opt-{i}"),
            label,
            value == selected,
            value,
            pick,
            close_key,
        ));
    }
    let menu = col()
        .key(key.to_string())
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .px(6.0)
        .py(6.0)
        .focusable(true)
        .autofocus()
        .transition(enter_snap())
        .child(list);
    // Outside press closes this dropdown (non-blocking: the press
    // below still acts). The pill trigger sits above the card (menu
    // floats 40px under the pill's top; pill is 36 tall): exempt the
    // y<0 band so the pill's own toggle press closes instead of the
    // observer close-then-reopening.
    dismiss_keys_outside(
        menu,
        |p: PointerEvent| p.y < 0.0 && p.y >= -40.0,
        vec![close_key.to_string()],
    )
}

fn pick_model(s: &mut State, v: &str) {
    touched(s);
    s.settings.default_model.text = v.to_string();
    // Switching models resets an effort the new model doesn't offer to Auto.
    let prev = s.settings.default_effort.take();
    s.settings.default_effort = effort_after_model_change(v, &s.models, prev);
    s.expanded.remove(EFFORT_MENU_OPEN);
}

pub(crate) fn pick_wot(s: &mut State, v: &str) {
    s.settings.saved_flash = false;
    let ok = send_op(
        s,
        serde_json::json!({ "type": "set_default_bot", "bot": v }),
    );
    if ok {
        s.settings.status = format!("Default wot set to {}", s.bot_label(v));
    } else {
        s.settings.status = "Couldn't reach wotd — the default wot is unchanged.".to_string();
    }
    s.settings.status_error = !ok;
}

/// Full-width matched-pill segmented track: one raised pill (keyed
/// `{key}/selection`, SNAP) flies to the active segment; labels tween.
pub(crate) fn segmented(
    key: &str,
    options: &[(&str, &str, bool)],
    setter: fn(&mut State, &str),
) -> El {
    let mut track = row()
        .key(key.to_string())
        .w_full()
        .h(36.0)
        .px(3.0)
        .center_y()
        .gap(4.0)
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER));
    for (i, (value, label, active)) in options.iter().enumerate() {
        let (v, l, selected) = (value.to_string(), *label, *active);
        let mut seg = el()
            .key(format!("{key}/seg-{i}"))
            .role("button")
            .label(l.to_string())
            .focus_ring(1.5, 2.0, c(TEXT))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(30.0)
            .center()
            .radius(15.0)
            .hover_fill(c(if selected { BORDER3 } else { BUBBLE_BOT }))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(move |st: &mut State| setter(st, &v));
        if selected {
            seg = seg.child(
                el().key("sel-pill")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(15.0)
                    .fill(c(BUBBLE_BOT))
                    .matched(format!("{key}/selection"))
                    .matched_in_place()
                    .matched_motion(motion::SNAP),
            );
        }
        track = track.child(
            seg.child(
                text(l.to_string())
                    .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                    .color(c(if selected { TEXT } else { TEXT3 }))
                    .motion(motion::SNAP),
            ),
        );
    }
    track
}

/// Neutral switch: ON track `super::SWITCH_ON_TRACK` (+hover), OFF
/// `SURFACE2`, white thumb both states, MORPH absolute-x thumb slide.
fn switch(key: &str, label: &str, on: bool, setter: fn(&mut State, bool)) -> El {
    let track = el()
        .key(key.to_string())
        .role("button")
        .label(format!("{label}, {}", if on { "on" } else { "off" }))
        .focus_ring(1.5, 2.0, c(TEXT))
        .w(46.0)
        .h(26.0)
        .radius(13.0)
        .fill(if on {
            tc(Role::SwitchOn)
        } else {
            tc(Role::SwitchOffTrack)
        })
        .border(
            1.0,
            if on {
                tc(Role::SwitchOn)
            } else {
                tc(Role::SwitchOffBorder)
            },
        )
        .hover_fill(if on {
            tc(Role::SwitchOnHover)
        } else {
            tc(Role::SwitchOffHover)
        })
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::MORPH)
        .on_press(move |st: &mut State| setter(st, !on));
    track.child(
        el().key(format!("{key}/thumb"))
            .absolute(if on { 23.0 } else { 3.0 }, 3.0)
            .size(20.0, 20.0)
            .radius(10.0)
            .gradient(c(TEXT), c(TEXT2))
            .border(1.0, c(BORDER2))
            .motion(motion::MORPH),
    )
}

/// Settings-rail icon (Lucide) in a 16 px slot.
fn rail_icon(key: &str, kind: &str, colour: &str, _bg: &str) -> El {
    let glyph = match kind {
        "gear" => icons::Icon::Settings,
        "sliders" => icons::Icon::SlidersHorizontal,
        "book" => icons::Icon::BookOpen,
        "shield" => icons::Icon::Shield,
        "stack" => icons::Icon::Layers,
        "palette" => icons::Icon::Palette,
        "user" => icons::Icon::UserRound,
        _ => icons::Icon::Grid2x2,
    };
    icons::icon(key, glyph, 16.0, c(colour))
}

fn rail_selected_dest(s: &State) -> RailDest {
    RAIL_LABELS
        .iter()
        .find(|l| s.expanded.contains(&format!("settings-rail/sel/{l}")))
        .map(|l| RailDest::from_label(l))
        .unwrap_or(RailDest::General)
}

/// Currently selected Settings rail destination (defaults to General).
pub(crate) fn selected_dest(s: &State) -> RailDest {
    rail_selected_dest(s)
}

/// True while Settings is open and showing `dest` (a page destination).
pub(crate) fn on_page(s: &State, dest: RailDest) -> bool {
    s.settings_open && rail_selected_dest(s) == dest
}

/// Make `dest` the one and only selected rail destination. Remembers the
/// last non-page settings section so the page back arrow can return to it.
pub(crate) fn select_dest(s: &mut State, dest: RailDest) {
    let current = rail_selected_dest(s);
    if dest.is_page() {
        if !current.is_page() {
            s.settings.last_section = current.label().to_string();
        }
    } else {
        s.settings.last_section = dest.label().to_string();
    }
    for label in RAIL_LABELS {
        s.expanded.remove(&format!("settings-rail/sel/{label}"));
    }
    s.expanded.insert(dest.sel_key());
    close_dropdowns(s);
}

/// Back from a page destination to the last settings section (General if
/// none was recorded), keeping Settings open.
fn back_to_settings(s: &mut State) {
    let mut dest = RailDest::from_label(&s.settings.last_section);
    if dest.is_page() {
        dest = RailDest::General;
    }
    select_dest(s, dest);
}

/// Rail destination -> pane group ids (S-B5). Pure so the mapping (and its
/// disjointness: no group renders under two destinations) is unit-testable.
/// Unknown destinations fall back to General, like `rail_selected`.
fn rail_groups(sel: &str) -> &'static [&'static str] {
    match sel {
        "Appearance" => &["appearance"],
        "Wots" => &["wots"],
        "Basics" => &["basics"],
        "Learning" => &["learning"],
        "Guard" => &["guard"],
        "Compaction" => &["compaction"],
        "Embeddings" => &["embeddings"],
        _ => &["general"],
    }
}

/// Current default wot's display name, or the empty-roster placeholder.
/// Shared by the Basics dropdown and the General defaults summary.
fn default_wot_value(s: &State) -> String {
    s.bots
        .iter()
        .find(|b| b.is_default)
        .or_else(|| s.bots.iter().find(|b| b.id == s.default_bot()))
        .map(Bot::label)
        .unwrap_or_else(|| "No wots yet".to_string())
}

/// Display labels for the defaults: General reads the effort/approval
/// entries (indices 1–2) as plain text, Basics edits through the same
/// mappings. Pure.
fn general_default_values(
    model: &str,
    models: &[ModelEntry],
    effort: Option<&str>,
    mode: Option<&str>,
    default_wot: &str,
) -> [(&'static str, String); 4] {
    let effort_label = effort_options(model, models, effort)
        .into_iter()
        .find(|o| o.active)
        .map(|o| o.label)
        .unwrap_or_else(|| "Auto".to_string());
    let mode_label = mode_segments(mode)
        .iter()
        .find(|o| o.2)
        .map(|o| o.1)
        .unwrap_or("Ask");
    [
        ("Default model", model_display(model)),
        ("Effort", effort_label),
        ("Approval mode", mode_label.to_string()),
        ("Default wot", default_wot.to_string()),
    ]
}

fn rail_item(key: &str, kind: &str, label: &'static str, dest: RailDest, selected: bool) -> El {
    let icon_colour = if selected { TEXT } else { TEXT3 };
    let icon_bg = if selected { BUBBLE_BOT } else { SIDEBAR_BG };
    let mut item = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focus_ring(1.5, 2.0, c(TEXT))
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .radius(10.0)
        .hover_fill(c(if selected { BUBBLE_BOT } else { SURFACE2 }))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| {
            select_dest(st, dest);
            if matches!(dest, RailDest::Basics | RailDest::General) {
                request_models(st);
                request_providers(st);
            }
        });
    if selected {
        item = item.child(
            el().key("sel-pill")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(10.0)
                .fill(c(BUBBLE_BOT))
                .matched("settings-rail-selection")
                .matched_in_place()
                .matched_motion(motion::SNAP),
        );
    }
    item.child(
        row()
            .key(format!("{key}/inner"))
            .w_full()
            .center_y()
            .gap(8.0)
            .child(rail_icon(
                &format!("{key}/icon"),
                kind,
                icon_colour,
                icon_bg,
            ))
            .child(
                text(label.to_string())
                    .font(body(13.5, if selected { 600.0 } else { 500.0 }))
                    .color(c(if selected { TEXT } else { TEXT2 })),
            ),
    )
}

/// Rail link to a page destination (Memory, Skills, MCP, Jobs, Secrets,
/// Updates): same look and single-selection pill as a settings rail item,
/// but the page renders in the right pane inside the Settings modal.
fn rail_link(key: &str, icon: NavIcon, label: &'static str, dest: RailDest, selected: bool) -> El {
    let icon_colour = if selected { TEXT } else { TEXT3 };
    let mut item = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focus_ring(1.5, 2.0, c(TEXT))
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .radius(10.0)
        .hover_fill(c(if selected { BUBBLE_BOT } else { SURFACE2 }))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| select_dest(st, dest));
    if selected {
        item = item.child(
            el().key("sel-pill")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(10.0)
                .fill(c(BUBBLE_BOT))
                .matched("settings-rail-selection")
                .matched_in_place()
                .matched_motion(motion::SNAP),
        );
    }
    item.child(
        row()
            .key(format!("{key}/inner"))
            .w_full()
            .center_y()
            .gap(8.0)
            .child(nav_icon(icon, &format!("{key}/icon"), icon_colour))
            .child(
                text(label.to_string())
                    .font(body(13.5, if selected { 600.0 } else { 500.0 }))
                    .color(c(if selected { TEXT } else { TEXT2 }))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            ),
    )
}

/// Page destinations listed under the Settings rail's "Pages" caption.
pub(crate) const RAIL_PAGE_LINKS: [(&str, NavIcon, &str, RailDest); 7] = [
    (
        "settings-rail-memory",
        NavIcon::Memory,
        "Memory",
        RailDest::Memory,
    ),
    (
        "settings-rail-skills",
        NavIcon::Skills,
        "Skills",
        RailDest::Skills,
    ),
    (
        "settings-rail-mcp",
        NavIcon::Mcp,
        "MCP Servers",
        RailDest::Mcp,
    ),
    (
        "settings-rail-jobs",
        NavIcon::Jobs,
        "Jobs & Runs",
        RailDest::Jobs,
    ),
    (
        "settings-rail-secrets",
        NavIcon::Secrets,
        "Secrets",
        RailDest::Secrets,
    ),
    (
        "settings-rail-phones",
        NavIcon::Phones,
        "Phones",
        RailDest::Phones,
    ),
    (
        "settings-rail-updates",
        NavIcon::Updates,
        "Updates",
        RailDest::Updates,
    ),
];

/// Group = small bold muted label above one radius-12 hairline card;
/// rows are hairline-separated (never cards-in-cards).
pub(crate) fn group(key: &str, title: &str, idx: usize, rows: Vec<El>) -> El {
    let mut block = col()
        .key(format!("{key}-block"))
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER))
        .px(16.0)
        .py(2.0);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            block = block.child(hairline(&format!("{key}-rule-{i}")));
        }
        block = block.child(r);
    }
    col()
        .key(format!("{key}-group"))
        .w_full()
        .gap(6.0)
        .transition(enter_snap())
        .enter_delay(idx as f32 * 0.03)
        .child(
            text(title.to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(block)
}

/// Row with label + 13px muted summary left, control right.
pub(crate) fn row_control(key: &str, label: &str, summary: &str, control: El) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .center_y()
        .gap(16.0)
        .py(10.0)
        .child(
            col()
                .key(format!("{key}/texts"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(label.to_string())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT)),
                )
                .child(wrap(&format!("{key}/summary"), summary)),
        )
        .child(control)
}

/// Label-above field block: title, 13px summary, then the control.
fn labelled_block(key: &str, title: &str, summary: &str, control: El) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .py(10.0)
        .child(
            text(title.to_string())
                .font(body(13.5, 600.0))
                .color(c(TEXT)),
        )
        .child(wrap(&format!("{key}/summary"), summary).mt(2.0))
        .child(control.mt(8.0))
}

/// Segmented block (label + summary + full-width track).
fn segmented_block(
    key: &str,
    title: &str,
    summary: &str,
    options: &[(&str, &str, bool)],
    setter: fn(&mut State, &str),
) -> El {
    labelled_block(key, title, summary, segmented(key, options, setter))
}

/// The Effort block for the selected model. Short ladders (Auto + up to 3
/// levels) render as segments; longer ones (up to Auto + 6) use the
/// model-pill dropdown pattern so the Basics card never overflows. A
/// single-option ladder (toggle-only / non-reasoning) renders one Auto
/// segment. The summary line carries the toggle-only/stale notes.
fn effort_block(s: &State, key: &str, summary: &str, options: &[EffortOption]) -> El {
    if options.len() > 4 {
        let selected = options.iter().find(|o| o.active).unwrap_or(&options[0]);
        // F10: the menu (and its option clones) only build when open;
        // `dropdown_pill` mounts it solely in that state anyway.
        let open = s.expanded.contains(EFFORT_MENU_OPEN);
        let menu = if open {
            let menu_opts: Vec<(String, String)> = options
                .iter()
                .map(|o| (o.value.clone(), o.label.clone()))
                .collect();
            Some(dropdown_menu(
                "settings-effort-menu",
                &menu_opts,
                &selected.value,
                set_effort,
                EFFORT_MENU_OPEN,
            ))
        } else {
            None
        };
        let enabled = dropdown_pill_enabled(options.len(), s.settings.saving);
        let control = dropdown_pill(
            "settings-val-effort",
            "Effort",
            &selected.label,
            None,
            EFFORT_MENU_OPEN,
            open,
            enabled,
            menu,
        );
        labelled_block(key, "Effort", summary, control)
    } else {
        let tuples: Vec<(&str, &str, bool)> = options
            .iter()
            .map(|o| (o.value.as_str(), o.label.as_str(), o.active))
            .collect();
        labelled_block(key, "Effort", summary, segmented(key, &tuples, set_effort))
    }
}

/// Focus rings (S25/S-C1): text fields drive a TEXT border from the
/// `TextEdit.focused` flag via `field_border` (RED when the tokens field
/// is in error). Non-text button-role controls — dropdown pills and
/// their menu options, segmented options, switches, and rail rows —
/// take the kit's `focus_ring(1.5, 2.0, TEXT)` directly, the same call
/// the composer slot uses in `main.rs`; disabled pills get no ring.
pub(crate) fn field_border(focused: bool, error: bool) -> (f32, &'static str) {
    if error {
        (1.5, RED)
    } else if focused {
        (1.5, TEXT)
    } else {
        (1.0, BORDER2)
    }
}

pub(crate) fn text_field(
    key: &str,
    edit: &TextEdit,
    label: &str,
    placeholder: &str,
    edit_from: fn(&mut State) -> &mut TextEdit,
) -> El {
    let (bw, bc) = field_border(edit.focused, false);
    text_input(edit, body(13.5, 400.0))
        .key(key.to_string())
        .label(label.to_string())
        .placeholder(placeholder.to_string(), c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .w_full()
        .h(36.0)
        .px(12.0)
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(bw, c(bc))
        .motion(motion::SNAP)
        .on_edit(edit_from)
}

/// One-shot invalid shake for the tokens field (played on remount when
/// `tokens_shake` bumps; Rune's Reduce-Motion classes fade spatial lanes).
static TOKENS_SHAKE: [Beat; 4] = [
    Beat::new(0.0).translate(0.0, 0.0),
    Beat::new(0.07).translate(-4.0, 0.0),
    Beat::new(0.15).translate(4.0, 0.0),
    Beat::new(0.24).translate(0.0, 0.0),
];

/// Tokens blur: comma-group a valid value (or clear an empty one); an
/// invalid value sets the field error and shakes once.
fn blur_tokens(s: &mut State) {
    s.settings.max_run_tokens_text = s.settings.guard_max_run_tokens.text.clone();
    match parse_tokens(&s.settings.max_run_tokens_text) {
        Ok(Some(n)) => {
            s.settings.tokens_error = false;
            let grouped = format_tokens(n);
            if grouped != s.settings.guard_max_run_tokens.text {
                let len = grouped.len();
                s.settings.guard_max_run_tokens.text = grouped.clone();
                s.settings.guard_max_run_tokens.anchor = len;
                s.settings.guard_max_run_tokens.focus = len;
                touched(s);
            }
            s.settings.max_run_tokens_text = grouped;
        }
        Ok(None) => {
            s.settings.tokens_error = false;
            if !s.settings.guard_max_run_tokens.text.trim().is_empty() {
                s.settings.guard_max_run_tokens.text.clear();
                touched(s);
            }
            s.settings.max_run_tokens_text.clear();
        }
        Err(_) => {
            s.settings.tokens_error = true;
            s.settings.tokens_shake = s.settings.tokens_shake.wrapping_add(1);
            touched(s);
        }
    }
}

fn tokens_row(s: &State) -> El {
    let st = &s.settings;
    let (bw, bc) = field_border(st.guard_max_run_tokens.focused, st.tokens_error);
    let mut field = text_input(&st.guard_max_run_tokens, body(13.5, 400.0))
        .key(format!("settings-guard-tokens-input/{}", st.tokens_shake))
        .label("Max run tokens")
        .placeholder("No cap", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .w_full()
        .h(36.0)
        .px(12.0)
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(bw, c(bc))
        .motion(motion::SNAP)
        .on_edit(|stt: &mut State| &mut stt.settings.guard_max_run_tokens)
        .on_focus_change(|stt: &mut State, focused: bool, _tx: &mut Tx| {
            if !focused {
                blur_tokens(stt);
            }
        })
        .on_input_change(|stt: &mut State, _tx: &mut Tx| {
            stt.settings.saved_flash = false;
            if parse_tokens(&stt.settings.guard_max_run_tokens.text).is_ok() {
                stt.settings.tokens_error = false;
            }
        });
    if st.tokens_error {
        field = field.sequence(Sequence::new(&TOKENS_SHAKE).release());
    }
    let mut field_col = col()
        .key("settings-tokens-fieldcol")
        .w(180.0)
        .shrink()
        .child(field);
    if st.tokens_error {
        field_col = field_col.child(
            rich_text(
                "Tokens must be a whole number, or empty for no cap.",
                c(RED),
                body(13.0, 400.0),
            )
            .key("settings-tokens-error")
            .w_full()
            .mt(4.0)
            .transition(enter_snap()),
        );
    }
    row_control(
        "settings-guard-tokens",
        "Max run tokens",
        "Pause a single run once it has used this many input+output tokens. Empty = no cap.",
        field_col,
    )
}

/// Web-search provider options (wire value, display label). `auto` is the
/// free keyless chain and the built-in default.
pub(crate) fn web_search_options() -> Vec<(&'static str, &'static str)> {
    vec![
        ("auto", "Auto (free chain)"),
        ("parallel", "Parallel"),
        ("exa", "Exa"),
        ("keenable", "Keenable"),
        ("tavily", "Tavily (needs secret)"),
        ("brave", "Brave (needs secret)"),
        ("searxng", "SearXNG"),
        ("off", "Off"),
    ]
}

fn web_search_block(s: &State) -> El {
    let st = &s.settings;
    let current = st.web_search_provider.as_deref().unwrap_or("auto");
    let opts = web_search_options();
    let value = opts
        .iter()
        .find(|(v, _)| *v == current)
        .map(|(_, l)| *l)
        .unwrap_or("Auto (free chain)");
    // F10: menu options build only when the menu is open.
    let open = s.expanded.contains(WEB_SEARCH_MENU_OPEN);
    let menu = if open {
        let menu_opts: Vec<(String, String)> = opts
            .iter()
            .map(|(v, l)| (v.to_string(), l.to_string()))
            .collect();
        Some(dropdown_menu(
            "settings-web-search-menu",
            &menu_opts,
            current,
            set_web_search_provider,
            WEB_SEARCH_MENU_OPEN,
        ))
    } else {
        None
    };
    let enabled = dropdown_pill_enabled(opts.len(), st.saving);
    let picker = dropdown_pill(
        "settings-val-web-search",
        "Web search",
        value,
        None,
        WEB_SEARCH_MENU_OPEN,
        open,
        enabled,
        menu,
    );
    col()
        .key("settings-web-search-block")
        .w_full()
        .child(labelled_block(
            "settings/web-search-provider",
            "Web search",
            "What your wots search with. Auto tries free providers in order (Parallel, Exa, Keenable).",
            picker,
        ))
        .child(labelled_block(
            "settings-web-search-secret",
            "Search secret (vault name)",
            "Name of a vault secret used as the API key for REST/keyed providers — only the name is stored, never the key. Empty = keyless only.",
            text_field(
                "settings-web-search-secret-input",
                &st.web_search_secret,
                "Search secret vault name",
                "SEARCH_KEY",
                |stt: &mut State| &mut stt.settings.web_search_secret,
            ),
        ))
        .child(labelled_block(
            "settings-web-search-searxng",
            "SearXNG endpoint",
            "Optional self-hosted SearXNG base URL (e.g. http://127.0.0.1:8888). Empty = not used.",
            text_field(
                "settings-web-search-searxng-input",
                &st.web_search_searxng_endpoint,
                "SearXNG endpoint",
                "http://127.0.0.1:8888",
                |stt: &mut State| &mut stt.settings.web_search_searxng_endpoint,
            ),
        ))
}

/// Shared Default-model dropdown field: label-above pill whose menu
/// picks via [`pick_model`] (Save-gated, like every settings field;
/// picking also resets an effort the new model doesn't offer).
/// Rendered by both Basics and General — they never render together
/// (rail filter), so the keys are shared safely.
fn default_model_field(s: &State) -> El {
    let st = &s.settings;
    // F10: options come from the poll-maintained cache (no per-view
    // O(n²) dedup); the menu clones them only when open. When closed,
    // only the cached count feeds the enabled check.
    let open = s.expanded.contains(MODEL_MENU_OPEN);
    let model_value = model_display(&st.default_model.text);
    let opts_len = if model_opts_fresh(s) {
        st.model_opts_cache.len()
    } else {
        model_options(&st.default_model.text, &s.models).len()
    };
    let model_enabled = dropdown_pill_enabled(opts_len, st.saving);
    let menu = if open {
        let model_opts: Vec<(String, String)> = model_options_for_view(s)
            .into_iter()
            .map(|m| (m.clone(), m))
            .collect();
        Some(dropdown_menu(
            "settings-model-menu",
            &model_opts,
            &model_value,
            pick_model,
            MODEL_MENU_OPEN,
        ))
    } else {
        None
    };
    col()
        .key("settings-field-model")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text("Default model".to_string())
                .key("settings-field-model-label")
                .font(body(13.0, 500.0))
                .color(c(TEXT3)),
        )
        .child(
            dropdown_pill(
                "settings-val-model",
                "Default model",
                &model_value,
                None,
                MODEL_MENU_OPEN,
                open,
                model_enabled,
                menu,
            )
            .mt(6.0),
        )
}

/// Shared Default-wot dropdown field: label-above pill whose menu
/// picks via [`pick_wot`] (immediate daemon op, no Save). Rendered by
/// both Basics and General.
fn default_wot_field(s: &State) -> El {
    let st = &s.settings;
    // Default wot applies immediately via the daemon (no Save).
    let current_bot = s
        .bots
        .iter()
        .find(|b| b.is_default)
        .or_else(|| s.bots.iter().find(|b| b.id == s.default_bot()));
    let wot_value = default_wot_value(s);
    let wot_blob = current_bot.map(|b| avatar(b, 18.0, 0, false));
    // F10: wot options (id + prettified label clones) build only when
    // the menu is open; the count for `enabled` is the roster length.
    let open = s.expanded.contains(WOT_MENU_OPEN);
    let wot_selected = current_bot.map(|b| b.id.clone()).unwrap_or_default();
    let menu = if open {
        let wot_opts: Vec<(String, String)> =
            s.bots.iter().map(|b| (b.id.clone(), b.label())).collect();
        Some(dropdown_menu(
            "settings-wot-menu",
            &wot_opts,
            &wot_selected,
            pick_wot,
            WOT_MENU_OPEN,
        ))
    } else {
        None
    };
    // Disabled on a real field until wots load: no bots, nothing to pick.
    let wot_enabled = dropdown_pill_enabled(s.bots.len(), st.saving);
    col()
        .key("settings-field-wot")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text("Default wot".to_string())
                .key("settings-field-wot-label")
                .font(body(13.0, 500.0))
                .color(c(TEXT3)),
        )
        .child(
            dropdown_pill(
                "settings-val-wot",
                "Default wot",
                &wot_value,
                wot_blob,
                WOT_MENU_OPEN,
                open,
                wot_enabled,
                menu,
            )
            .mt(6.0),
        )
        .child(
            wrap(
                "settings-field-wot-summary",
                "New chats open with this wot. Applies right away, no Save needed.",
            )
            .mt(6.0),
        )
}

/// The shared model + wot fields row (the same block Basics has always
/// shown), reused verbatim by General.
fn default_fields_block(s: &State) -> El {
    col()
        .key("settings-fields")
        .w_full()
        .py(10.0)
        .child(provider_block(s))
        .child(
            row()
                .key("settings-fields-row")
                .w_full()
                .gap(16.0)
                .mt(6.0)
                .child(provider_model_field(s))
                .child(default_wot_field(s)),
        )
        .child(wrap("settings-field-model-summary", &provider_model_summary(s)).mt(8.0))
}

fn basics_group(s: &State) -> El {
    let st = &s.settings;
    let fields_block = default_fields_block(s);
    let model_value = match st.provider.as_deref() {
        Some("claude-code") => {
            let t = st.claude_code_model.text.trim();
            if t.is_empty() {
                "sonnet".to_string()
            } else {
                t.to_string()
            }
        }
        Some("opencode") => {
            let t = st.opencode_model.text.trim();
            if t.is_empty() {
                "opencode/big-pickle".to_string()
            } else {
                t.to_string()
            }
        }
        Some("omp") => {
            let t = st.omp_model.text.trim();
            if t.is_empty() {
                "anthropic/claude-sonnet-5-5".to_string()
            } else {
                t.to_string()
            }
        }
        _ => model_display(&st.default_model.text),
    };
    let mode_now = st.default_mode.as_deref().unwrap_or("ask");
    let mode_help = match mode_now {
        "auto" => "Auto — Ask, plus file writes and edits inside the workspace run freely.",
        "yolo" => "Yolo — everything is allowed without asking. Only for disposable workspaces.",
        _ => "Ask — reads and read-only commands run freely; writes and other commands ask first.",
    };
    let provider_models = st
        .provider
        .as_deref()
        .map(|id| provider_models_for(s, id))
        .filter(|ms| !ms.is_empty());
    let effort_models: &[ModelEntry] = provider_models.unwrap_or(&s.models);
    let effort_opts = effort_options_for_provider(
        st.provider.as_deref(),
        &model_value,
        effort_models,
        st.default_effort.as_deref(),
    );
    let effort_help = effort_summary_for(
        st.provider.as_deref(),
        &model_value,
        effort_models,
        st.default_effort.as_deref(),
    );
    let mode = mode_segments(st.default_mode.as_deref());
    group(
        "settings-basics",
        "Basics",
        0,
        vec![
            fields_block,
            effort_block(s, "settings/effort", &effort_help, &effort_opts),
            segmented_block("settings/mode", "Approval mode", mode_help, &mode, set_mode),
            web_search_block(s),
        ],
    )
}

fn learning_group(s: &State) -> El {
    group(
        "settings-learning",
        "Learning",
        0,
        vec![row_control(
            "settings-passive-row",
            "Passive learning",
            "Skill reviews, dreaming and housekeeping run in the background.",
            switch(
                "settings-val-passive",
                "Passive learning",
                s.settings.passive_learning != Some(false),
                set_passive_on,
            ),
        )],
    )
}

fn guard_group(s: &State) -> El {
    group(
        "settings-guard",
        "Guard",
        0,
        vec![
            row_control(
                "settings-guard-stuck-row",
                "Stuck detection",
                "Pauses a run that loops — identical tool calls, repeating errors, or ping-ponging steps.",
                switch(
                    "settings-val-guard-stuck",
                    "Stuck detection",
                    s.settings.guard_stuck != Some(false),
                    set_guard_stuck_on,
                ),
            ),
            tokens_row(s),
        ],
    )
}

fn compaction_group(s: &State) -> El {
    let st = &s.settings;
    let method = method_segments(st.compaction_method.as_deref());
    let scale = snap_scale_segments(st.compaction_snap_scale);
    let vision = vision_segments(st.compaction_vision);
    group(
        "settings-compaction",
        "Compaction",
        0,
        vec![
            row_control(
                "settings-compaction-row",
                "Compaction",
                "Keeps long sessions going by shrinking old context instead of stopping at the limit.",
                switch(
                    "settings-val-compaction-enabled",
                    "Compaction",
                    st.compaction_enabled != Some(false),
                    set_compaction_enabled_on,
                ),
            ),
            segmented_block(
                "settings/compaction-method",
                "Compaction tier",
                "Auto picks the best available tier. Summary asks a model to condense history; Snap replays it as images.",
                &method,
                set_compaction_method,
            ),
            labelled_block(
                "settings-compaction-window",
                "Context window (tokens)",
                "For models whose window size isn't known. Empty = auto-detect.",
                text_field(
                    "settings-compaction-window-input",
                    &st.compaction_window,
                    "Context window in tokens",
                    "Auto-detect",
                    |stt: &mut State| &mut stt.settings.compaction_window,
                ),
            ),
            labelled_block(
                "settings-compaction-summary-model",
                "Summary model",
                "The cheap model that writes summaries and saves memory before compacting. Empty = your default model.",
                text_field(
                    "settings-compaction-summary-model-input",
                    &st.compaction_summary_model,
                    "Summary model",
                    "Default model",
                    |stt: &mut State| &mut stt.settings.compaction_summary_model,
                ),
            ),
            row_control(
                "settings-precompact-row",
                "Pre-compact summary",
                "Prepares the summary in the background just before the threshold, so compacting is instant.",
                switch(
                    "settings-val-precompact",
                    "Pre-compact summary",
                    st.compaction_precompact != Some(false),
                    set_precompact_on,
                ),
            ),
            segmented_block(
                "settings/snap-scale",
                "Snap glyph scale",
                "Snap renders history as images: 2× glyphs read more reliably for vision models but cost more image tokens.",
                &scale,
                set_snap_scale,
            ),
            segmented_block(
                "settings/vision",
                "Vision (image support)",
                "Snap needs a model that accepts images. Auto detects it from the model name.",
                &vision,
                set_vision,
            ),
        ],
    )
}

fn embeddings_group(s: &State) -> El {
    let st = &s.settings;
    group(
        "settings-embeddings",
        "Embeddings",
        0,
        vec![
            col()
                .key("settings-embeddings-intro")
                .w_full()
                .py(10.0)
                .child(wrap(
                    "settings-embeddings-intro-text",
                    "Keyword recall only until an embeddings endpoint is set. All three fields are optional.",
                )),
            labelled_block(
                "settings-embeddings-url",
                "Endpoint URL",
                "Optional OpenAI-compatible embeddings endpoint for hybrid memory search.",
                text_field(
                    "settings-embeddings-url-input",
                    &st.embeddings_url,
                    "Embeddings endpoint URL",
                    "https://api.openai.com/v1/embeddings",
                    |stt: &mut State| &mut stt.settings.embeddings_url,
                ),
            ),
            labelled_block(
                "settings-embeddings-model",
                "Embedding model",
                "The model served at that endpoint.",
                text_field(
                    "settings-embeddings-model-input",
                    &st.embeddings_model,
                    "Embedding model",
                    "text-embedding-3-small",
                    |stt: &mut State| &mut stt.settings.embeddings_model,
                ),
            ),
            labelled_block(
                "settings-embeddings-key-env",
                "API key env var",
                "Name of the environment variable holding the bearer token — only the name is stored here, never the token itself.",
                text_field(
                    "settings-embeddings-key-env-input",
                    &st.embeddings_api_key_env,
                    "API key environment variable name",
                    "OPENAI_API_KEY",
                    |stt: &mut State| &mut stt.settings.embeddings_api_key_env,
                ),
            ),
        ],
    )
}

/// General's own group: the shared editable Default-model and
/// Default-wot pills (the exact fields Basics renders, via
/// [`default_fields_block`] — same Save-gated model pick, same
/// immediate wot op), plus read-only Effort/Approval-mode values
/// (their editable controls live in Basics). Read-only values render
/// in TEXT at the Basics pill size/weight (S-C3). The global prompt
/// editor follows as its own group in `global_group`.
fn general_group(s: &State) -> El {
    let st = &s.settings;
    let values = general_default_values(
        &st.default_model.text,
        &s.models,
        st.default_effort.as_deref(),
        st.default_mode.as_deref(),
        &default_wot_value(s),
    );
    // Effort + approval mode stay read-only summaries here (indices
    // 1 and 2 of the shared display mapping); model/wot are editable
    // pills above instead of plain-text rows.
    let readonly: [(usize, &str); 2] = [
        (1, "How hard the model thinks by default."),
        (2, "How tool approvals are handled by default."),
    ];
    let mut rows = vec![
        col()
            .key("settings-general-intro")
            .w_full()
            .py(10.0)
            .child(wrap(
                "settings-general-intro-text",
                "Your defaults. The model applies on Save; the wot applies right away.",
            )),
        default_fields_block(s),
    ];
    rows.extend(readonly.iter().map(|&(i, summary)| {
        let (label, value) = &values[i];
        let value_el = text(value.clone())
            .key(format!("settings-general-value-{i}"))
            .font(body(13.5, 500.0))
            .color(c(TEXT))
            .shrink()
            .min_w(0.0)
            .truncate();
        row_control(
            &format!("settings-general-row-{i}"),
            label,
            summary,
            value_el,
        )
    }));
    rows.push(row_control(
        "settings-setup-row",
        "Setup wizard",
        "Reopen the welcome wizard to add or replace your API key, name your default wot and choose global prefs.",
        mini_pill("settings-run-setup", "Run setup again", false, run_setup_again),
    ));
    group("settings-general", "General", 0, rows)
}

/// "Run setup again": close Settings and reopen the welcome wizard so
/// anyone who skipped setup can add an API key or reconfigure without the
/// CLI.
fn run_setup_again(s: &mut State) {
    close(s);
    crate::onboarding::open(s);
}

fn global_group() -> El {
    group(
        "settings-global",
        "Global prompt",
        1,
        vec![row_control(
            "settings-global-row",
            "System prompt for every wot",
            "A user prompt added to every wot's built-in instructions (sub-agents too).",
            mini_pill(
                "settings-global-edit",
                "Edit",
                false,
                crate::wot_admin::open_global,
            ),
        )],
    )
}

/// Danger-zone pill button: red outline, quiet fill; truly disabled (no
/// role, no handler) while `enabled` is false.
pub(crate) fn wipe_pill(
    key: &str,
    label: &str,
    enabled: bool,
    filled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let mut btn = el()
        .key(key.to_string())
        .h(36.0)
        .px(16.0)
        .center()
        .radius(18.0)
        .border(1.5, c(RED))
        .fill(c(if filled && enabled { RED } else { SURFACE2 }))
        .motion(motion::SNAP);
    if enabled {
        btn = btn
            .role("button")
            .label(label.to_string())
            .hover_fill(c(if filled { RED } else { SURFACE }))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .on_press(on_press);
    }
    btn.child(
        text(label.to_string())
            .font(body(13.5, 600.0))
            .color(if enabled && filled {
                tc(Role::OnDanger)
            } else if enabled {
                c(RED)
            } else {
                c(TEXT3)
            }),
    )
}

/// The danger zone (General tab, bottom): red-outline debug card. The
/// opener only expands the inline confirm panel; the typed word arms
/// the confirm button, and Cancel sends nothing.
fn danger_group(s: &State) -> El {
    let st = &s.settings;
    let mut card = col()
        .key("settings-danger-zone")
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.5, c(RED))
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .transition(enter_snap())
        .child(
            text("Debug: delete everything".to_string())
                .key("settings-danger-title")
                .font(body(13.5, 600.0))
                .color(c(RED)),
        )
        .child(wrap("settings-danger-deleted", WIPE_DELETED_COPY))
        .child(wrap("settings-danger-kept", WIPE_KEPT_COPY));
    if st.wipe_open {
        let ready = wipe_confirm_ready(&st.wipe_text.text) && !st.wipe_busy;
        let confirm_label = if st.wipe_busy {
            "Deleting\u{2026}"
        } else {
            "Delete everything"
        };
        let mut panel = col()
            .key("settings-wipe-panel")
            .w_full()
            .gap(8.0)
            .mt(4.0)
            .transition(enter_snap())
            .child(wrap(
                "settings-wipe-explain",
                "This permanently deletes all of the above right now. Type DELETE to confirm.",
            ));
        panel = panel.child(
            text_field(
                "settings-wipe-text",
                &st.wipe_text,
                "Type DELETE to confirm",
                "DELETE",
                |stt: &mut State| &mut stt.settings.wipe_text,
            )
            .mt(2.0),
        );
        panel = panel.child(
            row()
                .key("settings-wipe-actions")
                .w_full()
                .gap(8.0)
                .mt(2.0)
                .child(wipe_pill(
                    "settings-wipe-cancel",
                    "Cancel",
                    !st.wipe_busy,
                    false,
                    cancel_wipe,
                ))
                .child(wipe_pill(
                    "settings-wipe-confirm",
                    confirm_label,
                    ready,
                    true,
                    confirm_wipe,
                )),
        );
        card = card.child(panel);
    } else {
        card = card.child(
            row()
                .key("settings-wipe-open-row")
                .w_full()
                .mt(4.0)
                .child(wipe_pill(
                    "settings-wipe-open",
                    "Delete all bots, sessions and data\u{2026}",
                    true,
                    false,
                    open_wipe,
                )),
        );
    }
    col()
        .key("settings-danger-group")
        .w_full()
        .gap(6.0)
        .transition(enter_snap())
        .child(
            text("Danger zone".to_string())
                .key("settings-danger-heading")
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(card)
}

/// Footer controls are enabled only while dirty and not mid-save (S-B2):
/// clean (or saving) renders them truly disabled — no button role, no
/// press handler, no hover/press feedback — in the dimmed token colours.
fn footer_enabled(dirty: bool, saving: bool) -> bool {
    dirty && !saving
}

/// Fixed-width Save pill: TEXT fill while dirty, pulsing "Saving…" label
/// while the synchronous save runs, truly disabled SURFACE2 once clean —
/// one 104px slot so the state changes never shift the footer layout.
fn save_pill(s: &State, dirty: bool) -> El {
    let state = if s.settings.saving {
        "saving"
    } else if dirty {
        "dirty"
    } else {
        "saved"
    };
    let (fill, label_colour, label, border): (&str, &str, &str, Option<&str>) = match state {
        "saving" => (BUBBLE_BOT, TEXT, "Saving\u{2026}", Some(BORDER3)),
        "saved" => (SURFACE2, TEXT3, "Save", None),
        _ => (TEXT, APP_BG, "Save", None),
    };
    // Truly disabled when clean or saving (S-B2): button role, press
    // scale/motion and the press handler exist only while dirty.
    let enabled = footer_enabled(dirty, s.settings.saving);
    let mut btn = el()
        .key("settings-save")
        .w(104.0)
        .h(36.0)
        .center()
        .radius(18.0)
        .fill(c(fill))
        .motion(motion::SNAP);
    if enabled {
        btn = btn
            .role("button")
            .label("Save".to_string())
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .on_press(save_flow);
    }
    if let Some(b) = border {
        btn = btn.border(1.0, c(b));
    }
    let mut label_el = text(label.to_string())
        .font(body(13.5, 600.0))
        .color(c(label_colour));
    if state == "saving" && crate::ambient_animations() {
        label_el = label_el.looping(LoopSpec::opacity(1.2, 0.0, 0.35, 1.0).fps(30.0));
    }
    btn.child(label_el)
}

fn footer(s: &State, dirty: bool) -> El {
    let st = &s.settings;
    let (status_text, status_colour, show_check): (String, &str, bool) = if st.saving {
        ("Saving\u{2026}".to_string(), TEXT2, false)
    } else if !st.status.is_empty() {
        (
            st.status.clone(),
            if st.status_error { RED } else { TEXT2 },
            false,
        )
    } else if dirty {
        ("Unsaved changes".to_string(), TEXT2, false)
    } else if st.saved_flash {
        ("Saved".to_string(), TEXT2, true)
    } else {
        ("No unsaved changes".to_string(), TEXT3, false)
    };
    let mut status_row = row()
        .key("settings-savebar-status-row")
        .w_full()
        .center_y()
        .gap(6.0);
    if show_check {
        status_row = status_row.child(check_icon("settings-savebar-status-check", TEXT2));
    }
    status_row = status_row.child(
        text(status_text)
            .key("settings-savebar-status")
            .font(body(13.0, 500.0))
            .color(c(status_colour))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate(),
    );
    // Truly disabled when clean or saving (S-B2): no button role, press
    // handler, hover fill or press motion; dimmed BORDER hairline + TEXT3
    // label. Dirty keeps the exact round-7 quiet button.
    let revert_enabled = footer_enabled(dirty, st.saving);
    let mut revert = el()
        .key("settings-revert")
        .h(36.0)
        .px(16.0)
        .center()
        .radius(18.0)
        .border(1.0, c(if revert_enabled { BORDER2 } else { BORDER }));
    if revert_enabled {
        revert = revert
            .role("button")
            .label("Revert".to_string())
            .hover_fill(c(SURFACE2))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(revert_settings);
    }
    let revert = revert.child(
        text("Revert".to_string())
            .font(body(13.5, 500.0))
            .color(c(if revert_enabled { TEXT2 } else { TEXT3 })),
    );
    col()
        .key("settings-savebar")
        .w_full()
        .shrink()
        .child(hairline("settings-savebar-rule"))
        .child(
            row()
                .key("settings-savebar-row")
                .w_full()
                .max_w(720.0)
                .px(24.0)
                .py(10.0)
                .center_y()
                .gap(12.0)
                .child(
                    col()
                        .key("settings-savebar-status-wrap")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(status_row),
                )
                .child(revert)
                .child(save_pill(s, dirty)),
        )
}

// ---------------------------------------------------------------- page

fn page_view(s: &State, dest: RailDest, pane_w: f32) -> El {
    match dest {
        RailDest::Memory => library::memory_view(s),
        RailDest::Skills => library::skills_view(s),
        RailDest::Mcp => mcp_page::view(s),
        RailDest::Jobs => jobs_page::view(s, pane_w),
        RailDest::Secrets => secrets_page::view(s),
        RailDest::Phones => phones_page::view(s),
        RailDest::Updates => updates_page::view(s),
        _ => el().key("settings-page-empty"),
    }
}

/// Rail and pane of the Settings modal; as a shell page (`ShellState::page`)
/// only the pane, whose back button returns to the chat.
pub(crate) fn view(s: &State, pane_w: f32) -> El {
    let in_shell = s.shell.page;
    let rail_sel = rail_selected_dest(s);
    let rail_items: [(&str, &str, RailDest); 8] = [
        ("settings-rail-general", "gear", RailDest::General),
        ("settings-rail-appearance", "palette", RailDest::Appearance),
        ("settings-rail-wots", "user", RailDest::Wots),
        ("settings-rail-basics", "sliders", RailDest::Basics),
        ("settings-rail-learning", "book", RailDest::Learning),
        ("settings-rail-guard", "shield", RailDest::Guard),
        ("settings-rail-compaction", "stack", RailDest::Compaction),
        ("settings-rail-embeddings", "dots", RailDest::Embeddings),
    ];
    let mut rail = col()
        .key("settings-rail")
        .w(200.0)
        .h_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .fill(c(SIDEBAR_BG))
        .px(12.0)
        .pt(20.0)
        .pb(8.0)
        .gap(2.0);
    for (key, kind, dest) in rail_items.iter() {
        rail = rail.child(rail_item(key, kind, dest.label(), *dest, *dest == rail_sel));
    }
    rail = rail
        .child(
            hairline_el("settings-rail-pages-div", BORDER)
                .mt(10.0)
                .mb(8.0),
        )
        .child(
            text("Pages".to_string())
                .key("settings-rail-pages-caption")
                .font(body(11.5, 600.0))
                .color(c(TEXT3))
                .px(10.0)
                .pb(4.0),
        );
    for (key, icon, label, dest) in RAIL_PAGE_LINKS {
        rail = rail.child(rail_link(key, icon, label, dest, dest == rail_sel));
    }

    let page_active = rail_sel.is_page();
    let title = if page_active {
        rail_sel.label()
    } else {
        "Settings"
    };
    let mut header = row().key("settings-header").w_full().center_y().gap(8.0);
    if page_active {
        header = header.child(
            el().key("settings-back")
                .role("button")
                .label(
                    if in_shell {
                        "Back to chat"
                    } else {
                        "Back to settings"
                    }
                    .to_string(),
                )
                .help(if in_shell {
                    "Back to chat"
                } else {
                    "Back to settings"
                })
                .size(30.0, 30.0)
                .center()
                .radius(15.0)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .shrink()
                .on_press(move |st: &mut State| {
                    if in_shell {
                        close(st);
                    } else {
                        back_to_settings(st);
                    }
                })
                .child(icons::icon(
                    "settings-back-icon",
                    icons::Icon::ChevronLeft,
                    16.0,
                    c(TEXT2),
                )),
        );
    }
    let mut header = header
        .child(
            text(title.to_string())
                .key("settings-title")
                .font(body(24.0, 600.0))
                .color(c(TEXT))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            el().key("settings-header-spacer")
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    if !in_shell {
        header = header.child(
            el().key("settings-close")
                .role("button")
                .label("Close settings".to_string())
                .size(32.0, 32.0)
                .center()
                .radius(16.0)
                .fill(c(SURFACE2))
                .border(1.0, c(BORDER2))
                .hover_fill(c(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(|st: &mut State| close(st))
                .child(icons::icon(
                    "settings-close-icon",
                    icons::Icon::X,
                    14.0,
                    c(TEXT2),
                )),
        );
    }

    let pane = if page_active {
        // Product pages render in the pane below the header at full usable
        // width (never squeezed by the 720 px settings-group column); the
        // page roots carry their own 24 px horizontal gutter.
        col()
            .key("settings-pane")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(
                col()
                    .key("settings-scroll")
                    .w_full()
                    .grow(1.0)
                    .shrink()
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .scroll_edge_fade(16.0)
                    .child(
                        col()
                            .key("settings-page-scroll")
                            .w_full()
                            .px(24.0)
                            .pt(16.0)
                            .pb(16.0)
                            .child(header),
                    )
                    .child(page_view(s, rail_sel, pane_w)),
            )
    } else {
        // Filter mode: the selected rail item's group fills the one scroll.
        let mut inner = col()
            .key("settings-inner")
            .w_full()
            .max_w(720.0)
            .px(24.0)
            .pt(16.0)
            .pb(16.0)
            .child(header)
            .child(
                text(if rail_sel == RailDest::Appearance {
                    crate::desktop_config_path().display().to_string()
                } else {
                    settings_path().display().to_string()
                })
                .key("settings-path")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .truncate()
                .mt(4.0),
            );
        // General shows its own content (shared model/wot controls +
        // read-only effort/approval values + Global prompt); Basics holds
        // the same model/wot fields plus editable effort/approval. No
        // *group* renders under two destinations.
        for gid in rail_groups(rail_sel.label()).iter() {
            inner = match *gid {
                "appearance" => inner.child(appearance_page::view(s, pane_w).mt(16.0)),
                "learning" => inner.child(learning_group(s).mt(16.0)),
                "guard" => inner.child(guard_group(s).mt(16.0)),
                "compaction" => inner.child(compaction_group(s).mt(16.0)),
                "embeddings" => inner.child(embeddings_group(s).mt(16.0)),
                "basics" => inner.child(basics_group(s).mt(16.0)),
                "wots" => inner.child(crate::wots_page::view(s).mt(16.0)),
                // General: defaults summary, the Global prompt editor, then
                // the danger zone at the very bottom.
                _ => inner
                    .child(general_group(s).mt(16.0))
                    .child(global_group().mt(20.0))
                    .child(danger_group(s).mt(20.0)),
            };
        }

        let dirty = is_dirty(s);
        let pane = col()
            .key("settings-pane")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(
                col()
                    .key("settings-scroll")
                    .w_full()
                    .grow(1.0)
                    .shrink()
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .scroll_edge_fade(16.0)
                    .child(inner),
            );
        // The Wots page saves personas with its own bar; the settings.json
        // bar only stays there while it still has unsaved changes or an
        // action status (Make default / deleted feedback) to show.
        if matches!(rail_sel, RailDest::Wots | RailDest::Appearance)
            && !dirty
            && s.settings.status.is_empty()
        {
            pane
        } else {
            pane.child(footer(s, dirty))
        }
    };

    if in_shell {
        return pane.h_full().on_escape(|st: &mut State, _tx| {
            if !close_dropdowns(st) {
                close(st);
            }
        });
    }
    row()
        .key("settings-page")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(rail)
        .child(
            el().key("settings-rail-divider")
                .w(1.0)
                .h_full()
                .fill(c(BORDER)),
        )
        .child(pane)
}

/// The Settings card centres right of the icon rail, so the rail (and its
/// gear) stays uncovered while the scrim still covers it.
pub(crate) const MODAL_LEFT_OFFSET: f32 = crate::shell::RAIL_W;
/// Docked routines rail + its divider and the surface's margin, when open.
pub(crate) const DOCKED_RAIL_SPACE: f32 = 301.0 + crate::shell::INSET;
/// Below this window width the modal leaves the rail uncovered only at
/// the cost of a crushed pane, so it uses the full window instead.
const MODAL_SIDEBAR_MIN_W: f32 = 1200.0;

/// Left offset reserved for the Settings modal: keep the rail uncovered
/// at normal widths, but use the whole window below ~1200px so the modal
/// card and its pane stay usable at the 900x600 minimum.
pub(crate) fn modal_left_offset(win_w: f32) -> f32 {
    if win_w >= MODAL_SIDEBAR_MIN_W {
        MODAL_LEFT_OFFSET
    } else {
        0.0
    }
}

/// Settings as a floating modal card centred right of the icon rail; same rail, pane and pinned save bar as before.
pub(crate) fn modal_view(s: &State, win_w: f32, win_h: f32) -> El {
    let left_offset = modal_left_offset(win_w);
    let right_reserve = if left_offset > 0.0 && s.jobs.rail_open {
        DOCKED_RAIL_SPACE
    } else {
        0.0
    };
    let avail_w = (win_w - left_offset - right_reserve).max(320.0);
    let card_w = (avail_w - 48.0).clamp(320.0, 1120.0);
    let card_h = (win_h - 64.0).max(320.0);
    col()
        .key("settings-modal-card")
        .w(card_w)
        .h(card_h)
        .radius(20.0)
        .fill(c(APP_BG))
        .border(1.0, c(BORDER2))
        .shadow(12.0, 40.0, c("#00000088"))
        .clip_rounded(20.0)
        .motion(motion::MORPH)
        .transition(enter_card())
        .enter_in_instant()
        .modal(true, |st: &mut State| close(st))
        .on_key_preview(modal_escape_key)
        .child(view(s, card_w - 201.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settle(r: &mut rune::Runtime<State>, frames: usize) {
        for _ in 0..frames {
            r.frame(1.0 / 60.0);
        }
    }

    fn tap(r: &mut rune::Runtime<State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        settle(r, 4);
    }

    fn rect_of(r: &rune::Runtime<State>, key: &str) -> [f32; 4] {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .map(|e| e.rect)
            .unwrap_or_else(|| panic!("element {key} present"))
    }

    fn element_text(r: &rune::Runtime<State>, key: &str) -> Option<String> {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .and_then(|e| e.text)
    }

    fn rt_with(s: State, size: (f32, f32)) -> rune::Runtime<State> {
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            size,
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r
    }

    fn many_models(n: usize) -> Vec<ModelEntry> {
        (0..n)
            .map(|i| ModelEntry {
                id: format!("model-{i:02}"),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn clean_reopen_reloads_saved_values_while_dirty_draft_survives() {
        let mut s = crate::demo_state();
        let saved = json!({ "default_model": "saved-model" });
        let on_disk = json!({ "default_model": "disk-model" });
        reload_saved_defaults_from_doc(&mut s, &saved);
        assert_eq!(s.settings.default_model.text, "saved-model");

        // Edit a field, then close and reopen: the dirty draft stays.
        s.settings.default_model.text = "draft-model".to_string();
        assert!(is_dirty(&s));
        close(&mut s);
        on_open_with(&mut s, |st| reload_saved_defaults_from_doc(st, &on_disk));
        assert_eq!(
            s.settings.default_model.text, "draft-model",
            "dirty draft survives reopen instead of being reloaded"
        );
        assert!(is_dirty(&s), "draft stays dirty so Save/Revert still work");

        // Revert restores the loaded document and clears dirty.
        revert_settings(&mut s);
        assert_eq!(s.settings.default_model.text, "saved-model");
        assert!(!is_dirty(&s));

        // A clean close/reopen reloads the saved file.
        on_open_with(&mut s, |st| reload_saved_defaults_from_doc(st, &on_disk));
        assert_eq!(s.settings.default_model.text, "disk-model");
        assert_eq!(s.settings.doc["default_model"], json!("disk-model"));

        // open/toggle/open_at only flip visibility/rail; none touch the draft.
        s.settings.default_model.text = "next-draft".to_string();
        open(&mut s);
        assert_eq!(s.settings.default_model.text, "next-draft");
        toggle(&mut s);
        assert!(!s.settings_open, "toggle closes an open Settings modal");
        assert_eq!(s.settings.default_model.text, "next-draft");
        toggle(&mut s);
        assert!(s.settings_open, "toggle reopens Settings");
        assert_eq!(s.settings.default_model.text, "next-draft");
        close(&mut s);
        open_at(&mut s, RailDest::Basics);
        assert_eq!(s.settings.default_model.text, "next-draft");
        assert_eq!(selected_dest(&s), RailDest::Basics);
    }

    #[test]
    fn dirty_settings_draft_survives_x_escape_and_backdrop_reopen() {
        let mut r = rt_with(crate::demo_state(), (1280.0, 800.0));
        r.frame(0.0);
        settle(&mut r, 4);

        // Open via the sidebar gear, then edit an unsaved field.
        tap(&mut r, "settings-btn");
        settle(&mut r, 10);
        assert!(r.state.settings_open, "gear opens Settings");
        r.update(|s, _| {
            s.settings.default_model.text = "draft-model".to_string();
        });
        settle(&mut r, 4);
        assert!(is_dirty(&r.state), "edited field is dirty");

        // Close via X; then reopen keeps the draft.
        tap(&mut r, "settings-close");
        assert!(!r.state.settings_open, "X closes Settings");
        assert_eq!(r.state.settings.default_model.text, "draft-model");
        settle(&mut r, 4);
        tap(&mut r, "settings-btn");
        settle(&mut r, 10);
        assert!(r.state.settings_open, "gear reopens Settings");
        assert_eq!(
            r.state.settings.default_model.text, "draft-model",
            "dirty draft survives close -> reopen (X)"
        );

        // Escape dismisses the modal; open() keeps the draft on reopen.
        r.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::default(),
        });
        settle(&mut r, 4);
        assert!(!r.state.settings_open, "Escape closes Settings");
        assert_eq!(r.state.settings.default_model.text, "draft-model");
        r.update(|s, _| open(s));
        settle(&mut r, 10);
        assert!(r.state.settings_open, "open() reopens Settings");
        assert_eq!(
            r.state.settings.default_model.text, "draft-model",
            "dirty draft survives close -> reopen (Escape)"
        );

        // Backdrop press dismisses; toggle() keeps the draft on reopen.
        r.pointer_down(6.0, 6.0);
        r.pointer_up(6.0, 6.0);
        settle(&mut r, 4);
        assert!(!r.state.settings_open, "backdrop press closes Settings");
        assert_eq!(r.state.settings.default_model.text, "draft-model");
        r.update(|s, _| toggle(s));
        settle(&mut r, 10);
        assert!(r.state.settings_open, "toggle() reopens Settings");
        assert_eq!(
            r.state.settings.default_model.text, "draft-model",
            "dirty draft survives close -> reopen (backdrop)"
        );
    }

    #[test]
    fn long_dropdown_menu_is_height_capped_and_scrolls() {
        let mut s = crate::demo_state();
        s.settings_open = true;
        s.last_settings_open = true;
        s.models = many_models(40);
        s.settings.default_model.text = "model-00".to_string();
        let mut r = rt_with(s, (1280.0, 800.0));
        r.frame(0.0);
        settle(&mut r, 4);

        tap(&mut r, "settings-val-model");
        assert!(
            r.state.expanded.contains(MODEL_MENU_OPEN),
            "model dropdown opens"
        );
        let menu = rect_of(&r, "settings-model-menu");
        assert!(
            menu[3] <= 300.0,
            "long model menu stays capped, height {}: {menu:?}",
            menu[3]
        );
        let list = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("settings-model-menu/list") && !e.exiting)
            .expect("model menu options list mounted");
        assert!(
            list.scroll_axes[1],
            "model menu options scroll vertically: {:?}",
            list.scroll_axes
        );
        assert!(
            list.rect[3] <= DROPDOWN_MENU_LIST_MAX_H + 0.5,
            "option list height bounded: {:?}",
            list.rect
        );
        assert!(
            r.elements()
                .into_iter()
                .any(|e| { e.key.as_deref() == Some("settings-model-menu/opt-39") && !e.exiting }),
            "all options stay built for scrolling"
        );
        // The pinned Save bar stays visible inside the window.
        let bar = rect_of(&r, "settings-savebar");
        assert!(
            bar[1] >= 0.0 && bar[1] + bar[3] <= 800.0 + 0.5,
            "save bar remains reachable: {bar:?}"
        );
    }

    #[test]
    fn cli_model_menu_is_capped_and_rail_switch_closes_it() {
        let mut s = crate::demo_state();
        s.settings_open = true;
        s.last_settings_open = true;
        s.settings.provider = Some("claude-code".to_string());
        s.providers = vec![ProviderEntry {
            id: "claude-code".to_string(),
            name: "Claude Code".to_string(),
            kind: "agent".to_string(),
            installed: true,
            ready: true,
            status: "authenticated".to_string(),
            models: (0..40)
                .map(|i| ModelEntry {
                    id: format!("claude-model-{i:02}"),
                    provider: Some("claude-code".to_string()),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }];
        s.settings.claude_code_model.text = "claude-model-00".to_string();
        let mut r = rt_with(s, (1280.0, 800.0));
        r.frame(0.0);
        settle(&mut r, 4);

        tap(&mut r, "settings-val-claude-code-model");
        assert!(
            r.state.expanded.contains(CLI_MODEL_MENU_OPEN),
            "CLI model dropdown opens"
        );
        let menu = rect_of(&r, "settings-claude-code-model-menu");
        assert!(
            menu[3] <= 300.5,
            "long CLI model menu stays capped, height {}: {menu:?}",
            menu[3]
        );
        let list = r
            .elements()
            .into_iter()
            .find(|e| {
                e.key.as_deref() == Some("settings-claude-code-model-menu/list") && !e.exiting
            })
            .expect("CLI model menu options list mounted");
        assert!(
            list.scroll_axes[1],
            "CLI model menu options scroll vertically: {:?}",
            list.scroll_axes
        );
        assert!(
            list.rect[3] <= DROPDOWN_MENU_LIST_MAX_H + 0.5,
            "CLI option list height bounded: {:?}",
            list.rect
        );

        // Switching rail destination closes the CLI menu and unmounts it.
        tap(&mut r, "settings-rail-basics");
        assert_eq!(selected_dest(&r.state), RailDest::Basics);
        assert!(
            !r.state.expanded.contains(CLI_MODEL_MENU_OPEN),
            "rail switch closes CLI model menu"
        );
        assert!(
            r.find("settings-claude-code-model-menu").is_none(),
            "CLI menu unmounted after rail switch"
        );
    }

    #[test]
    fn select_dest_closes_every_dropdown_key() {
        let keys = [
            MODEL_MENU_OPEN,
            WOT_MENU_OPEN,
            EFFORT_MENU_OPEN,
            WEB_SEARCH_MENU_OPEN,
            CLI_MODEL_MENU_OPEN,
        ];
        let mut s = crate::demo_state();
        for key in keys {
            s.expanded.insert(key.to_string());
        }
        select_dest(&mut s, RailDest::General);
        for key in keys {
            assert!(!s.expanded.contains(key), "{key} must close on rail switch");
        }
    }

    #[test]
    fn run_setup_again_closes_settings_and_opens_onboarding() {
        let mut r = rt_with(crate::demo_state(), (1400.0, 1100.0));
        r.frame(0.0);
        settle(&mut r, 4);
        tap(&mut r, "settings-btn");
        settle(&mut r, 10);
        assert!(r.state.settings_open, "Settings opens on General");
        assert!(!r.state.onboarding.active, "wizard closed initially");
        let setup = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("settings-run-setup") && !e.exiting)
            .expect("Run setup again button in General");
        assert_eq!(
            setup.label.as_deref(),
            Some("Run setup again"),
            "button label"
        );
        tap(&mut r, "settings-run-setup");
        settle(&mut r, 6);
        assert!(!r.state.settings_open, "Run setup again closes Settings");
        assert!(
            r.state.onboarding.active,
            "Run setup again starts onboarding"
        );
        assert_eq!(r.state.onboarding.step, 0, "wizard starts at step one");
        assert!(
            r.find("settings-modal-card").is_none(),
            "Settings modal unmounted"
        );
    }

    #[test]
    fn wots_shows_action_status_and_hides_clean_footer() {
        fn wots_state() -> State {
            let mut s = crate::demo_state();
            s.settings_open = true;
            s.last_settings_open = true;
            s.expanded.retain(|k| !k.starts_with("settings-rail/sel/"));
            s.expanded.insert("settings-rail/sel/Wots".to_string());
            s
        }

        // Clean Wots: the settings.json footer stays hidden as before.
        let mut r = rt_with(wots_state(), (1280.0, 800.0));
        r.frame(0.0);
        settle(&mut r, 4);
        assert!(r.find("wots-page").is_some(), "Wots pane mounted");
        assert!(r.state.settings.status.is_empty());
        assert!(
            r.find("settings-savebar").is_none(),
            "clean Wots hides the settings footer"
        );

        // Failed Make default offline: status error must be visible on Wots.
        let mut s = wots_state();
        pick_wot(&mut s, "data-bot");
        assert!(
            s.settings.status_error,
            "offline Make default reports error"
        );
        let msg = s.settings.status.clone();
        assert!(msg.contains("Couldn't reach wotd"), "status: {msg}");
        let mut r = rt_with(s, (1280.0, 800.0));
        r.frame(0.0);
        settle(&mut r, 4);
        assert!(r.find("wots-page").is_some(), "Wots pane mounted");
        assert!(
            r.find("settings-savebar").is_some(),
            "status keeps the footer visible on Wots"
        );
        assert_eq!(
            element_text(&r, "settings-savebar-status"),
            Some(msg),
            "Wots shows the settings action status inline"
        );
    }

    #[test]
    fn apply_preserves_unknown_keys_and_drops_unset() {
        let doc = json!({
            "future_flag": true,
            "default_bot": "ops",
            "global_prompt": "always be brief",
            "default_model": "old-model",
            "default_effort": "high",
            "guard": { "stuck": false, "future_guard_key": 1 },
            "embeddings": { "url": "https://example.test/v1/embeddings" }
        });
        let f = SettingsFields {
            default_model: "kimi-k3".to_string(),
            ..SettingsFields::default()
        };
        let out = apply_to_doc(&doc, &f);

        // Unknown and other-surfaces' keys survive untouched.
        assert_eq!(out["future_flag"], json!(true));
        assert_eq!(out["default_bot"], json!("ops"));
        assert_eq!(out["global_prompt"], json!("always be brief"));
        // Known key is patched.
        assert_eq!(out["default_model"], json!("kimi-k3"));
        // Unset options delete their keys.
        assert!(out.get("default_effort").is_none());
        assert!(out.get("passive_learning").is_none());
        // Nested: known key dropped, unknown nested key kept.
        assert_eq!(out["guard"], json!({ "future_guard_key": 1 }));
        // Nested object emptied by clearing drops the whole key.
        assert!(out.get("embeddings").is_none());
        assert!(out.get("compaction").is_none());
    }

    #[test]
    fn apply_writes_known_values_and_clears_text() {
        let f = SettingsFields {
            default_model: "  glm-5.4  ".to_string(),
            provider: Some("claude-code".to_string()),
            claude_code_model: "opus".to_string(),
            opencode_model: "opencode-go/kimi-k3".to_string(),
            omp_model: "anthropic/claude-sonnet-5-5".to_string(),
            agents_off: ["opencode".to_string()].into(),
            default_effort: Some("low".to_string()),
            default_mode: Some("yolo".to_string()),
            passive_learning: Some(false),
            guard_stuck: Some(false),
            guard_max_run_tokens: Some(5000),
            compaction_enabled: Some(false),
            compaction_method: Some("snap".to_string()),
            compaction_window: Some(128_000),
            compaction_summary_model: "cheap-model".to_string(),
            compaction_precompact: Some(false),
            compaction_snap_scale: Some(1),
            compaction_vision: Some(true),
            embeddings_url: "http://127.0.0.1:11434/v1/embeddings".to_string(),
            embeddings_model: "nomic-embed-text".to_string(),
            embeddings_api_key_env: "OLLAMA_KEY".to_string(),
            web_search_provider: Some("exa".to_string()),
            web_search_secret: "EXA_KEY".to_string(),
            web_search_searxng_endpoint: "http://127.0.0.1:8888".to_string(),
        };
        let out = apply_to_doc(&json!({}), &f);
        assert_eq!(out["default_model"], json!("glm-5.4")); // trimmed
        assert_eq!(out["provider"], json!("claude-code"));
        assert_eq!(out["claude_code_model"], json!("opus"));
        assert_eq!(out["opencode_model"], json!("opencode-go/kimi-k3"));
        assert_eq!(out["omp_model"], json!("anthropic/claude-sonnet-5-5"));
        assert_eq!(out["default_effort"], json!("low"));
        assert_eq!(out["default_mode"], json!("yolo"));
        assert_eq!(out["passive_learning"], json!(false));
        assert_eq!(out["guard"]["stuck"], json!(false));
        assert_eq!(out["guard"]["max_run_tokens"], json!(5000));
        assert_eq!(out["compaction"]["method"], json!("snap"));
        assert_eq!(out["compaction"]["window"], json!(128_000));
        assert_eq!(out["compaction"]["vision"], json!(true));
        assert_eq!(out["compaction"]["snap_scale"], json!(1));
        assert_eq!(out["embeddings"]["api_key_env"], json!("OLLAMA_KEY"));
        assert_eq!(out["web_search"]["provider"], json!("exa"));
        assert_eq!(out["web_search"]["secret"], json!("EXA_KEY"));
        assert_eq!(
            out["web_search"]["searxng_endpoint"],
            json!("http://127.0.0.1:8888")
        );
        assert_eq!(out["agents"], json!({"opencode": {"enabled": false}}));
        // A custom executable path survives turning the agent off and on.
        let with_path = json!({"agents": {"omp": {"path": "/x/omp", "enabled": false}}});
        assert_eq!(
            fields_from_doc(&with_path).agents_off,
            ["omp".to_string()].into()
        );
        assert_eq!(
            apply_to_doc(&with_path, &SettingsFields::default()),
            json!({"agents": {"omp": {"path": "/x/omp"}}})
        );
        // The daemon-owned key is never invented by a save.
        assert!(out.get("default_bot").is_none());

        // Empty/whitespace text clears keys, and an emptied document is `{}`.
        let cleared = apply_to_doc(&out, &SettingsFields::default());
        assert_eq!(cleared, json!({}));
    }

    #[test]
    fn fields_from_doc_maps_values_and_defaults() {
        // Empty document = the documented built-in defaults.
        let empty = fields_from_doc(&json!({}));
        assert_eq!(empty, SettingsFields::default());
        assert_eq!(empty.default_effort, None); // auto
        assert_eq!(empty.default_mode, None); // ask

        let f = fields_from_doc(&json!({
            "default_model": "kimi-k2",
            "provider": "claude",
            "claude_code_model": "opus",
            "opencode_model": "opencode-go/kimi-k3",
            "default_effort": "high",
            "default_mode": "auto",
            "passive_learning": false,
            "guard": { "stuck": false, "max_run_tokens": 42 },
            "compaction": {
                "enabled": false, "method": "summary", "window": 32000,
                "summary_model": "mini", "precompact": false,
                "snap_scale": 1, "vision": false
            },
            "embeddings": { "url": "u", "model": "m", "api_key_env": "KEY" },
            "web_search": { "provider": "tavily", "secret": "TAV_KEY", "searxng_endpoint": "https://searx.example" }
        }));
        assert_eq!(f.default_model, "kimi-k2");
        assert_eq!(f.provider.as_deref(), Some("claude-code"));
        assert_eq!(f.claude_code_model, "opus");
        assert_eq!(f.opencode_model, "opencode-go/kimi-k3");
        assert_eq!(f.default_effort.as_deref(), Some("high"));
        assert_eq!(f.default_mode.as_deref(), Some("auto"));
        assert_eq!(f.passive_learning, Some(false));
        assert_eq!(f.guard_stuck, Some(false));
        assert_eq!(f.guard_max_run_tokens, Some(42));
        assert_eq!(f.compaction_enabled, Some(false));
        assert_eq!(f.compaction_method.as_deref(), Some("summary"));
        assert_eq!(f.compaction_window, Some(32_000));
        assert_eq!(f.compaction_summary_model, "mini");
        assert_eq!(f.compaction_precompact, Some(false));
        assert_eq!(f.compaction_snap_scale, Some(1));
        assert_eq!(f.compaction_vision, Some(false));
        assert_eq!(f.embeddings_url, "u");
        assert_eq!(f.embeddings_api_key_env, "KEY");
        assert_eq!(f.web_search_provider.as_deref(), Some("tavily"));
        assert_eq!(f.web_search_secret, "TAV_KEY");
        assert_eq!(f.web_search_searxng_endpoint, "https://searx.example");

        // Unrecognised enum values fall back to unset instead of panicking.
        let weird = fields_from_doc(&json!({
            "provider": "mystery",
            "default_effort": "xlarge",
            "default_mode": "sometimes",
            "compaction": { "method": "teleport", "snap_scale": 9 }
        }));
        assert_eq!(weird.provider, None);
        assert_eq!(weird.default_effort, None);
        assert_eq!(weird.default_mode, None);
        assert_eq!(weird.compaction_method, None);
        assert_eq!(weird.compaction_snap_scale, None);
    }

    #[test]
    fn numeric_text_parsing() {
        assert_eq!(parse_opt_u64("", "N"), Ok(None));
        assert_eq!(parse_opt_u64("  ", "N"), Ok(None));
        assert_eq!(parse_opt_u64(" 5000 ", "N"), Ok(Some(5000)));
        assert!(parse_opt_u64("12k", "N").is_err());
        assert!(parse_opt_u64("-3", "N").is_err());
    }

    #[test]
    fn tokens_parse_and_format() {
        // Comma-grouped display parses back to the same number (S23).
        assert_eq!(parse_tokens(""), Ok(None));
        assert_eq!(parse_tokens("  "), Ok(None));
        assert_eq!(parse_tokens("120000"), Ok(Some(120_000)));
        assert_eq!(parse_tokens("120,000"), Ok(Some(120_000)));
        assert_eq!(parse_tokens(" 1,234,567 "), Ok(Some(1_234_567)));
        assert!(parse_tokens("12k").is_err());
        assert!(parse_tokens("-3").is_err());
        assert!(parse_tokens("1.5").is_err());

        assert_eq!(format_tokens(0), "0");
        assert_eq!(format_tokens(999), "999");
        assert_eq!(format_tokens(1000), "1,000");
        assert_eq!(format_tokens(120_000), "120,000");
        assert_eq!(format_tokens(1_234_567), "1,234,567");
        for n in [0u64, 42, 1000, 120_000, 9_999_999] {
            assert_eq!(parse_tokens(&format_tokens(n)), Ok(Some(n)));
        }
        assert_eq!(format_opt_tokens(None), "");
        assert_eq!(format_opt_tokens(Some(120_000)), "120,000");
    }

    #[test]
    fn segmented_mappings_have_exactly_one_active() {
        fn active<'a>(segs: &[(&'a str, &'a str, bool)]) -> Vec<&'a str> {
            segs.iter()
                .filter(|(_, _, a)| *a)
                .map(|(v, _, _)| *v)
                .collect()
        }
        // Unset = the documented built-in default segment.
        assert_eq!(active(&mode_segments(None)), ["ask"]);
        assert_eq!(active(&mode_segments(Some("ask"))), ["ask"]);
        assert_eq!(active(&mode_segments(Some("auto"))), ["auto"]);
        assert_eq!(active(&mode_segments(Some("yolo"))), ["yolo"]);
        assert_eq!(active(&method_segments(None)), ["auto"]);
        assert_eq!(active(&method_segments(Some("summary"))), ["summary"]);
        assert_eq!(active(&method_segments(Some("snap"))), ["snap"]);
        assert_eq!(active(&vision_segments(None)), ["auto"]);
        assert_eq!(active(&vision_segments(Some(true))), ["on"]);
        assert_eq!(active(&vision_segments(Some(false))), ["off"]);
        assert_eq!(active(&snap_scale_segments(None)), ["2"]);
        assert_eq!(active(&snap_scale_segments(Some(1))), ["1"]);
        assert_eq!(active(&snap_scale_segments(Some(2))), ["2"]);
    }

    #[test]
    fn model_options_keep_current_and_fallbacks() {
        // Empty daemon list (`State.models` today): current + fallbacks.
        assert_eq!(model_options("", &[]), ["kimi-k3", "deepseek-v4.1-flash"]);
        assert_eq!(
            model_options("custom-model", &[]),
            ["custom-model", "kimi-k3", "deepseek-v4.1-flash"]
        );
        assert_eq!(
            model_options("kimi-k3", &[]),
            ["kimi-k3", "deepseek-v4.1-flash"]
        );
        // A real daemon list wins and replaces the fallbacks; the current
        // custom value still leads so it stays selectable.
        let known: Vec<ModelEntry> = ["glm-5.4", "kimi-k3"]
            .iter()
            .map(|id| ModelEntry {
                id: id.to_string(),
                ..Default::default()
            })
            .collect();
        assert_eq!(
            model_options("custom-model", &known),
            ["custom-model", "glm-5.4", "kimi-k3"]
        );
        assert_eq!(model_options("", &known), ["glm-5.4", "kimi-k3"]);
        assert_eq!(model_display(""), "kimi-k3");
        assert_eq!(model_display("custom-model"), "custom-model");
    }

    #[test]
    fn rail_groups_are_disjoint_and_general_is_its_own() {
        // S-B5: every destination owns distinct groups; General never
        // renders the Basics group (and vice versa).
        let mut seen: Vec<&'static str> = Vec::new();
        for label in SETTINGS_RAIL_LABELS {
            for gid in rail_groups(label) {
                assert!(!seen.contains(gid), "{gid} rendered by two rail sections");
                seen.push(gid);
            }
        }
        assert_eq!(rail_groups("General"), &["general"]);
        assert_eq!(rail_groups("Basics"), &["basics"]);
        assert!(!rail_groups("General").contains(&"basics"));
        assert!(!rail_groups("Basics").contains(&"general"));
        // Unknown destinations fall back to General, like `rail_selected`.
        assert_eq!(rail_groups("Nope"), &["general"]);
    }

    #[test]
    fn provider_rows_status_and_auto_models() {
        let entry =
            |id: &str, status: &str, detail: &str, ready: bool, models: &[&str]| ProviderEntry {
                off: false,
                id: id.to_string(),
                name: id.to_string(),
                kind: "agent".to_string(),
                installed: ready,
                ready,
                selected: false,
                version: Some("1.2.3".to_string()),
                status: status.to_string(),
                detail: detail.to_string(),
                models: models
                    .iter()
                    .map(|m| ModelEntry {
                        id: (*m).to_string(),
                        provider: Some(id.to_string()),
                        has_metadata: true,
                        ..Default::default()
                    })
                    .collect(),
            };
        let claude = entry(
            "claude-code",
            "authenticated",
            "Claude Team Subscription",
            true,
            &["sonnet", "opus"],
        );
        assert_eq!(
            provider_status_text(&claude),
            "Authenticated · Claude Team Subscription · 2 models"
        );
        let codex = entry("codex", "not_installed", "", false, &[]);
        assert_eq!(provider_status_text(&codex), "Not installed");
        let keyless = entry("api", "missing_key", "Run `wot login`", false, &[]);
        assert_eq!(
            provider_status_text(&keyless),
            "Not signed in · Run `wot login`"
        );

        // Provider model options prepend the current saved value and then
        // every auto-pulled model, without duplicating the current one.
        let opts = cli_model_options("opus", &claude.models, &["sonnet", "opus", "fable"]);
        assert_eq!(opts, ["opus", "sonnet"]);
        let fallback = cli_model_options("", &[], &["sonnet", "opus"]);
        assert_eq!(fallback, ["sonnet", "opus"]);
    }

    #[test]
    fn cli_model_labels_resolve_versions() {
        assert_eq!(
            cli_model_label("sonnet", Some("Sonnet 5.5"), "claude-code"),
            "Sonnet 5.5"
        );
        assert_eq!(
            cli_model_label("claude-haiku-4-5-20251001", None, "claude-code"),
            "Haiku 4.5"
        );
        assert_eq!(
            cli_model_label("claude-sonnet-5", None, "claude-code"),
            "Sonnet 5"
        );
    }

    #[test]
    fn cli_model_rows_merge_aliases_and_filter() {
        let inputs: Vec<(String, String)> = [
            ("claude-sonnet-5-5", "Sonnet 5.5"),
            ("claude-haiku-4-5-20251001", "Haiku 4.5"),
            ("sonnet", "Sonnet 5.5"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let rows = cli_model_rows(&inputs);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].label, "Sonnet 5.5");
        assert_eq!(rows[0].ids, vec!["sonnet", "claude-sonnet-5-5"]);
        assert_eq!(filter_cli_model_rows(&rows, "HAIKU").len(), 1);
        assert_eq!(filter_cli_model_rows(&rows, "5-5").len(), 1);
        assert_eq!(filter_cli_model_rows(&rows, "").len(), 2);
        assert!(filter_cli_model_rows(&rows, "zzz").is_empty());
    }

    #[test]
    fn dropdown_pills_disabled_without_options_or_while_saving() {
        // S-C2: the disabled pill state is exercised on real fields —
        // Default wot with no wots loaded, either pill mid-save.
        assert!(dropdown_pill_enabled(2, false));
        assert!(!dropdown_pill_enabled(0, false));
        assert!(!dropdown_pill_enabled(2, true));
        assert!(!dropdown_pill_enabled(0, true));
    }

    #[test]
    fn footer_controls_enabled_only_when_dirty_and_not_saving() {
        // S-B2: clean and saving are truly disabled; dirty is enabled.
        assert!(footer_enabled(true, false));
        assert!(!footer_enabled(false, false));
        assert!(!footer_enabled(true, true));
        assert!(!footer_enabled(false, true));
    }

    #[test]
    fn general_default_values_use_the_basics_display_labels() {
        // Unset = built-in defaults, exactly as Basics shows them.
        let v = general_default_values("", &[], None, None, "Launch Bot");
        assert_eq!(
            v,
            [
                ("Default model", "kimi-k3".to_string()),
                ("Effort", "Auto".to_string()),
                ("Approval mode", "Ask".to_string()),
                ("Default wot", "Launch Bot".to_string()),
            ]
        );
        let v = general_default_values("glm-5.4", &[], Some("high"), Some("yolo"), "Ops");
        assert_eq!(v[0], ("Default model", "glm-5.4".to_string()));
        assert_eq!(v[1], ("Effort", "High".to_string()));
        assert_eq!(v[2], ("Approval mode", "Yolo".to_string()));
        assert_eq!(v[3], ("Default wot", "Ops".to_string()));
    }

    fn meta_entry(id: &str, efforts: &[&str], reasoning: bool) -> ModelEntry {
        ModelEntry {
            id: id.to_string(),
            efforts: efforts.iter().map(|s| s.to_string()).collect(),
            reasoning,
            context: Some(1_000_000),
            has_metadata: true,
            ..Default::default()
        }
    }

    fn opt_values(opts: &[EffortOption]) -> Vec<&str> {
        opts.iter().map(|o| o.value.as_str()).collect()
    }

    #[test]
    fn effort_options_follow_the_selected_models_ladder() {
        let models = vec![
            meta_entry("deepseek-v4.1-flash", &["low", "high", "max"], true),
            meta_entry("deepseek-v4-pro", &["high", "max"], true),
            meta_entry(
                "gpt-6-luna",
                &["none", "low", "medium", "high", "xhigh", "max"],
                true,
            ),
            meta_entry("toggle-model", &[], true),
            meta_entry("embed-model", &[], false),
        ];
        // DeepSeek Flash: no medium, has max.
        let opts = effort_options("deepseek-v4.1-flash", &models, Some("high"));
        assert_eq!(opt_values(&opts), ["auto", "low", "high", "max"]);
        assert_eq!(opts[2].label, "High");
        assert!(opts[2].active && !opts[0].active);
        // Pro: high/max only.
        let opts = effort_options("deepseek-v4-pro", &models, None);
        assert_eq!(opt_values(&opts), ["auto", "high", "max"]);
        assert!(opts[0].active);
        // Longest ladder: labels none->Off, xhigh->XHigh, max->Max.
        let opts = effort_options("gpt-6-luna", &models, Some("none"));
        assert_eq!(
            opt_values(&opts),
            ["auto", "none", "low", "medium", "high", "xhigh", "max"]
        );
        let labels: Vec<&str> = opts.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Auto", "Off", "Low", "Medium", "High", "XHigh", "Max"]
        );
        assert!(
            opts[1].active,
            "explicit none is active, distinct from Auto"
        );
        // Toggle-only reasoning: Auto only + the manages-its-own note.
        let opts = effort_options("toggle-model", &models, None);
        assert_eq!(opt_values(&opts), ["auto"]);
        assert_eq!(
            effort_summary("toggle-model", &models, None),
            "This model manages its own thinking level."
        );
        // Non-reasoning: Auto only.
        let opts = effort_options("embed-model", &models, None);
        assert_eq!(opt_values(&opts), ["auto"]);
        assert!(effort_summary("embed-model", &models, None).contains("Auto only"));
    }

    #[test]
    fn effort_options_fallback_ladders_until_metadata_arrives() {
        // No daemon list yet: exact built-in ladders for the verified two,
        // generic broad ladder for everything else.
        assert_eq!(
            opt_values(&effort_options("deepseek-v4.1-flash", &[], None)),
            ["auto", "low", "high", "max"]
        );
        assert_eq!(
            opt_values(&effort_options("deepseek-v4-pro", &[], None)),
            ["auto", "high", "max"]
        );
        assert_eq!(
            opt_values(&effort_options("some-other-model", &[], None)),
            ["auto", "low", "medium", "high", "xhigh", "max"]
        );
        // Empty model id = the built-in kimi-k3 fallback (generic ladder).
        assert_eq!(
            opt_values(&effort_options("", &[], None)),
            ["auto", "low", "medium", "high", "xhigh", "max"]
        );
    }

    #[test]
    fn stale_effort_is_flagged_unsupported_and_reset_on_model_switch() {
        let models = vec![meta_entry(
            "deepseek-v4.1-flash",
            &["low", "high", "max"],
            true,
        )];
        // Stored "medium" is not in Flash's ladder: flagged, active, honest.
        let opts = effort_options("deepseek-v4.1-flash", &models, Some("medium"));
        let stale = opts.last().unwrap();
        assert_eq!(stale.value, "medium");
        assert!(stale.unsupported && stale.active);
        assert_eq!(stale.label, "Medium (unsupported for this model)");
        assert!(!opts[0].active, "Auto must not pretend to be selected");
        let summary = effort_summary("deepseek-v4.1-flash", &models, Some("medium"));
        assert!(summary.contains("isn't offered by this model"), "{summary}");
        // Switching to that model resets the stale effort to Auto...
        assert_eq!(
            effort_after_model_change("deepseek-v4.1-flash", &models, Some("medium".to_string())),
            None
        );
        // ...while a supported effort carries over.
        assert_eq!(
            effort_after_model_change("deepseek-v4.1-flash", &models, Some("max".to_string())),
            Some("max".to_string())
        );
        // And Auto stays Auto.
        assert_eq!(
            effort_after_model_change("deepseek-v4.1-flash", &models, None),
            None
        );
    }

    #[test]
    fn settings_parse_accepts_the_full_effort_vocabulary() {
        for wire in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
            let f = fields_from_doc(&json!({ "default_effort": wire }));
            assert_eq!(f.default_effort.as_deref(), Some(wire), "{wire}");
        }
        // Unknown values still fall back to unset (whole-value test above
        // covers "xlarge" -> None).
        let weird = fields_from_doc(&json!({ "default_effort": "turbo" }));
        assert_eq!(weird.default_effort, None);
    }

    #[test]
    fn wipe_confirm_word_is_exact_and_case_sensitive() {
        assert!(wipe_confirm_ready("DELETE"));
        for no in [
            "", "delete", "Delete", " DELETE", "DELETE ", "DELET", "DELETEE", "DE LETE",
        ] {
            assert!(!wipe_confirm_ready(no), "{no:?} must not arm the wipe");
        }
        assert_eq!(WIPE_CONFIRM_WORD, "DELETE");
    }

    #[test]
    fn wipe_copy_states_the_full_scope_and_what_is_kept() {
        // Deleted: every category the daemon actually erases.
        for needle in [
            "every wot",
            "memories and skills",
            "all sessions",
            "quick chats",
            "jobs and run history",
            "background task logs",
            "shared memory and skills",
            "MCP config",
            "vault secret",
            "cannot be undone",
        ] {
            assert!(
                WIPE_DELETED_COPY.contains(needle),
                "deleted copy lacks {needle:?}"
            );
        }
        // Kept: sign-in/credentials and config-dir settings, named plainly,
        // plus the fresh builtin wot coming back.
        for needle in [
            "sign-in",
            "credentials",
            "config-dir settings",
            "Default wot reappears fresh",
        ] {
            assert!(
                WIPE_KEPT_COPY.contains(needle),
                "kept copy lacks {needle:?}"
            );
        }
    }

    #[test]
    fn cancel_wipe_closes_clears_and_sends_nothing() {
        let mut s = demo_state();
        s.settings.wipe_open = true;
        s.settings.wipe_text = TextEdit::new("DELETE");
        let seq_before = s.req_seq;
        cancel_wipe(&mut s);
        assert!(!s.settings.wipe_open);
        assert_eq!(s.settings.wipe_text.text, "");
        assert!(!s.settings.wipe_busy);
        assert_eq!(s.req_seq, seq_before, "cancel must not send any op");
        assert!(s.pending.is_empty());
    }

    #[test]
    fn confirm_wipe_without_the_word_or_offline_sends_nothing() {
        // Wrong word: the guard returns before any send attempt.
        let mut s = demo_state();
        s.settings.wipe_open = true;
        s.settings.wipe_text = TextEdit::new("delete");
        let seq_before = s.req_seq;
        confirm_wipe(&mut s);
        assert_eq!(s.req_seq, seq_before, "wrong word: no send attempted");
        assert!(!s.settings.wipe_busy);

        // Right word but no daemon (demo/offline writer): one attempt,
        // no pending entry, busy cleared, footer status explains.
        let mut s = demo_state();
        s.settings.wipe_open = true;
        s.settings.wipe_text = TextEdit::new("DELETE");
        confirm_wipe(&mut s);
        assert!(s.pending.is_empty(), "nothing in flight");
        assert!(!s.settings.wipe_busy, "offline confirm must not stick busy");
        assert!(
            s.settings.status.contains("nothing was deleted"),
            "status: {}",
            s.settings.status
        );
        assert!(s.settings.status_error);
    }

    #[test]
    fn web_search_fields_roundtrip_and_default_to_auto() {
        // Unset provider = auto (None), and unknown values fall back to it.
        let f = fields_from_doc(&json!({"web_search": {"provider": "auto"}}));
        assert_eq!(f.web_search_provider, None);
        let f = fields_from_doc(&json!({"web_search": {"provider": "yahoo"}}));
        assert_eq!(f.web_search_provider, None);
        let f = fields_from_doc(&json!({"web_search": {"provider": "off"}}));
        assert_eq!(f.web_search_provider.as_deref(), Some("off"));
        // Options carry the briefed set, auto first.
        let opts = web_search_options();
        assert_eq!(opts[0], ("auto", "Auto (free chain)"));
        assert!(opts.iter().any(|(v, _)| *v == "tavily"));
        assert!(opts.iter().any(|(v, _)| *v == "off"));
        // Clearing removes the whole nested key.
        let out = apply_to_doc(
            &json!({"web_search": {"provider": "exa", "secret": "K"}}),
            &SettingsFields::default(),
        );
        assert!(out.get("web_search").is_none());
    }

    #[test]
    fn reload_saved_defaults_sanitizes_effort_for_saved_model() {
        // The picker-before-Settings path: `open_panel` reloads the saved
        // defaults (this helper is the file-free half of that reload) on
        // a state whose settings were never loaded. Flash offers
        // low/high/max only: saved (and armed) "high" is kept, "xhigh"
        // drops to Auto.
        let mut s = crate::demo_state();
        s.models = vec![meta_entry(
            "deepseek-v4.1-flash",
            &["low", "high", "max"],
            true,
        )];
        reload_saved_defaults_from_doc(
            &mut s,
            &json!({ "default_model": "deepseek-v4.1-flash", "default_effort": "high" }),
        );
        assert_eq!(s.settings.default_model.text, "deepseek-v4.1-flash");
        assert_eq!(s.settings.default_effort.as_deref(), Some("high"));

        s.draft_effort = Some("xhigh".to_string());
        reload_saved_defaults_from_doc(
            &mut s,
            &json!({ "default_model": "deepseek-v4.1-flash", "default_effort": "xhigh" }),
        );
        assert_eq!(s.settings.default_effort, None, "xhigh dropped for Flash");
        assert_eq!(s.draft_effort, None, "armed xhigh resets to Auto for Flash");

        s.draft_effort = Some("high".to_string());
        reload_saved_defaults_from_doc(
            &mut s,
            &json!({ "default_model": "deepseek-v4.1-flash", "default_effort": "high" }),
        );
        assert_eq!(s.settings.default_effort.as_deref(), Some("high"));
        assert_eq!(
            s.draft_effort.as_deref(),
            Some("high"),
            "armed high kept for Flash"
        );
    }

    #[test]
    fn picking_a_model_on_general_resets_unsupported_effort() {
        // General renders the shared `default_model_field`, whose menu
        // picks through `pick_model` — the same handler Basics uses.
        // Flash has no "medium": it must reset to Auto (None).
        let mut s = crate::demo_state();
        s.models = vec![meta_entry(
            "deepseek-v4.1-flash",
            &["low", "high", "max"],
            true,
        )];
        s.settings.default_model.text = "kimi-k3".to_string();
        s.settings.default_effort = Some("medium".to_string());
        pick_model(&mut s, "deepseek-v4.1-flash");
        assert_eq!(s.settings.default_model.text, "deepseek-v4.1-flash");
        assert_eq!(s.settings.default_effort, None, "medium resets to Auto");
        // A supported effort carries over the same pick.
        s.settings.default_effort = Some("high".to_string());
        pick_model(&mut s, "deepseek-v4.1-flash");
        assert_eq!(s.settings.default_effort.as_deref(), Some("high"));
    }
}
