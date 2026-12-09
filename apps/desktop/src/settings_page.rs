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
use rune::tok::motion;
use serde_json::{Map, Value};
use std::path::PathBuf;

// ---------------------------------------------------------------- plain fields

/// Plain, UI-free snapshot of every settings field this page edits.
/// Strings are the raw text-field contents (trimmed/emptied at save time);
/// `None` options mean "unset" and delete the key on save. Enum-ish options
/// store their wire values: effort `low|medium|high` (core `Effort` serde is
/// lowercase; `None` = auto), approval mode `ask|auto|yolo` (`None` = ask),
/// compaction method `auto|summary|snap` (`None` = auto). Boolean toggles
/// that default to on use `None` = on, `Some(false)` = off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SettingsFields {
    pub default_model: String,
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
        default_effort: doc
            .get("default_effort")
            .and_then(Value::as_str)
            .filter(|s| matches!(*s, "low" | "medium" | "high"))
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

fn patch_embeddings(map: &mut Map<String, Value>, f: &SettingsFields) {
    put_str(map, "url", &f.embeddings_url);
    put_str(map, "model", &f.embeddings_model);
    put_str(map, "api_key_env", &f.embeddings_api_key_env);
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
    put_opt_str(map, "default_effort", &f.default_effort);
    put_opt_str(map, "default_mode", &f.default_mode);
    put_opt_bool(map, "passive_learning", f.passive_learning);
    with_child(map, "guard", f, patch_guard);
    with_child(map, "compaction", f, patch_compaction);
    with_child(map, "embeddings", f, patch_embeddings);
    out
}

// ---------------------------------------------------------------- paths

/// `<config_dir>/settings.json`, replicating `core::paths::config_dir`
/// (`$WOT_CONFIG_DIR`, else `$XDG_CONFIG_HOME/sheys-wot`, else
/// `~/.config/sheys-wot`).
fn config_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("WOT_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(p).join("sheys-wot");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("sheys-wot")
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
    pub status: String,
    /// Render `status` red (load/save/validation errors) instead of muted.
    pub status_error: bool,
    /// Show the "Saved" pill until the next open or segmented change.
    pub saved_flash: bool,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            doc: Value::Object(Map::new()),
            default_model: TextEdit::new(""),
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
            status: String::new(),
            status_error: false,
            saved_flash: false,
        }
    }
}

fn fill_settings(st: &mut SettingsState, f: &SettingsFields) {
    st.default_model.text = f.default_model.clone();
    st.default_effort = f.default_effort.clone();
    st.default_mode = f.default_mode.clone();
    st.passive_learning = f.passive_learning;
    st.guard_stuck = f.guard_stuck;
    st.guard_max_run_tokens.text = f
        .guard_max_run_tokens
        .map(|n| n.to_string())
        .unwrap_or_default();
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
        default_effort: st.default_effort.clone(),
        default_mode: st.default_mode.clone(),
        passive_learning: st.passive_learning,
        guard_stuck: st.guard_stuck,
        guard_max_run_tokens: parse_opt_u64(&st.guard_max_run_tokens.text, "Max run tokens")?,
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
    })
}

/// Load `settings.json` into the form fields. A missing file means the
/// built-in defaults. A broken file keeps `doc = {}` in memory and reports
/// the error — the file itself is only replaced when the user presses Save.
pub fn on_open(s: &mut State) {
    s.settings.saved_flash = false;
    let load_defaults = |s: &mut State, status: String, error: bool| {
        s.settings.doc = Value::Object(Map::new());
        fill_settings(&mut s.settings, &SettingsFields::default());
        s.settings.status = status;
        s.settings.status_error = error;
    };
    match std::fs::read_to_string(settings_path()) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(v) if v.is_object() => {
                let f = fields_from_doc(&v);
                s.settings.doc = v;
                fill_settings(&mut s.settings, &f);
                s.settings.status.clear();
                s.settings.status_error = false;
            }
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

fn set_passive(s: &mut State, v: &str) {
    touched(s);
    s.settings.passive_learning = match v {
        "off" => Some(false),
        _ => None,
    };
}

fn set_guard_stuck(s: &mut State, v: &str) {
    touched(s);
    s.settings.guard_stuck = match v {
        "off" => Some(false),
        _ => None,
    };
}

fn set_compaction_enabled(s: &mut State, v: &str) {
    touched(s);
    s.settings.compaction_enabled = match v {
        "off" => Some(false),
        _ => None,
    };
}

fn set_compaction_method(s: &mut State, v: &str) {
    touched(s);
    s.settings.compaction_method = match v {
        "auto" => None,
        other => Some(other.to_string()),
    };
}

fn set_precompact(s: &mut State, v: &str) {
    touched(s);
    s.settings.compaction_precompact = match v {
        "off" => Some(false),
        _ => None,
    };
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

fn card_shell(key: &str, idx: usize) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(18.0)
        .py(16.0)
        .gap(12.0)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(idx as f32 * 0.04)
}

fn section_label(t: &str) -> El {
    text(t.to_uppercase())
        .key(format!("settings-label/{t}"))
        .font(body(11.0, 600.0))
        .color(c(MUTED))
}

fn labelled(key: &str, title: &str, help: &str, control: El) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .gap(6.0)
        .child(
            text(title.to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT)),
        )
        .child(
            text(help.to_string())
                .font(body(12.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        )
        .child(control)
}

fn labelled_row(key: &str, title: &str, help: &str, control: El) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .center_y()
        .gap(12.0)
        .child(
            col()
                .key(format!("{key}/labels"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title.to_string())
                        .font(body(13.0, 600.0))
                        .color(c(TEXT)),
                )
                .child(
                    text(help.to_string())
                        .font(body(12.0, 400.0))
                        .color(c(TEXT3))
                        .w_full(),
                ),
        )
        .child(control)
}

/// A row of `mini_pill` segments; `options` are (wire value, label, active).
fn segmented(
    prefix: &str,
    options: &[(&'static str, &'static str, bool)],
    setter: fn(&mut State, &str),
) -> El {
    let mut r = row().key(prefix.to_string()).gap(8.0).center_y();
    for (value, label, active) in options {
        let (v, l, a) = (*value, *label, *active);
        let key = format!("{prefix}/{v}");
        r = r.child(mini_pill(&key, l, a, move |st: &mut State| setter(st, v)));
    }
    r
}

// ---------------------------------------------------------------- page

pub fn view(s: &State) -> El {
    let st = &s.settings;
    let mut page = col()
        .key("settings-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(18.0)
        .child(
            text(
                "Shared with the CLI and daemon through settings.json — one Save writes the file, and changes apply to new turns."
                    .to_string(),
            )
            .key("settings-intro")
            .font(body(13.0, 400.0))
            .color(c(TEXT2))
            .w_full(),
        )
        .child(
            text(settings_path().display().to_string())
                .key("settings-path")
                .font(body(11.5, 400.0))
                .color(c(TEXT3))
                .truncate(),
        );
    if !st.status.is_empty() {
        page = page.child(
            text(st.status.clone())
                .key("settings-status")
                .font(body(12.5, 500.0))
                .color(if st.status_error { c(RED) } else { c(TEXT3) })
                .w_full(),
        );
    }

    // ---- 1. Defaults
    let mode_now = st.default_mode.as_deref().unwrap_or("ask");
    let mode_help = match mode_now {
        "auto" => "Auto — Ask, plus file writes and edits inside the workspace run freely.",
        "yolo" => "Yolo — everything is allowed without asking. Only for disposable workspaces.",
        _ => "Ask — reads and read-only commands run freely; writes and other commands ask first.",
    };
    let defaults = card_shell("settings-card-defaults", 0)
        .child(section_label("Defaults"))
        .child(labelled(
            "settings-model",
            "Default model",
            "Used when a chat doesn't name a model. Empty uses the built-in fallback (kimi-k3).",
            text_input(&st.default_model, body(13.5, 400.0))
                .key("settings-model-input")
                .label("Default model")
                .placeholder("kimi-k3", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(38.0)
                .px(12.0)
                .radius(10.0)
                .fill(c("#101010"))
                .border(1.0, c(BORDER3))
                .motion(motion::SNAP)
                .on_edit(|stt: &mut State| &mut stt.settings.default_model),
        ))
        .child(labelled_row(
            "settings-effort-row",
            "Effort",
            "How hard the model thinks by default. Auto leaves it to the model.",
            segmented(
                "settings/effort",
                &[
                    ("auto", "Auto", st.default_effort.is_none()),
                    ("low", "Low", st.default_effort.as_deref() == Some("low")),
                    (
                        "medium",
                        "Medium",
                        st.default_effort.as_deref() == Some("medium"),
                    ),
                    ("high", "High", st.default_effort.as_deref() == Some("high")),
                ],
                set_effort,
            ),
        ))
        .child(labelled_row(
            "settings-mode-row",
            "Approval mode",
            "How much a wot may do without asking, in new chats.",
            segmented(
                "settings/mode",
                &[
                    (
                        "ask",
                        "Ask",
                        st.default_mode.is_none() || st.default_mode.as_deref() == Some("ask"),
                    ),
                    ("auto", "Auto", st.default_mode.as_deref() == Some("auto")),
                    ("yolo", "Yolo", st.default_mode.as_deref() == Some("yolo")),
                ],
                set_mode,
            ),
        ))
        .child(
            text(mode_help.to_string())
                .key("settings-mode-help")
                .font(body(12.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    page = page.child(defaults);

    // ---- 2. Default wot (daemon-owned; applies immediately, no Save)
    let mut wot_card = card_shell("settings-card-default-wot", 1)
        .child(section_label("Default wot"))
        .child(
            text(
                "The wot new quick chats open with. The daemon stores this choice — it applies right away, no Save needed."
                    .to_string(),
            )
            .key("settings-default-wot-help")
            .font(body(12.0, 400.0))
            .color(c(TEXT3))
            .w_full(),
        );
    if s.bots.is_empty() {
        wot_card = wot_card.child(
            text("No wots yet — start wotd and they'll appear here.".to_string())
                .key("settings-no-bots")
                .font(body(12.5, 400.0))
                .color(c(TEXT3)),
        );
    }
    for bot in &s.bots {
        let bot_id = bot.id.clone();
        let name = prettify(&bot.id);
        let mut row_el = row()
            .key(format!("settings-default-bot/{}", bot.id))
            .role("button")
            .label(format!("Make {name} the default wot"))
            .w_full()
            .center_y()
            .gap(10.0)
            .px(10.0)
            .py(8.0)
            .radius(12.0)
            .hover_fill(c("#1a1a1a"))
            .press_scale(0.98)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(move |stt: &mut State| {
                stt.settings.saved_flash = false;
                let ok = send_op(
                    stt,
                    serde_json::json!({ "type": "set_default_bot", "bot": bot_id.clone() }),
                );
                if ok {
                    stt.settings.status = format!("Default wot set to {}", prettify(&bot_id));
                } else {
                    stt.settings.status =
                        "Couldn't reach wotd — the default wot is unchanged.".to_string();
                }
                stt.settings.status_error = !ok;
            })
            .child(
                el().key("settings-bot-dot")
                    .size(9.0, 9.0)
                    .radius(4.5)
                    .fill(c(crate::ACCENTS[bot.accent % crate::ACCENTS.len()].0)),
            )
            .child(
                text(name.clone())
                    .key("settings-bot-name")
                    .font(body(13.0, if bot.is_default { 600.0 } else { 500.0 }))
                    .color(if bot.is_default { c(TEXT) } else { c(TEXT2) })
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            );
        if bot.is_default {
            row_el = row_el.child(
                el().key("settings-bot-default-pill")
                    .h(22.0)
                    .px(9.0)
                    .center()
                    .radius(11.0)
                    .fill(c(SURFACE2))
                    .border(1.0, c(BORDER3))
                    .child(
                        text("default".to_string())
                            .font(body(11.0, 600.0))
                            .color(c(MENTION)),
                    ),
            );
        }
        wot_card = wot_card.child(row_el);
    }
    page = page.child(wot_card);

    // ---- 3. Background learning
    let learning = card_shell("settings-card-learning", 2)
        .child(section_label("Background learning"))
        .child(labelled_row(
            "settings-passive-row",
            "Passive learning",
            "Post-task skill reviews, idle dreaming and skill housekeeping. Off keeps wots quieter, but established skills stop improving on their own.",
            segmented(
                "settings/passive",
                [
                    ("on", "On", st.passive_learning != Some(false)),
                    ("off", "Off", st.passive_learning == Some(false)),
                ]
                .as_slice(),
                set_passive,
            ),
        ));
    page = page.child(learning);

    // ---- 4. Guard
    let guard = card_shell("settings-card-guard", 3)
        .child(section_label("Guard"))
        .child(labelled_row(
            "settings-guard-stuck-row",
            "Stuck detector",
            "Pauses a run that loops — identical tool calls, repeating errors, or ping-ponging steps.",
            segmented(
                "settings/guard-stuck",
                [
                    ("on", "On", st.guard_stuck != Some(false)),
                    ("off", "Off", st.guard_stuck == Some(false)),
                ]
                .as_slice(),
                set_guard_stuck,
            ),
        ))
        .child(labelled(
            "settings-guard-tokens",
            "Max run tokens",
            "Pause a single run once it has used this many input+output tokens. Empty = no cap.",
            text_input(&st.guard_max_run_tokens, body(13.5, 400.0))
                .key("settings-guard-tokens-input")
                .label("Max run tokens")
                .placeholder("No cap", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(38.0)
                .px(12.0)
                .radius(10.0)
                .fill(c("#101010"))
                .border(1.0, c(BORDER3))
                .motion(motion::SNAP)
                .on_edit(|stt: &mut State| &mut stt.settings.guard_max_run_tokens),
        ));
    page = page.child(guard);

    // ---- 5. Compaction
    let compaction = card_shell("settings-card-compaction", 4)
        .child(section_label("Compaction"))
        .child(labelled_row(
            "settings-compaction-row",
            "Compaction",
            "Keeps long sessions going by shrinking old context instead of stopping at the limit.",
            segmented(
                "settings/compaction-enabled",
                [
                    ("on", "On", st.compaction_enabled != Some(false)),
                    ("off", "Off", st.compaction_enabled == Some(false)),
                ]
                .as_slice(),
                set_compaction_enabled,
            ),
        ))
        .child(labelled_row(
            "settings-compaction-method-row",
            "Method",
            "Auto picks the best available tier. Summary asks a model to condense history; Snap replays it as images.",
            segmented(
                "settings/compaction-method",
                &[
                    (
                        "auto",
                        "Auto",
                        st.compaction_method.is_none()
                            || st.compaction_method.as_deref() == Some("auto"),
                    ),
                    (
                        "summary",
                        "Summary",
                        st.compaction_method.as_deref() == Some("summary"),
                    ),
                    ("snap", "Snap", st.compaction_method.as_deref() == Some("snap")),
                ],
                set_compaction_method,
            ),
        ))
        .child(labelled(
            "settings-compaction-window",
            "Context window (tokens)",
            "For models whose window size isn't known. Empty = auto-detect.",
            text_input(&st.compaction_window, body(13.5, 400.0))
                .key("settings-compaction-window-input")
                .label("Context window in tokens")
                .placeholder("Auto-detect", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(38.0)
                .px(12.0)
                .radius(10.0)
                .fill(c("#101010"))
                .border(1.0, c(BORDER3))
                .motion(motion::SNAP)
                .on_edit(|stt: &mut State| &mut stt.settings.compaction_window),
        ))
        .child(labelled(
            "settings-compaction-summary-model",
            "Summary model",
            "The cheap model that writes summaries and saves memory before compacting. Empty = your default model.",
            text_input(&st.compaction_summary_model, body(13.5, 400.0))
                .key("settings-compaction-summary-model-input")
                .label("Summary model")
                .placeholder("Default model", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(38.0)
                .px(12.0)
                .radius(10.0)
                .fill(c("#101010"))
                .border(1.0, c(BORDER3))
                .motion(motion::SNAP)
                .on_edit(|stt: &mut State| &mut stt.settings.compaction_summary_model),
        ))
        .child(labelled_row(
            "settings-precompact-row",
            "Pre-compact summary",
            "Prepares the summary in the background just before the threshold, so compacting is instant.",
            segmented(
                "settings/precompact",
                [
                    ("on", "On", st.compaction_precompact != Some(false)),
                    ("off", "Off", st.compaction_precompact == Some(false)),
                ]
                .as_slice(),
                set_precompact,
            ),
        ))
        .child(labelled_row(
            "settings-snap-scale-row",
            "Snap glyph scale",
            "Snap renders history as images: 2× glyphs read more reliably for vision models but cost more image tokens.",
            segmented(
                "settings/snap-scale",
                &[
                    ("1", "1×", st.compaction_snap_scale == Some(1)),
                    ("2", "2×", st.compaction_snap_scale != Some(1)),
                ],
                set_snap_scale,
            ),
        ))
        .child(labelled_row(
            "settings-vision-row",
            "Vision (image support)",
            "Snap needs a model that accepts images. Auto detects it from the model name.",
            segmented(
                "settings/vision",
                &[
                    ("auto", "Auto", st.compaction_vision.is_none()),
                    ("on", "On", st.compaction_vision == Some(true)),
                    ("off", "Off", st.compaction_vision == Some(false)),
                ],
                set_vision,
            ),
        ));
    page = page.child(compaction);

    // ---- 6. Embeddings (advanced)
    let embeddings = card_shell("settings-card-embeddings", 5)
        .child(section_label("Embeddings · Advanced"))
        .child(labelled(
            "settings-embeddings-url",
            "Endpoint URL",
            "Optional OpenAI-compatible embeddings endpoint for hybrid memory search.",
            text_input(&st.embeddings_url, body(13.5, 400.0))
                .key("settings-embeddings-url-input")
                .label("Embeddings endpoint URL")
                .placeholder("https://api.openai.com/v1/embeddings", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(38.0)
                .px(12.0)
                .radius(10.0)
                .fill(c("#101010"))
                .border(1.0, c(BORDER3))
                .motion(motion::SNAP)
                .on_edit(|stt: &mut State| &mut stt.settings.embeddings_url),
        ))
        .child(labelled(
            "settings-embeddings-model",
            "Embedding model",
            "The model served at that endpoint.",
            text_input(&st.embeddings_model, body(13.5, 400.0))
                .key("settings-embeddings-model-input")
                .label("Embedding model")
                .placeholder("text-embedding-3-small", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(38.0)
                .px(12.0)
                .radius(10.0)
                .fill(c("#101010"))
                .border(1.0, c(BORDER3))
                .motion(motion::SNAP)
                .on_edit(|stt: &mut State| &mut stt.settings.embeddings_model),
        ))
        .child(labelled(
            "settings-embeddings-key-env",
            "API key env var",
            "Name of the environment variable holding the bearer token — only the name is stored here, never the token itself.",
            text_input(&st.embeddings_api_key_env, body(13.5, 400.0))
                .key("settings-embeddings-key-env-input")
                .label("API key environment variable name")
                .placeholder("OPENAI_API_KEY", c(TEXT3))
                .color(c(TEXT))
                .align_y(Align::Center)
                .w_full()
                .h(38.0)
                .px(12.0)
                .radius(10.0)
                .fill(c("#101010"))
                .border(1.0, c(BORDER3))
                .motion(motion::SNAP)
                .on_edit(|stt: &mut State| &mut stt.settings.embeddings_api_key_env),
        ));
    page = page.child(embeddings);

    // ---- 7. Global prompt
    let global = card_shell("settings-card-global", 6)
        .child(section_label("Global prompt"))
        .child(labelled_row(
            "settings-global-row",
            "System prompt for every wot",
            "A user prompt added to every wot's built-in instructions (sub-agents too).",
            mini_pill(
                "settings-global-edit",
                "Edit",
                false,
                crate::wot_admin::open_global,
            ),
        ));
    page = page.child(global);

    // ---- Save row
    let mut save_row = row()
        .key("settings-save-row")
        .w_full()
        .center_y()
        .gap(10.0)
        .child(pill_button(
            "settings-save".to_string(),
            "Save settings".to_string(),
            true,
            save_settings,
        ));
    if st.saved_flash {
        save_row = save_row.child(
            el().key("settings-saved")
                .h(30.0)
                .px(12.0)
                .center()
                .radius(15.0)
                .fill(c("#12271a"))
                .border(1.0, c("#1f4d33"))
                .motion(motion::SNAP)
                .transition(
                    Transition::scale(0.8)
                        .combined(Transition::opacity())
                        .springs(motion::pair::POP),
                )
                .enter_in_instant()
                .child(
                    text("Saved".to_string())
                        .font(body(12.0, 600.0))
                        .color(c(GREEN_OK)),
                ),
        );
    }
    page = page.child(save_row);
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        };
        let out = apply_to_doc(&json!({}), &f);
        assert_eq!(out["default_model"], json!("glm-5.4")); // trimmed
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
            "default_effort": "high",
            "default_mode": "auto",
            "passive_learning": false,
            "guard": { "stuck": false, "max_run_tokens": 42 },
            "compaction": {
                "enabled": false, "method": "summary", "window": 32000,
                "summary_model": "mini", "precompact": false,
                "snap_scale": 1, "vision": false
            },
            "embeddings": { "url": "u", "model": "m", "api_key_env": "KEY" }
        }));
        assert_eq!(f.default_model, "kimi-k2");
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

        // Unrecognised enum values fall back to unset instead of panicking.
        let weird = fields_from_doc(&json!({
            "default_effort": "xlarge",
            "default_mode": "sometimes",
            "compaction": { "method": "teleport", "snap_scale": 9 }
        }));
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
}
