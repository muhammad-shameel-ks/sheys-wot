//! First-run onboarding: a full-window multi-step wizard shown instead of the quick-chat
//! launch screen until the install is set up (see `Settings::needs_onboarding` in
//! `wot-core`; this module mirrors that rule over the raw `settings.json`, since the desktop
//! has no `wot-core` dependency). A data wipe re-arms it daemon-side (`onboarded: false`) and
//! the wipe ack re-opens it here. Steps: API key, default wot, preferences, done.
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
const STARTER: &str = "A dependable all-around teammate for everyday tasks, writing, research, and code. Keep replies clear, direct, and easy to follow, and check your work before sharing it.";

pub struct OnboardState {
    /// The wizard is showing (replaces the whole app window).
    pub active: bool,
    /// The one-time "is this install set up?" check ran (live daemon only).
    pub checked: bool,
    pub step: usize,
    pub key: TextEdit,
    pub key_saved: bool,
    pub has_key: bool,
    pub name: TextEdit,
    pub persona: TextEdit,
    persona_loaded: bool,
    pub global: TextEdit,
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
            key: TextEdit::new(""),
            key_saved: false,
            has_key: false,
            name: TextEdit::new(""),
            persona: TextEdit::new(""),
            persona_loaded: false,
            global: TextEdit::new(""),
            passive: true,
            status: String::new(),
            error: false,
            chosen: "default".to_string(),
        }
    }
}

// ---------------------------------------------------------------- disk (pure, dir-parameterised)

/// The install counts as set up: the explicit flag wins, else a stored key or a user-created
/// wot means an existing install that predates onboarding.
pub(crate) fn needs_onboarding(doc: &Value, has_key: bool, has_user_wots: bool) -> bool {
    match doc.get("onboarded").and_then(Value::as_bool) {
        Some(done) => !done,
        None => !(has_key || has_user_wots),
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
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
    let mut doc = read_json(&path).unwrap_or_else(|| Value::Object(Map::new()));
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

/// Patch top-level keys of `settings.json`, keeping everything else.
pub(crate) fn patch_settings(dir: &Path, patch: &[(&str, Value)]) -> std::io::Result<()> {
    let path = dir.join("settings.json");
    let mut doc = read_json(&path).unwrap_or_else(|| Value::Object(Map::new()));
    let Some(root) = doc.as_object_mut() else {
        return Err(std::io::Error::other("settings.json isn't an object"));
    };
    for (k, v) in patch {
        root.insert((*k).to_string(), v.clone());
    }
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&doc)?)?;
    std::fs::rename(&tmp, &path)
}

fn config_dir() -> PathBuf {
    crate::settings_page::config_dir()
}

/// Disk effects are skipped in the offline demo and in unit tests (they must never touch the
/// real config); the pure helpers above are tested against a temp dir.
fn persist(s: &State) -> bool {
    !s.demo && !cfg!(test)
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

/// Start the wizard from step one.
pub fn open(s: &mut State) {
    let dir = config_dir();
    let has_key = stored_key_exists(&dir) || env_key_exists();
    s.onboarding = OnboardState {
        active: true,
        checked: true,
        has_key,
        ..OnboardState::default()
    };
}

/// Open directly on `step` (snapshot scenes).
pub fn open_at(s: &mut State, step: usize) {
    open(s);
    s.onboarding.step = step.min(STEPS - 1);
    if step == STEP_WOT {
        enter_wot_step(s);
    }
}

/// After a data wipe: the daemon cleared its flag; show the wizard again.
pub fn after_wipe(s: &mut State) {
    open(s);
}

fn fail(s: &mut State, msg: impl Into<String>) {
    s.onboarding.status = msg.into();
    s.onboarding.error = true;
}

fn finish(s: &mut State) {
    if persist(s)
        && let Err(e) = patch_settings(&config_dir(), &[("onboarded", true.into())])
    {
        fail(s, format!("Couldn't save settings: {e}"));
        return;
    }
    s.onboarding.active = false;
    s.onboarding.status.clear();
    list_all(s);
}

fn back(s: &mut State) {
    s.onboarding.status.clear();
    s.onboarding.error = false;
    s.onboarding.step = s.onboarding.step.saturating_sub(1);
}

fn enter_wot_step(s: &mut State) {
    if !s.onboarding.persona_loaded {
        let existing = s
            .bots
            .iter()
            .find(|b| b.id == "default")
            .map(|b| b.agents_md.clone())
            .filter(|t| !t.trim().is_empty());
        s.onboarding.persona =
            TextEdit::new(existing.unwrap_or_else(|| persona_for("default", "")));
        s.onboarding.persona_loaded = true;
    }
}

fn persona_for(name: &str, about: &str) -> String {
    let about = about.trim();
    format!(
        "# {name}\n\n{}\n",
        if about.is_empty() { STARTER } else { about }
    )
}

/// Apply the current step's choices, then move on. Empty fields are the skip.
fn next(s: &mut State) {
    s.onboarding.status.clear();
    s.onboarding.error = false;
    match s.onboarding.step {
        STEP_KEY => {
            let key = s.onboarding.key.text.trim().to_string();
            if !key.is_empty() {
                if key.chars().any(char::is_whitespace) || key.chars().count() < 8 {
                    return fail(
                        s,
                        "That doesn't look like an API key; no spaces, 8+ characters.",
                    );
                }
                if persist(s)
                    && let Err(e) = save_key(&config_dir(), &key)
                {
                    return fail(s, format!("Couldn't save the key: {e}"));
                }
                s.onboarding.key = TextEdit::new("");
                s.onboarding.key_saved = true;
                s.onboarding.has_key = true;
                // Fresh fetch with the new key: a non-empty list means it works (and fills
                // the model picker).
                s.models_requested = true;
                let _ = send_op(s, serde_json::json!({ "type": "list_models" }));
            }
            enter_wot_step(s);
        }
        STEP_WOT => {
            if let Err(e) = apply_wot(s) {
                return fail(s, e);
            }
        }
        STEP_PREFS => {
            let global = s.onboarding.global.text.trim().to_string();
            if !global.is_empty() {
                let _ = send_op(
                    s,
                    serde_json::json!({ "type": "set_global_prompt", "prompt": global }),
                );
            }
            if persist(s)
                && let Err(e) = patch_settings(
                    &config_dir(),
                    &[("passive_learning", s.onboarding.passive.into())],
                )
            {
                return fail(s, format!("Couldn't save settings: {e}"));
            }
        }
        _ => return finish(s),
    }
    s.onboarding.step = (s.onboarding.step + 1).min(STEPS - 1);
}

/// Name empty / `default`: edit the built-in wot's persona. Any other name: create that wot
/// and make it the default for quick chats.
fn apply_wot(s: &mut State) -> Result<(), String> {
    let typed = s.onboarding.name.text.trim().to_string();
    let name = if typed.is_empty() {
        "default".to_string()
    } else {
        typed
    };
    if !crate::wot_admin::valid_name(&name) {
        return Err("Name: lowercase letters, digits, - or _ (max 32).".into());
    }
    let body = s.onboarding.persona.text.clone();
    if name == "default" {
        let current = s
            .bots
            .iter()
            .find(|b| b.id == "default")
            .map(|b| b.agents_md.clone())
            .unwrap_or_default();
        if body.trim() != current.trim() && !body.trim().is_empty() {
            let _ = send_op(
                s,
                serde_json::json!({ "type": "update_bot", "bot": "default", "agents_md": body }),
            );
        }
    } else {
        if s.bots.iter().any(|b| b.id == name) {
            return Err(format!("@{name} already exists; pick another name."));
        }
        let agents_md = if body.trim().is_empty() {
            persona_for(&name, "")
        } else {
            body
        };
        let _ = send_op(
            s,
            serde_json::json!({ "type": "create_bot", "name": name, "agents_md": agents_md }),
        );
    }
    let _ = send_op(
        s,
        serde_json::json!({ "type": "set_default_bot", "bot": name }),
    );
    let _ = send_op(s, serde_json::json!({ "type": "list_bots" }));
    s.onboarding.chosen = name;
    Ok(())
}

fn skip(s: &mut State) {
    finish(s);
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

fn input_box(value: &TextEdit, key: &str, label: &str, placeholder: &str, h: f32) -> El {
    text_input(value, body(14.0, 400.0))
        .key(key.to_string())
        .label(label.to_string())
        .placeholder(placeholder.to_string(), c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .w_full()
        .h(h)
        .px(12.0)
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
}

fn choice(key: &str, label: &str, on: bool, f: fn(&mut State)) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .h(36.0)
        .px(16.0)
        .center()
        .radius(18.0)
        .fill(c(if on { BUBBLE_BOT } else { SURFACE }))
        .border(1.0, c(if on { BORDER3 } else { BORDER2 }))
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(move |st: &mut State| f(st))
        .child(
            text(label.to_string())
                .font(body(13.5, if on { 600.0 } else { 500.0 }))
                .color(c(if on { TEXT } else { TEXT2 })),
        )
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

fn passive_set(s: &mut State, on: bool) {
    s.onboarding.passive = on;
}

/// Escape on a later step returns to the previous step (step 0 stays put).
fn onboarding_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if !matches!(ev.key, Key::Escape) {
        return false;
    }
    if s.onboarding.step > 0 {
        back(s);
        true
    } else {
        false
    }
}

pub fn view(s: &State) -> El {
    let o = &s.onboarding;
    let (title, lead): (String, &str) = match o.step {
        STEP_KEY => (
            "Welcome to sheys-wot".into(),
            "Connect your OpenCode Go account so your agents can think.",
        ),
        STEP_WOT => (
            "Your default wot".into(),
            "A wot is a named agent. This one opens every new chat.",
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

    let mut content = col().key("onb-content").w_full().gap(16.0);
    match o.step {
        STEP_KEY => {
            if o.has_key && !o.key_saved {
                content = content.child(
                    text("You're already signed in. Paste a new key only to replace it.")
                        .key("onb-key-have")
                        .font(body(13.5, 400.0))
                        .color(c(TEXT2)),
                );
            }
            content = content
                .child(field(
                    "OpenCode Go API key",
                    "key",
                    input_box(&o.key, "onb-key", "OpenCode Go API key", "Paste your key (Enter skips)", 44.0)
                        .single_line()
                        .secure()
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
                    "Key saved. Checking it with OpenCode...".to_string()
                } else {
                    format!("Key saved and working ({} models).", s.models.len())
                };
                content = content.child(
                    text(ok)
                        .key("onb-key-ok")
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2)),
                );
            }
        }
        STEP_WOT => {
            content = content
                .child(field(
                    "Name (empty keeps the built-in \"default\")",
                    "name",
                    input_box(&o.name, "onb-name", "Wot name", "default", 44.0)
                        .single_line()
                        .on_edit(|st: &mut State| &mut st.onboarding.name)
                        .on_submit(|st: &mut State, _tx: &mut Tx| next(st)),
                ))
                .child(field(
                    "Persona (AGENTS.md)",
                    "persona",
                    input_box(
                        &o.persona,
                        "onb-persona",
                        "Persona",
                        "Who is this wot?",
                        180.0,
                    )
                    .on_edit(|st: &mut State| &mut st.onboarding.persona),
                ));
        }
        STEP_PREFS => {
            content = content
                .child(field(
                    "Global prompt (applied to every wot)",
                    "global",
                    input_box(
                        &o.global,
                        "onb-global",
                        "Global prompt",
                        "e.g. Reply concisely. (optional)",
                        96.0,
                    )
                    .on_edit(|st: &mut State| &mut st.onboarding.global),
                ))
                .child(field(
                    "Learn in the background (skills, memories, tidy-ups)",
                    "passive",
                    row()
                        .gap(8.0)
                        .child(choice("onb-passive-on", "On", o.passive, |st| {
                            passive_set(st, true)
                        }))
                        .child(choice("onb-passive-off", "Off", !o.passive, |st| {
                            passive_set(st, false)
                        })),
                ))
                .child(
                    text("Pick the default model and thinking effort in Settings > Basics.")
                        .key("onb-prefs-model")
                        .font(body(13.0, 400.0))
                        .color(c(MUTED))
                        .w_full(),
                );
        }
        _ => {
            let key_line = if o.has_key {
                "Signed in".to_string()
            } else {
                "Not signed in yet (run `wot login` or Run setup again from Settings)".to_string()
            };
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
                        text(format!("Account: {key_line}"))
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

    let last = o.step == STEP_DONE;
    let mut actions = row().key("onb-actions").w_full().gap(8.0).center_y();
    if o.step > 0 {
        actions = actions.child(pill_button(
            "onb-back".into(),
            "Back".into(),
            false,
            |st: &mut State| back(st),
        ));
    }
    actions = actions.child(el().key("onb-actions-fill").grow(1.0));
    if !last {
        actions = actions.child(pill_button(
            "onb-skip".into(),
            "Skip setup".into(),
            false,
            |st: &mut State| skip(st),
        ));
    }
    actions = actions.child(pill_button(
        "onb-next".into(),
        if last { "Start chatting" } else { "Continue" }.into(),
        true,
        |st: &mut State| next(st),
    ));

    let mut card = col()
        .key("onb-card")
        .w(560.0)
        .max_w(560.0)
        .gap(24.0)
        .child(dots(o.step));
    if let Some(bot) = s.bots.iter().find(|b| b.is_default).or(s.bots.first()) {
        card = card.child(avatar(bot, 56.0, 0, false));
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

    col()
        .key("onboarding")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .on_key_preview(onboarding_key)
        .child(el().key("onb-drag").h(40.0).w_full().window_drag())
        .child(
            row()
                .key("onb-center")
                .w_full()
                .grow(1.0)
                .justify_center()
                .px(24.0)
                .child(card),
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
            &serde_json::json!({"onboarded": true}),
            false,
            false
        ));
        // A wipe leaves the key behind but re-arms the wizard.
        assert!(needs_onboarding(
            &serde_json::json!({"onboarded": false}),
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
            ],
        )
        .unwrap();
        let v = read_json(&d.join("settings.json")).unwrap();
        assert_eq!(v["onboarded"], true);
        assert_eq!(v["passive_learning"], false);
        assert_eq!(v["default_model"], "m");
        assert_eq!(v["x"], 1);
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
        // An existing wot name is refused.
        let existing = s
            .bots
            .iter()
            .find(|b| b.id != "default")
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
        passive_set(&mut s, false);
        next(&mut s);
        assert_eq!(s.onboarding.step, STEP_DONE);
        back(&mut s);
        assert_eq!(s.onboarding.step, STEP_PREFS);
        next(&mut s);
        next(&mut s);
        assert!(!s.onboarding.active, "finishing closes the wizard");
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
    fn view_builds_for_every_step() {
        let mut s = crate::demo_state();
        open(&mut s);
        for step in 0..STEPS {
            s.onboarding.step = step;
            let _ = view(&s);
        }
    }
}
