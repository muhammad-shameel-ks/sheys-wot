//! Settings > Wots: the dedicated wot management page.
//!
//! Roster card on top (face, name, Default chip, live state, persona
//! blurb), the selected wot's detail below: identity header, an inline
//! persona editor with its own Revert / Save bar, the default-wot row and
//! a per-wot danger zone with typed-name delete. Persona drafts survive
//! switching wots (`persona_stash`), so nothing typed is lost by browsing.
//!
//! Wire ops: `update_bot` (tracked in `State.pending` as `update_bot`),
//! `set_default_bot`, `delete_bot` (via `settings_page`), `create_bot`
//! through the existing New-wot modal (`wot_admin::open_new`).
use crate::settings_page::{
    cancel_delete_wot, confirm_delete_wot, field_border, group, hairline, pick_wot,
    request_delete_wot, row_control, text_field, wipe_pill, wot_delete_ready, wrap,
};
use crate::*;

/// The wot the page shows: the chosen one if it still exists, else the
/// default wot, else the first in the roster.
pub(crate) fn selected_id(s: &State) -> Option<String> {
    let want = s.settings.wots_sel.as_deref();
    s.bots
        .iter()
        .find(|b| Some(b.id.as_str()) == want)
        .or_else(|| s.bots.iter().find(|b| b.is_default))
        .or_else(|| s.bots.first())
        .map(|b| b.id.clone())
}

/// The draft differs from the persona it was loaded from.
pub(crate) fn persona_dirty(s: &State) -> bool {
    s.settings.persona_draft.text != s.settings.persona_base
}

/// Load `id`'s persona into the editor, stashing an unsaved draft of the
/// wot being left so coming back restores it.
fn load(s: &mut State, id: &str) {
    let st = &mut s.settings;
    if !st.persona_for.is_empty() && st.persona_draft.text != st.persona_base {
        st.persona_stash.insert(
            st.persona_for.clone(),
            (st.persona_base.clone(), st.persona_draft.text.clone()),
        );
    }
    let saved = s
        .bots
        .iter()
        .find(|b| b.id == id)
        .map(|b| b.agents_md.clone())
        .unwrap_or_default();
    let name = s
        .bot(id)
        .map(|b| b.display_name.clone())
        .unwrap_or_default();
    let st = &mut s.settings;
    let (base, text) = st
        .persona_stash
        .remove(id)
        .unwrap_or_else(|| (saved.clone(), saved));
    st.persona_for = id.to_string();
    st.name_draft = TextEdit::new(name);
    st.name_error.clear();
    st.persona_base = base;
    st.persona_draft = TextEdit::new(text);
    st.persona_busy = false;
    st.persona_status.clear();
    st.persona_error = false;
}

/// Per-poll upkeep (cheap: a few string compares): keep the editor on the
/// selected wot, and follow a persona changed elsewhere (another client,
/// or the default wot's `wots edit`) while there is no local draft.
pub(crate) fn sync(s: &mut State) {
    let Some(id) = selected_id(s) else {
        return;
    };
    if s.settings.persona_for != id {
        load(s, &id);
        return;
    }
    if s.settings.persona_busy || persona_dirty(s) {
        return;
    }
    if let Some(b) = s.bots.iter().find(|b| b.id == id)
        && b.agents_md != s.settings.persona_base
    {
        s.settings.persona_base = b.agents_md.clone();
        s.settings.persona_draft = TextEdit::new(b.agents_md.clone());
    }
}

/// Roster press: show `id` (closing any open delete confirm).
pub(crate) fn select(s: &mut State, id: &str) {
    if s.settings.wot_delete.as_deref().is_some_and(|d| d != id) {
        cancel_delete_wot(s);
    }
    s.settings.wots_sel = Some(id.to_string());
    if s.settings.persona_for != id {
        load(s, id);
    }
}

pub(crate) fn revert_persona(s: &mut State) {
    let st = &mut s.settings;
    st.persona_draft = TextEdit::new(st.persona_base.clone());
    st.persona_status.clear();
    st.persona_error = false;
}

/// Send `update_bot` for the draft. Demo mode applies it locally.
pub(crate) fn save_persona(s: &mut State) {
    let id = s.settings.persona_for.clone();
    if id.is_empty() || s.settings.persona_busy || !persona_dirty(s) {
        return;
    }
    let body = s.settings.persona_draft.text.clone();
    if s.demo {
        if let Some(b) = s.bots.iter_mut().find(|b| b.id == id) {
            b.agents_md = body.clone();
        }
        persona_saved(s, &id);
        return;
    }
    let req_id = s.next_req();
    if send_op_with_id(
        s,
        req_id.clone(),
        serde_json::json!({ "type": "update_bot", "bot": id, "agents_md": body }),
    ) {
        s.pending.insert(req_id, ("update_bot".to_string(), id));
        s.settings.persona_busy = true;
        s.settings.persona_status = "Saving\u{2026}".into();
        s.settings.persona_error = false;
    } else {
        s.settings.persona_status = "Couldn't reach wotd \u{2014} your edit is kept here.".into();
        s.settings.persona_error = true;
    }
}

/// Ack of a tracked `update_bot`: the draft is now the saved persona.
pub(crate) fn persona_saved(s: &mut State, id: &str) {
    if let Some(b) = s.bots.iter_mut().find(|b| b.id == id)
        && s.settings.persona_for == id
    {
        b.agents_md = s.settings.persona_draft.text.clone();
    }
    let st = &mut s.settings;
    if st.persona_for == id {
        st.persona_base = st.persona_draft.text.clone();
        st.persona_busy = false;
        st.persona_status = "Saved \u{2014} applies from its next turn.".into();
        st.persona_error = false;
    }
    let _ = send_op(s, serde_json::json!({ "type": "list_bots" }));
}

/// A refused `update_bot` (too large, wot gone): keep the draft, say why.
pub(crate) fn persona_failed(s: &mut State, message: &str) {
    s.settings.persona_busy = false;
    s.settings.persona_status = format!("Not saved: {message}");
    s.settings.persona_error = true;
}

/// First persona line that is not a heading, for the roster row.
pub(crate) fn persona_blurb(md: &str) -> String {
    let line = md
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .unwrap_or("No persona yet.");
    let mut out: String = line.chars().take(90).collect();
    if line.chars().count() > 90 {
        out.push('\u{2026}');
    }
    out
}

/// State word + semantic colour for a wot's live status.
fn state_word(status: &str) -> (&'static str, Option<&'static str>) {
    match status {
        "running" => ("Working", None),
        "awaiting_approval" => ("Needs approval", Some(AMBER)),
        "paused" => ("Paused", Some(AMBER)),
        "error" | "failed" => ("Error", Some(RED)),
        _ => ("Idle", None),
    }
}

/// The wot's live status as the sidebar shows it: its own sessions
/// (approval first, then running, then paused) win over the daemon's
/// aggregated `Bot.status`.
pub(crate) fn live_status<'a>(s: &'a State, b: &'a Bot) -> &'a str {
    let mine = || {
        s.sessions
            .iter()
            .filter(|x| x.bot == b.id && feeds_wot_row(x))
    };
    for want in ["awaiting_approval", "running", "paused"] {
        if mine().any(|x| x.status == want) {
            return want;
        }
    }
    &b.status
}

fn sessions_of(s: &State, id: &str) -> usize {
    s.sessions
        .iter()
        .filter(|x| x.bot == id && !matches!(x.kind.as_deref(), Some("sub" | "job" | "work")))
        .count()
}

/// Small neutral pill naming a fact ("Default", "Edited").
fn chip(key: &str, label: &str) -> El {
    el().key(key.to_string())
        .h(20.0)
        .px(8.0)
        .center()
        .radius(R_CHIP)
        .border(1.0, c(BORDER3))
        .child(
            text(label.to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
}

/// State chip: 7 px dot + word. The dot is the wot's own light colour
/// while it works (its own row only), semantic amber/red otherwise.
fn state_chip(key: &str, b: &Bot, status: &str) -> El {
    let (word, semantic) = state_word(status);
    let dot = match (status, semantic) {
        ("running", _) => fixed(b.look.light.as_str()),
        (_, Some(col)) => c(col),
        _ => c(MUTED),
    };
    row()
        .key(key.to_string())
        .gap(6.0)
        .center_y()
        .child(
            el().key(format!("{key}/dot"))
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(dot)
                .motion(motion::SNAP),
        )
        .child(
            text(word.to_string())
                .font(body(13.0, 400.0))
                .color(c(TEXT3)),
        )
}

fn roster_row(s: &State, b: &Bot, idx: usize, selected: bool) -> El {
    let id = b.id.clone();
    let key = format!("wots-row-{id}");
    let edited = (s.settings.persona_for == id && persona_dirty(s))
        || s.settings.persona_stash.contains_key(&id);
    let mut name = row().key(format!("{key}/name")).gap(8.0).center_y().child(
        text(b.label())
            .font(body(13.5, 600.0))
            .color(c(TEXT))
            .shrink()
            .min_w(0.0)
            .truncate(),
    );
    if b.is_default {
        name = name.child(chip(&format!("{key}/default"), "Default"));
    }
    if edited {
        name = name.child(chip(&format!("{key}/edited"), "Unsaved"));
    }
    let mut item = el()
        .key(key.clone())
        .role("button")
        .label(format!("Show {}", b.label()))
        .focus_ring(1.5, 2.0, c(TEXT))
        .w_full()
        .radius(R_CONTROL)
        .hover_fill(c(if selected { BUBBLE_BOT } else { SURFACE2 }))
        .press_scale(0.98)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_delay(idx as f32 * 0.03)
        .on_press(move |st: &mut State| select(st, &id));
    if selected {
        item = item.child(
            el().key("sel-pill")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(R_CONTROL - 3.0)
                .fill(c(BUBBLE_BOT))
                .matched("wots-roster-selection")
                .matched_in_place()
                .matched_motion(motion::SNAP),
        );
    }
    item.child(
        row()
            .key(format!("{key}/inner"))
            .w_full()
            .center_y()
            .gap(12.0)
            .px(12.0)
            .py(10.0)
            .child(avatar(b, 28.0, idx, live_status(s, b) == "running"))
            .child(
                col()
                    .key(format!("{key}/texts"))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(name)
                    .child(
                        text(persona_blurb(&b.agents_md))
                            .key(format!("{key}/blurb"))
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .truncate(),
                    ),
            )
            .child(state_chip(&format!("{key}/state"), b, live_status(s, b)))
            .child(icons::icon(
                &format!("{key}/chev"),
                icons::Icon::ChevronRight,
                14.0,
                c(if selected { TEXT2 } else { MUTED }),
            )),
    )
}

fn roster(s: &State, sel: Option<&str>) -> El {
    let count = s.bots.len();
    let head = row()
        .key("wots-roster-head")
        .w_full()
        .center_y()
        .gap(12.0)
        .child(
            col()
                .key("wots-roster-head-texts")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Your wots".to_string())
                        .font(body(13.0, 600.0))
                        .color(c(TEXT2)),
                )
                .child(wrap(
                    "wots-roster-sub",
                    &match count {
                        0 => "No wots yet.".to_string(),
                        1 => "1 wot. Each has its own persona, workspace, memory and skills."
                            .to_string(),
                        n => format!(
                            "{n} wots. Each has its own persona, workspace, memory and skills."
                        ),
                    },
                )),
        )
        .child(mini_pill(
            "wots-new",
            "New wot",
            true,
            crate::wot_admin::open_new,
        ));
    let mut card = col()
        .key("wots-roster-block")
        .w_full()
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER))
        .px(4.0)
        .py(4.0)
        .gap(2.0);
    if s.bots.is_empty() {
        card = card.child(
            col()
                .key("wots-roster-empty")
                .w_full()
                .px(12.0)
                .py(16.0)
                .child(wrap(
                    "wots-roster-empty-text",
                    "No wots yet. Create one to give it a persona and its own workspace.",
                )),
        );
    }
    for (i, b) in s.bots.iter().enumerate() {
        card = card.child(roster_row(s, b, i, Some(b.id.as_str()) == sel));
    }
    col()
        .key("wots-roster")
        .w_full()
        .gap(8.0)
        .child(head)
        .child(card)
}

fn identity(s: &State, b: &Bot, idx: usize) -> El {
    let id = &b.id;
    let sessions = sessions_of(s, id);
    let (word, _) = state_word(live_status(s, b));
    let meta = format!(
        "@{id} \u{00b7} {word} \u{00b7} {sessions} session{}",
        if sessions == 1 { "" } else { "s" }
    );
    let mut title = row().key("wots-detail-title").gap(8.0).center_y().child(
        text(b.label())
            .font(body(20.0, 600.0))
            .color(c(TEXT))
            .shrink()
            .min_w(0.0)
            .truncate(),
    );
    if b.is_default {
        title = title.child(chip("wots-detail-default", "Default"));
    }
    row()
        .key(format!("wots-detail-id-{id}"))
        .w_full()
        .center_y()
        .gap(12.0)
        .transition(enter_snap())
        .child(avatar(b, 28.0, idx, live_status(s, b) == "running"))
        .child(
            col()
                .key("wots-detail-id-texts")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(title)
                .child(
                    text(meta)
                        .key("wots-detail-meta")
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3))
                        .truncate(),
                ),
        )
        .child({
            let id = id.clone();
            mini_pill(
                "wots-detail-face",
                "Edit face",
                false,
                move |st: &mut State| crate::face_editor::open(st, &id),
            )
            .shrink()
        })
}

/// Save inside the wot's own page: its light colour, near-black label
/// (the one place its colour may fill a primary). Disabled = neutral.
fn save_button(b: &Bot, enabled: bool, busy: bool) -> El {
    let light = b.look.light.as_str();
    let label = if busy {
        "Saving\u{2026}"
    } else {
        "Save persona"
    };
    let mut btn = el()
        .key("wots-persona-save")
        .w(128.0)
        .h(34.0)
        .center()
        .radius(R_CONTROL)
        .fill(if enabled { fixed(light) } else { c(SURFACE2) })
        .border(1.0, if enabled { fixed(light) } else { c(BORDER2) })
        .motion(motion::SNAP);
    if enabled {
        btn = btn
            .role("button")
            .label(label.to_string())
            .focus_ring(1.5, 2.0, c(TEXT))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .on_press(save_persona);
    }
    btn.child(
        text(label.to_string())
            .font(body(13.5, 600.0))
            .color(if enabled {
                tc(Role::OnAccent)
            } else {
                c(TEXT3)
            }),
    )
}

fn persona_group(s: &State, b: &Bot) -> El {
    let st = &s.settings;
    let dirty = persona_dirty(s);
    let (bw, bc) = field_border(st.persona_draft.focused, false);
    let editor = text_input(&st.persona_draft, body(14.0, 400.0))
        .key("wots-persona-editor")
        .label(format!("Persona for {}", b.label()))
        .placeholder(
            "Who this wot is, what it works on, how it should reply\u{2026}",
            c(TEXT3),
        )
        .color(c(TEXT))
        .return_inserts_newline(true)
        .on_edit(|stt: &mut State| &mut stt.settings.persona_draft)
        .w_full()
        .h(280.0)
        .px(12.0)
        .py(10.0)
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(bw, c(bc))
        .motion(motion::SNAP);
    let (status, status_col) = if !st.persona_status.is_empty() {
        (
            st.persona_status.clone(),
            if st.persona_error { RED } else { TEXT3 },
        )
    } else if dirty {
        ("Unsaved changes".to_string(), TEXT2)
    } else {
        (
            format!(
                "{} characters \u{00b7} AGENTS.md",
                fmt_count(st.persona_draft.text.chars().count())
            ),
            TEXT3,
        )
    };
    let mut bar = row()
        .key("wots-persona-bar")
        .w_full()
        .center_y()
        .gap(12.0)
        .pt(12.0)
        .pb(10.0)
        .child(
            text(status)
                .key("wots-persona-status")
                .font(body(13.0, 400.0))
                .color(c(status_col))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if dirty && !st.persona_busy {
        bar = bar.child(mini_pill(
            "wots-persona-revert",
            "Revert",
            false,
            revert_persona,
        ));
    }
    bar = bar.child(save_button(b, dirty && !st.persona_busy, st.persona_busy));
    group(
        "wots-persona",
        "Persona",
        1,
        vec![
            col()
                .key("wots-persona-body")
                .w_full()
                .gap(8.0)
                .pt(12.0)
                .child(wrap(
                    "wots-persona-explain",
                    "Its standing identity (AGENTS.md), sent with every turn. Edits apply from its next turn, in every session.",
                ))
                .child(editor)
                .child(bar),
        ],
    )
}

fn fmt_count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Save the name field as `persona_for`'s display name.
fn save_name(s: &mut State) {
    let id = s.settings.persona_for.clone();
    let name = s.settings.name_draft.text.clone();
    match crate::wot_admin::rename_bot(s, &id, &name) {
        Ok(()) => s.settings.name_error.clear(),
        Err(e) => s.settings.name_error = e,
    }
}

fn name_group(s: &State, b: &Bot) -> El {
    let st = &s.settings;
    let mut line = row()
        .key("wots-name-row")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            col().key("wots-name-field").grow(1.0).min_w(0.0).child(
                crate::settings_page::text_field(
                    "wots-name",
                    &st.name_draft,
                    "Display name",
                    &b.id,
                    |st: &mut State| &mut st.settings.name_draft,
                )
                .on_submit(|st: &mut State, _tx: &mut Tx| save_name(st)),
            ),
        );
    if st.name_draft.text.trim() != b.display_name {
        line = line.child(mini_pill("wots-name-save", "Rename", false, save_name));
    }
    let mut body_col = col()
        .key("wots-name-body")
        .w_full()
        .gap(8.0)
        .pt(12.0)
        .pb(12.0)
        .child(wrap(
            "wots-name-explain",
            &format!("Shown in the app. It is still mentioned as @{}.", b.id),
        ))
        .child(line);
    if !st.name_error.is_empty() {
        body_col = body_col.child(
            text(st.name_error.clone())
                .key("wots-name-error")
                .font(body(13.0, 400.0))
                .color(c(RED)),
        );
    }
    group("wots-name-group", "Name", 1, vec![body_col])
}

fn default_group(b: &Bot) -> El {
    let control = if b.is_default {
        chip("wots-default-current", "Current default")
    } else {
        let id = b.id.clone();
        mini_pill("wots-make-default", "Make default", false, move |st| {
            pick_wot(st, &id)
        })
    };
    group(
        "wots-defaults",
        "Default wot",
        2,
        vec![row_control(
            "wots-default-row",
            if b.is_default {
                "New chats start with this wot"
            } else {
                "Start new chats with this wot"
            },
            "The default wot also creates, edits and deletes other wots for you, with your approval.",
            control,
        )],
    )
}

fn danger(s: &State, b: &Bot) -> El {
    let st = &s.settings;
    let id = b.id.clone();
    let open = st.wot_delete.as_deref() == Some(id.as_str());
    let summary = if b.is_default {
        "The default wot can't be deleted. Make another wot the default first."
    } else {
        "Permanently removes its persona, workspace, sessions, jobs and private memory."
    };
    let opener = {
        let id = id.clone();
        wipe_pill(
            "wots-delete",
            "Delete\u{2026}",
            !b.is_default && !open,
            false,
            move |stt: &mut State| request_delete_wot(stt, &id),
        )
    };
    let mut rows = vec![row_control(
        "wots-delete-row",
        &format!("Delete {}", b.label()),
        summary,
        opener,
    )];
    if open {
        let ready = wot_delete_ready(&st.wot_delete_text.text, &id) && !st.wot_delete_busy;
        let mut panel = col()
            .key("settings-wot-delete-panel")
            .w_full()
            .gap(8.0)
            .py(12.0)
            .transition(enter_snap())
            .child(wrap(
                "settings-wot-delete-explain",
                &format!("This can't be undone. Type {id} to confirm."),
            ))
            .child(text_field(
                "settings-wot-delete-text",
                &st.wot_delete_text,
                "Type the wot's name to confirm",
                &id,
                |stt: &mut State| &mut stt.settings.wot_delete_text,
            ));
        if !st.wot_delete_error.is_empty() {
            panel = panel.child(
                text(st.wot_delete_error.clone())
                    .key("settings-wot-delete-error")
                    .font(body(13.0, 400.0))
                    .color(c(RED)),
            );
        }
        panel = panel.child(
            row()
                .key("settings-wot-delete-actions")
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(wipe_pill(
                    "settings-wot-delete-cancel",
                    "Cancel",
                    !st.wot_delete_busy,
                    false,
                    cancel_delete_wot,
                ))
                .child(wipe_pill(
                    "settings-wot-delete-confirm",
                    if st.wot_delete_busy {
                        "Deleting\u{2026}"
                    } else {
                        "Delete wot"
                    },
                    ready,
                    true,
                    confirm_delete_wot,
                )),
        );
        rows.push(panel);
    }
    group("wots-danger", "Danger zone", 3, rows)
}

/// The whole Wots pane body (below the Settings header).
pub fn view(s: &State) -> El {
    let sel = selected_id(s);
    let mut page = col()
        .key("wots-page")
        .w_full()
        .gap(24.0)
        .child(roster(s, sel.as_deref()));
    if let Some((idx, b)) = s
        .bots
        .iter()
        .enumerate()
        .find(|(_, b)| Some(b.id.as_str()) == sel.as_deref())
    {
        page = page.child(
            col()
                .key(format!("wots-detail-{}", b.id))
                .w_full()
                .gap(20.0)
                .child(hairline("wots-detail-rule"))
                .child(identity(s, b, idx))
                .child(name_group(s, b))
                .child(persona_group(s, b))
                .child(default_group(b))
                .child(danger(s, b)),
        );
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurb_skips_headings_and_clamps() {
        assert_eq!(persona_blurb("# Ada\n\nWrites code."), "Writes code.");
        assert_eq!(persona_blurb(""), "No persona yet.");
        let long = "x".repeat(120);
        assert_eq!(persona_blurb(&long).chars().count(), 91);
    }

    #[test]
    fn counts_are_comma_grouped() {
        assert_eq!(fmt_count(7), "7");
        assert_eq!(fmt_count(1234), "1,234");
        assert_eq!(fmt_count(1_234_567), "1,234,567");
    }

    #[test]
    fn drafts_survive_switching_wots_and_save_applies_locally_in_demo() {
        let mut s = crate::demo_state();
        assert!(s.bots.len() >= 2);
        let a = s.bots[0].id.clone();
        let b = s.bots[1].id.clone();
        select(&mut s, &a);
        s.settings.persona_draft = TextEdit::new("draft for a");
        assert!(persona_dirty(&s));
        select(&mut s, &b);
        assert_eq!(s.settings.persona_for, b);
        assert!(!persona_dirty(&s));
        assert!(s.settings.persona_stash.contains_key(&a));
        select(&mut s, &a);
        assert_eq!(s.settings.persona_draft.text, "draft for a");
        save_persona(&mut s);
        assert!(!persona_dirty(&s));
        let saved = s.bots.iter().find(|x| x.id == a).unwrap();
        assert_eq!(saved.agents_md, "draft for a");
        revert_persona(&mut s);
        assert_eq!(s.settings.persona_draft.text, "draft for a");
    }

    #[test]
    fn sync_follows_an_outside_edit_only_without_a_draft() {
        let mut s = crate::demo_state();
        let a = s.bots[0].id.clone();
        select(&mut s, &a);
        s.bots[0].agents_md = "changed elsewhere".into();
        sync(&mut s);
        assert_eq!(s.settings.persona_draft.text, "changed elsewhere");
        s.settings.persona_draft = TextEdit::new("mine");
        s.bots[0].agents_md = "changed again".into();
        sync(&mut s);
        assert_eq!(s.settings.persona_draft.text, "mine", "draft kept");
    }

    #[test]
    fn a_refused_save_keeps_the_draft_and_says_why() {
        let mut s = crate::demo_state();
        let a = s.bots[0].id.clone();
        select(&mut s, &a);
        s.settings.persona_draft = TextEdit::new("too big");
        s.settings.persona_busy = true;
        persona_failed(&mut s, "Persona is too large");
        assert!(!s.settings.persona_busy && s.settings.persona_error);
        assert_eq!(s.settings.persona_draft.text, "too big");
        assert!(s.settings.persona_status.contains("too large"));
    }
}
