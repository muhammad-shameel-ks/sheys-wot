//! Wot admin modal: new wot / edit persona / global prompt.
//!
//! Rendered by the root view inside a dim, centred overlay; this module owns
//! only the card. Wire ops mirror `crates/protocol/src/op.rs`: `create_bot`,
//! `update_bot`, `get_global_prompt` / `set_global_prompt`.
use crate::*;
use serde_json::Value;

/// Starter persona seeded into the New-mode editor.
const STARTER_TEMPLATE: &str = "# {name}\n\nA dependable all-around teammate for everyday tasks, writing, research, and code. Keep replies clear, direct, and easy to follow, and check your work before sharing it.\n";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AdminMode {
    New,
    Edit,
    Global,
}

pub struct WotAdminState {
    pub open: bool,
    pub mode: AdminMode,
    pub bot: String,
    pub name_draft: TextEdit,
    pub body_draft: TextEdit,
    /// The body text last loaded from the daemon (Global) or seeded for
    /// the mode; a dirty draft differs from it. Late `global_prompt`
    /// replies only fill an untouched draft.
    pub loaded_body: String,
    pub status: String,
    pub error: bool,
    /// New mode: the starter text last seeded while the persona is
    /// untouched; its heading follows the Name field (`sync_starter`).
    pub auto_text: Option<String>,
}

impl Default for WotAdminState {
    fn default() -> Self {
        Self {
            open: false,
            mode: AdminMode::New,
            bot: String::new(),
            name_draft: TextEdit::new(""),
            body_draft: TextEdit::new(""),
            loaded_body: String::new(),
            status: String::new(),
            error: false,
            auto_text: None,
        }
    }
}

/// Heading shown while the Name field is empty.
const NAME_PLACEHOLDER: &str = "New wot";

/// The starter persona for `name` (empty name -> placeholder heading).
fn starter_for(name: &str) -> String {
    let name = name.trim();
    let name = if name.is_empty() {
        NAME_PLACEHOLDER
    } else {
        name
    };
    STARTER_TEMPLATE.replace("{name}", name)
}

/// Keep the New-mode starter persona's heading in step with the Name
/// field, until the user edits the persona body themselves (the body no
/// longer equals the text last seeded). A string compare per poll while
/// the New dialog is open.
pub fn sync_starter(s: &mut State) {
    let a = &mut s.wot_admin;
    if !a.open || a.mode != AdminMode::New {
        return;
    }
    let Some(prev) = a.auto_text.as_ref() else {
        return;
    };
    if a.body_draft.text != *prev {
        a.auto_text = None;
        return;
    }
    let want = starter_for(&a.name_draft.text);
    if want != *prev {
        a.body_draft = TextEdit::new(want.clone());
        a.auto_text = Some(want);
    }
}

/// `[a-z0-9][a-z0-9_-]{0,31}` — the daemon's wot-name rule (1–32 chars).
pub(crate) fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    if name.chars().count() > 32 {
        return false;
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_')
}

pub fn open_new(s: &mut State) {
    s.wot_admin.open = true;
    s.wot_admin.mode = AdminMode::New;
    s.wot_admin.bot.clear();
    s.wot_admin.name_draft = TextEdit::new("");
    let starter = starter_for("");
    s.wot_admin.body_draft = TextEdit::new(starter.clone());
    s.wot_admin.loaded_body = starter.clone();
    s.wot_admin.auto_text = Some(starter);
    s.wot_admin.status.clear();
    s.wot_admin.error = false;
}

pub fn open_edit(s: &mut State, bot: &str) {
    s.wot_admin.open = true;
    s.wot_admin.mode = AdminMode::Edit;
    s.wot_admin.bot = bot.to_string();
    s.wot_admin.auto_text = None;
    s.wot_admin.name_draft = TextEdit::new("");
    s.wot_admin.status.clear();
    s.wot_admin.error = false;
    match s.bots.iter().find(|b| b.id == bot) {
        Some(b) => {
            let agents_md = b.agents_md.clone();
            s.wot_admin.body_draft = TextEdit::new(agents_md.clone());
            s.wot_admin.loaded_body = agents_md;
        }
        None => {
            s.wot_admin.body_draft = TextEdit::new("");
            s.wot_admin.loaded_body.clear();
            s.wot_admin.status = format!("Unknown wot {}", s.bot_tag(bot));
            s.wot_admin.error = true;
        }
    }
}

/// Set (or, when blank, clear) a wot's display name. The id is untouched.
pub(crate) fn rename_bot(s: &mut State, bot: &str, raw: &str) -> Result<(), String> {
    let name = raw.trim();
    if name.chars().count() > MAX_DISPLAY_NAME || name.chars().any(char::is_control) {
        return Err(format!("Name: up to {MAX_DISPLAY_NAME} characters."));
    }
    if s.bot(bot).map_or("", |b| b.display_name.as_str()) == name {
        return Ok(());
    }
    let value = (!name.is_empty()).then_some(name);
    let ok = send_op(
        s,
        serde_json::json!({ "type": "set_bot_name", "bot": bot, "name": value }),
    );
    if !s.demo && !ok {
        return Err("Couldn't reach wotd — check that the daemon is running and try again.".into());
    }
    if let Some(b) = s.bots.iter_mut().find(|b| b.id == bot) {
        b.display_name = name.to_string();
        s.roster_gen = s.roster_gen.wrapping_add(1);
    }
    let _ = send_op(s, serde_json::json!({ "type": "list_bots" }));
    Ok(())
}

pub(crate) const MAX_DISPLAY_NAME: usize = 40;

pub fn open_global(s: &mut State) {
    s.wot_admin.open = true;
    s.wot_admin.mode = AdminMode::Global;
    s.wot_admin.bot.clear();
    s.wot_admin.auto_text = None;
    s.wot_admin.name_draft = TextEdit::new("");
    s.wot_admin.body_draft = TextEdit::new("");
    s.wot_admin.loaded_body.clear();
    s.wot_admin.status.clear();
    s.wot_admin.error = false;
    let _ = send_op(s, serde_json::json!({ "type": "get_global_prompt" }));
}

pub fn handle_global(s: &mut State, msg: &Value) -> bool {
    if msg.get("type").and_then(|v| v.as_str()) != Some("global_prompt") {
        return false;
    }
    if s.wot_admin.mode == AdminMode::Global
        && s.wot_admin.body_draft.text == s.wot_admin.loaded_body
    {
        let prompt = msg
            .get("prompt")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        s.wot_admin.body_draft = TextEdit::new(prompt.clone());
        s.wot_admin.loaded_body = prompt;
    }
    true
}

fn close(s: &mut State) {
    s.wot_admin.open = false;
    s.wot_admin.status.clear();
    s.wot_admin.error = false;
}

/// Whether the open editor has edits the user would lose by dismissing it.
fn is_dirty(s: &State) -> bool {
    let a = &s.wot_admin;
    if !a.open {
        return false;
    }
    a.body_draft.text != a.loaded_body
        || (a.mode == AdminMode::New && !a.name_draft.text.trim().is_empty())
}

/// Implicit dismissal (Escape / backdrop / top-right X): keep a dirty draft
/// open; Cancel closes explicitly.
fn dismiss(s: &mut State) {
    if is_dirty(s) {
        s.wot_admin.status = "Unsaved changes — Save or Cancel".to_string();
        s.wot_admin.error = false;
    } else {
        close(s);
    }
}

fn fail_send(s: &mut State, message: &str) {
    s.wot_admin.status = format!("Couldn't reach wotd — {message}");
    s.wot_admin.error = true;
}

fn save(s: &mut State) {
    sync_starter(s);
    match s.wot_admin.mode {
        AdminMode::New => {
            let name = s.wot_admin.name_draft.text.trim().to_string();
            if !valid_name(&name) {
                s.wot_admin.status = "Name must match [a-z0-9][a-z0-9_-]{0,31}".to_string();
                s.wot_admin.error = true;
                return;
            }
            // Never persist a literal placeholder, even if the user kept
            // or pasted one.
            let body = s.wot_admin.body_draft.text.replace("{name}", &name);
            if s.demo {
                if let Some(b) = s.bots.iter_mut().find(|b| b.id == name) {
                    b.agents_md = body.clone();
                } else {
                    s.bots.push(crate::Bot {
                        id: name.clone(),
                        display_name: String::new(),
                        preview: String::new(),
                        status: "idle".to_string(),
                        is_default: false,
                        look: crate::Look::derived(&name),
                        agents_md: body.clone(),
                        model_role_default: String::new(),
                    });
                }
            }
            let op = serde_json::json!({
                "type": "create_bot", "name": name, "agents_md": body
            });
            if !send_op(s, op) {
                fail_send(s, "wot not created.");
                return;
            }
            close(s);
            let _ = send_op(s, serde_json::json!({ "type": "list_bots" }));
        }
        AdminMode::Edit => {
            let bot = s.wot_admin.bot.clone();
            let body = s.wot_admin.body_draft.text.clone();
            if s.demo {
                if let Some(b) = s.bots.iter_mut().find(|b| b.id == bot) {
                    b.agents_md = body.clone();
                }
            }
            let op = serde_json::json!({
                "type": "update_bot", "bot": bot, "agents_md": body
            });
            if !send_op(s, op) {
                fail_send(s, "persona not saved.");
                return;
            }
            close(s);
            let _ = send_op(s, serde_json::json!({ "type": "list_bots" }));
        }
        AdminMode::Global => {
            let prompt = s.wot_admin.body_draft.text.trim().to_string();
            let op = serde_json::json!({ "type": "set_global_prompt", "prompt": prompt });
            if !send_op(s, op) {
                fail_send(s, "prompt not saved.");
                return;
            }
            close(s);
        }
    }
}

fn field_label(text: &str, key: &str) -> El {
    crate::text(text.to_string())
        .key(key.to_string())
        .font(body(12.0, 500.0))
        .color(c(TEXT2))
}

pub fn modal_view(s: &State) -> El {
    let (title, explainer, body_label, body_placeholder, save_label) = match s.wot_admin.mode {
        AdminMode::New => (
            "New wot".to_string(),
            "A wot is a named teammate with its own workspace, memory and skills. Name: lowercase letters, digits, - or _ (max 32).",
            "Persona (AGENTS.md)",
            "Persona markdown (AGENTS.md)…",
            "Create wot",
        ),
        AdminMode::Edit => (
            format!("Persona · {}", s.bot_tag(&s.wot_admin.bot)),
            "This persona takes effect from the next turn. It is the wot's standing identity (AGENTS.md).",
            "Persona (AGENTS.md)",
            "Persona markdown (AGENTS.md)…",
            "Save persona",
        ),
        AdminMode::Global => (
            "Global prompt".to_string(),
            "Added to every wot's system prompt, on top of the built-in one. Leave empty to clear.",
            "Global prompt",
            "Shared instructions for every wot…",
            "Save prompt",
        ),
    };

    let mut card = col()
        .key("wot-admin-card")
        .w(560.0)
        .max_w(560.0)
        .radius(20.0)
        .fill(c("#171717"))
        .border(1.0, c(BORDER2))
        .px(22.0)
        .py(20.0)
        .shadow(12.0, 40.0, c("#00000088"))
        .motion(motion::MORPH)
        .transition(enter_card())
        .enter_in_instant()
        .modal(true, dismiss)
        .child(
            row()
                .key("wot-admin-head")
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(title)
                        .key("wot-admin-title")
                        .font(body(16.5, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    el().key("wot-admin-close")
                        .role("button")
                        .label("Close".to_string())
                        .help("Close")
                        .size(30.0, 30.0)
                        .center()
                        .radius(15.0)
                        .fill(c("#1a1a1a"))
                        .border(1.0, c(BORDER3))
                        .hover_fill(c("#2a2a2a"))
                        .press_scale(0.96)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|st: &mut State| close(st))
                        .shrink()
                        .child(icons::icon(
                            "wot-admin-close-icon",
                            icons::Icon::X,
                            14.0,
                            c(TEXT2),
                        )),
                ),
        )
        .child(
            text(explainer.to_string())
                .key("wot-admin-explainer")
                .mt(8.0)
                .font(body(12.0, 400.0))
                .color(c(MUTED))
                .w_full(),
        );

    if s.wot_admin.mode == AdminMode::New {
        card = card.child(
            col()
                .key("wot-admin-name-field")
                .w_full()
                .mt(14.0)
                .child(field_label("Name", "wot-admin-name-label"))
                .child(
                    text_input(&s.wot_admin.name_draft, body(13.0, 400.0))
                        .key("wot-admin-name")
                        .label("Name")
                        .placeholder("e.g. research-bot", c(TEXT3))
                        .color(c(TEXT))
                        .align_y(Align::Center)
                        .on_edit(|st: &mut State| &mut st.wot_admin.name_draft)
                        .mt(6.0)
                        .w_full()
                        .h(40.0)
                        .px(12.0)
                        .radius(10.0)
                        .fill(c("#101010"))
                        .border(1.0, c(BORDER2))
                        .motion(motion::SNAP),
                ),
        );
    }

    card = card.child(
        col()
            .key("wot-admin-body-field")
            .w_full()
            .mt(14.0)
            .child(field_label(body_label, "wot-admin-body-label"))
            .child(
                text_input(&s.wot_admin.body_draft, body(13.0, 400.0))
                    .key("wot-admin-body")
                    .label(body_label)
                    .placeholder(body_placeholder, c(TEXT3))
                    .color(c(TEXT))
                    .align_y(Align::Center)
                    .on_edit(|st: &mut State| &mut st.wot_admin.body_draft)
                    .mt(6.0)
                    .w_full()
                    .h(210.0)
                    .px(12.0)
                    .radius(10.0)
                    .fill(c("#101010"))
                    .border(1.0, c(BORDER2))
                    .motion(motion::SNAP),
            ),
    );

    if !s.wot_admin.status.is_empty() {
        card = card.child(
            text(s.wot_admin.status.clone())
                .key("wot-admin-status")
                .mt(10.0)
                .font(body(12.0, 400.0))
                .color(if s.wot_admin.error { c(RED) } else { c(MUTED) })
                .w_full(),
        );
    }

    card.child(
        row()
            .key("wot-admin-actions")
            .w_full()
            .mt(16.0)
            .gap(8.0)
            .justify_end()
            .child(pill_button(
                "wot-admin-cancel".to_string(),
                "Cancel".to_string(),
                false,
                |st: &mut State| close(st),
            ))
            .child(pill_button(
                "wot-admin-save".to_string(),
                save_label.to_string(),
                true,
                |st: &mut State| save(st),
            )),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_name_accepts_daemon_names() {
        for name in [
            "a",
            "default",
            "research-bot",
            "bot_2",
            "a1",
            "1bot",
            "a-b_c9",
        ] {
            assert!(valid_name(name), "{name} should be valid");
        }
        let longest = "a".repeat(32);
        assert!(valid_name(&longest), "32 chars should be valid");
    }

    #[test]
    fn valid_name_rejects_bad_names() {
        for name in [
            "", "-bot", "_bot", "Bot", "RESEARCH", "bot!", "bot name", "bot.name", "a/b",
        ] {
            assert!(!valid_name(name), "{name:?} should be invalid");
        }
        let too_long = "a".repeat(33);
        assert!(!valid_name(&too_long), "33 chars should be invalid");
        assert!(!valid_name("bö t"), "non-ASCII should be invalid");
    }

    #[test]
    fn handle_global_fills_body_only_in_global_mode() {
        let mut s = crate::demo_state();
        open_global(&mut s);
        assert!(s.wot_admin.open);
        assert_eq!(s.wot_admin.mode, AdminMode::Global);

        assert!(handle_global(
            &mut s,
            &serde_json::json!({ "type": "global_prompt", "prompt": "Be terse." })
        ));
        assert_eq!(s.wot_admin.body_draft.text, "Be terse.");
        assert!(s.wot_admin.open, "reply must not close the modal");

        // Outside Global mode the draft is left alone.
        open_new(&mut s);
        let before = s.wot_admin.body_draft.text.clone();
        assert!(handle_global(
            &mut s,
            &serde_json::json!({ "type": "global_prompt", "prompt": "ignored" })
        ));
        assert_eq!(s.wot_admin.body_draft.text, before);

        // Unrelated messages are not handled here.
        assert!(!handle_global(
            &mut s,
            &serde_json::json!({ "type": "bots" })
        ));
    }

    #[test]
    fn starter_heading_follows_name_until_body_edited() {
        let mut s = crate::demo_state();
        open_new(&mut s);
        assert!(s.wot_admin.body_draft.text.starts_with("# New wot\n"));
        assert!(!s.wot_admin.body_draft.text.contains("{name}"));
        s.wot_admin.name_draft = TextEdit::new("research-bot");
        sync_starter(&mut s);
        assert!(s.wot_admin.body_draft.text.starts_with("# research-bot\n"));
        s.wot_admin.name_draft = TextEdit::new("");
        sync_starter(&mut s);
        assert!(s.wot_admin.body_draft.text.starts_with("# New wot\n"));
        // User edits the body: auto-update stops.
        s.wot_admin.body_draft = TextEdit::new("# Mine\n");
        sync_starter(&mut s);
        s.wot_admin.name_draft = TextEdit::new("other");
        sync_starter(&mut s);
        assert_eq!(s.wot_admin.body_draft.text, "# Mine\n");
    }

    #[test]
    fn created_persona_never_has_literal_name_placeholder() {
        let mut s = crate::demo_state();
        open_new(&mut s);
        s.wot_admin.name_draft = TextEdit::new("zed");
        s.wot_admin.body_draft = TextEdit::new("# {name}\nHi");
        s.wot_admin.auto_text = None;
        save(&mut s);
        let b = s.bots.iter().find(|b| b.id == "zed").unwrap();
        assert_eq!(b.agents_md, "# zed\nHi");
    }

    #[test]
    fn open_edit_loads_bot_agents_md() {
        let mut s = crate::demo_state();
        let bot_id = s.bots[0].id.clone();
        let expected = s.bots[0].agents_md.clone();
        open_edit(&mut s, &bot_id);
        assert!(s.wot_admin.open);
        assert_eq!(s.wot_admin.mode, AdminMode::Edit);
        assert_eq!(s.wot_admin.bot, bot_id);
        assert_eq!(s.wot_admin.body_draft.text, expected);
        assert!(s.wot_admin.status.is_empty());
    }

    #[test]
    fn open_edit_unknown_bot_notes_status() {
        let mut s = crate::demo_state();
        open_edit(&mut s, "nope-bot");
        assert!(s.wot_admin.body_draft.text.is_empty());
        assert!(s.wot_admin.status.contains("nope-bot"));
        assert!(s.wot_admin.error);
    }

    #[test]
    fn save_new_rejects_invalid_name_and_stays_open() {
        let mut s = crate::demo_state();
        open_new(&mut s);
        s.wot_admin.name_draft = TextEdit::new("Bad Name");
        save(&mut s);
        assert!(s.wot_admin.open);
        assert!(s.wot_admin.error);
        assert!(s.wot_admin.status.contains("[a-z0-9]"));
        assert!(s.bots.iter().all(|b| b.id != "Bad Name"));
    }

    #[test]
    fn save_new_in_demo_adds_bot_and_surfaces_offline_error() {
        let mut s = crate::demo_state();
        open_new(&mut s);
        s.wot_admin.name_draft = TextEdit::new("test-bot");
        save(&mut s);
        assert!(
            s.wot_admin.open,
            "offline save keeps the modal open so the draft is not lost"
        );
        assert!(s.wot_admin.error);
        assert!(s.wot_admin.status.contains("Couldn't reach wotd"));
        let created = s
            .bots
            .iter()
            .find(|b| b.id == "test-bot")
            .expect("demo local behavior still adds the bot");
        assert!(created.agents_md.contains("dependable"));
    }

    #[test]
    fn handle_global_does_not_clobber_a_dirty_draft() {
        let mut s = crate::demo_state();
        open_global(&mut s);
        s.wot_admin.body_draft = TextEdit::new("Typed before the reply");
        assert!(handle_global(
            &mut s,
            &serde_json::json!({ "type": "global_prompt", "prompt": "From daemon" })
        ));
        assert_eq!(
            s.wot_admin.body_draft.text, "Typed before the reply",
            "late reply never overwrites user text"
        );
        assert!(is_dirty(&s));
        // Another reply still must not clobber it.
        let _ = handle_global(
            &mut s,
            &serde_json::json!({ "type": "global_prompt", "prompt": "Second" }),
        );
        assert_eq!(s.wot_admin.body_draft.text, "Typed before the reply");
    }

    #[test]
    fn offline_save_keeps_modal_open_with_error() {
        let mut s = crate::demo_state();
        open_global(&mut s);
        s.wot_admin.body_draft = TextEdit::new("Be terse.");
        save(&mut s);
        assert!(s.wot_admin.open, "failed global save keeps modal open");
        assert!(s.wot_admin.error, "error flag set");
        assert!(
            s.wot_admin.status.contains("Couldn't reach wotd"),
            "status explains offline failure: {}",
            s.wot_admin.status
        );
        assert_eq!(
            s.wot_admin.body_draft.text, "Be terse.",
            "draft preserved for retry"
        );

        // Live/offline New mode surfaces the failure too and does not close.
        let mut s = crate::demo_state();
        s.demo = false;
        open_new(&mut s);
        s.wot_admin.name_draft = TextEdit::new("offline-bot");
        save(&mut s);
        assert!(s.wot_admin.open, "failed create keeps modal open");
        assert!(s.wot_admin.error);
        assert!(s.bots.iter().all(|b| b.id != "offline-bot"));
    }

    #[test]
    fn dirty_admin_draft_blocks_implicit_dismiss() {
        let mut s = crate::demo_state();
        open_new(&mut s);
        assert!(!is_dirty(&s));
        dismiss(&mut s);
        assert!(!s.wot_admin.open, "clean New closes on dismiss");

        open_new(&mut s);
        s.wot_admin.body_draft = TextEdit::new("# Mine\n");
        assert!(is_dirty(&s));
        dismiss(&mut s);
        assert!(s.wot_admin.open, "dirty New survives dismiss");
        assert_eq!(
            s.wot_admin.status, "Unsaved changes — Save or Cancel",
            "blocked dismiss explains why"
        );

        let bot = s.bots[0].id.clone();
        open_edit(&mut s, &bot);
        assert!(!is_dirty(&s));
        s.wot_admin.body_draft = TextEdit::new("# Edited\n");
        assert!(is_dirty(&s));
        dismiss(&mut s);
        assert!(s.wot_admin.open, "dirty Edit survives dismiss");

        open_global(&mut s);
        assert!(!is_dirty(&s));
        s.wot_admin.body_draft = TextEdit::new("Typed");
        dismiss(&mut s);
        assert!(s.wot_admin.open, "dirty Global survives dismiss");
    }

    #[test]
    fn dirty_admin_x_closes_while_escape_keeps_open_with_status() {
        let mut s = crate::demo_state();
        open_new(&mut s);
        s.wot_admin.body_draft = TextEdit::new("# Mine\n");
        let mut r = rune::Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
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
        r.key(rune::KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert!(r.state.wot_admin.open, "Escape keeps dirty draft open");
        assert_eq!(
            r.state.wot_admin.status, "Unsaved changes — Save or Cancel",
            "status explains blocked Escape"
        );
        let (x, y) = r.find("wot-admin-close").expect("close X");
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..4 {
            r.frame(1.0 / 60.0);
        }
        assert!(!r.state.wot_admin.open, "X explicitly closes dirty editor");
    }

    #[test]
    fn save_edit_in_demo_updates_agents_md_and_surfaces_offline_error() {
        let mut s = crate::demo_state();
        let bot_id = s.bots[0].id.clone();
        open_edit(&mut s, &bot_id);
        s.wot_admin.body_draft = TextEdit::new("# Updated persona\n");
        save(&mut s);
        assert!(s.wot_admin.open, "offline save keeps the editor open");
        assert!(s.wot_admin.error);
        let bot = s.bots.iter().find(|b| b.id == bot_id).expect("bot exists");
        assert_eq!(
            bot.agents_md, "# Updated persona\n",
            "demo local behavior still applies the edit"
        );
    }
}
