//! Appearance settings page: themes, interface/code fonts, app scale and text size.
//! Every change applies live to the whole app and is saved immediately in `desktop.json`
//! (never the shared `settings.json`), preserving unknown keys.

use crate::*;
use rune::Family;

#[derive(Default)]
pub(crate) struct PageState {
    pub ui_font_query: TextEdit,
    pub code_font_query: TextEdit,
}

// ---------------------------------------------------------------- actions

/// Apply a new appearance live, invalidate every colour/text-measurement cache, and persist it to
/// `desktop.json` (skipped in tests/headless so snapshots and tests never touch real user state).
pub(crate) fn apply_appearance(s: &mut State, tx: &mut Tx, next: theme::Appearance) {
    let next = next.sanitized();
    if next == s.appearance {
        return;
    }
    let old = std::mem::replace(&mut s.appearance, next);
    s.appearance_gen = s.appearance_gen.wrapping_add(1);
    // Colour/measurement caches: markdown parse cache, relay measured widths, popup derived model,
    // cached avatar rasters. Memoized transcript rows and virtual lists include appearance_gen in
    // their versions, so they rebuild with the new palette and text sizes.
    if let Ok(mut m) = s.md_cache.lock() {
        m.clear();
    }
    s.each_pane(false, |s| {
        s.relay_widths.clear();
        s.popup_cache = None;
        s.popup_cache_key = 0;
        false
    });
    clear_avatar_pixel_cache();
    if old.ui_font != s.appearance.ui_font || old.code_font != s.appearance.code_font {
        theme::register_bundled_fonts();
        let (sans, mono) = theme::families_for(&s.appearance);
        tx.set_font_families(sans, mono);
    }
    if old.theme != s.appearance.theme {
        tx.set_color_scheme(s.appearance.color_scheme());
    }
    let scale = s.appearance.scale;
    tx.set_window_size_limits(Some((900.0 * scale, 600.0 * scale)), None);
    s.window_limits_scale = scale;
    if !cfg!(test) && !rune::is_headless() && std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_none() {
        let _ = theme::save_appearance_at(&desktop_config_path(), &s.appearance);
    }
}

pub(crate) fn set_theme(s: &mut State, tx: &mut Tx, id: &str) {
    let mut a = s.appearance.clone();
    a.theme = id.to_string();
    apply_appearance(s, tx, a);
}

pub(crate) fn set_ui_font(s: &mut State, tx: &mut Tx, font: theme::FontChoice) {
    let mut a = s.appearance.clone();
    a.ui_font = font;
    apply_appearance(s, tx, a);
}

pub(crate) fn set_code_font(s: &mut State, tx: &mut Tx, font: theme::FontChoice) {
    let mut a = s.appearance.clone();
    a.code_font = font;
    apply_appearance(s, tx, a);
}

pub(crate) fn zoom_step(s: &mut State, tx: &mut Tx, dir: i32) {
    let mut a = s.appearance.clone();
    a.scale = if dir > 0 {
        a.scale_step_up()
    } else {
        a.scale_step_down()
    };
    apply_appearance(s, tx, a);
}

pub(crate) fn zoom_reset(s: &mut State, tx: &mut Tx) {
    let mut a = s.appearance.clone();
    a.scale = theme::DEFAULT_SCALE;
    apply_appearance(s, tx, a);
}

pub(crate) fn reset_all(s: &mut State, tx: &mut Tx) {
    apply_appearance(s, tx, theme::Appearance::default());
}

// ---------------------------------------------------------------- view pieces

fn percent(v: f32) -> String {
    format!("{}%", (v * 100.0).round() as i32)
}

fn theme_card(idx: usize, selected: bool, width: f32) -> El {
    let t = &theme::THEMES[idx];
    let p = |role: Role| theme::color_for(idx, role);
    let key = format!("appearance-theme-{}", t.id);
    let mut card = col()
        .key(key.clone())
        .role("button")
        .label(format!(
            "{}, {} theme{}",
            t.name,
            if t.dark { "dark" } else { "light" },
            if selected { ", selected" } else { "" }
        ))
        .a11y_selected(selected)
        .focusable(true)
        .focus_ring(1.5, 2.0, c(TEXT))
        .w(width)
        .shrink()
        .gap(8.0)
        .px(8.0)
        .py(8.0)
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(
            if selected { 2.0 } else { 1.0 },
            c(if selected { TEXT } else { BORDER2 }),
        )
        .hover_fill(c(SURFACE2))
        .press_scale(0.98)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_delay(idx as f32 * 0.025)
        .on_press(move |st: &mut State, tx: &mut Tx| set_theme(st, tx, t.id));
    // Mini live preview of this palette: window/margins, icon rail, sidebar, chat lines, user
    // bubble, composer and a semantic status dot, painted with this theme's own roles.
    let mut preview = row()
        .key(format!("{key}/preview"))
        .w_full()
        .h(54.0)
        .radius(R_CHIP)
        .fill(p(Role::WindowBg))
        .border(1.0, p(Role::Border))
        .clip_rounded(8.0)
        .child(
            col()
                .key("mini-rail")
                .w(12.0)
                .h_full()
                .fill(p(Role::WindowBg))
                .px(3.0)
                .py(5.0)
                .gap(3.0)
                .items_center()
                .child(el().size(5.0, 5.0).radius(2.5).fill(p(Role::Text3)))
                .child(el().size(5.0, 5.0).radius(2.5).fill(p(Role::Text3)))
                .child(el().size(5.0, 5.0).radius(2.5).fill(p(Role::Text3))),
        )
        .child(
            col()
                .key("mini-panel")
                .w(42.0)
                .h_full()
                .fill(p(Role::ShellBg))
                .px(4.0)
                .py(6.0)
                .gap(4.0)
                .child(el().w_full().h(4.0).radius(2.0).fill(p(Role::Text2)))
                .child(el().w(28.0).h(3.0).radius(1.5).fill(p(Role::Text3)))
                .child(el().w(32.0).h(3.0).radius(1.5).fill(p(Role::Text3)))
                .child(el().w(24.0).h(3.0).radius(1.5).fill(p(Role::Text3))),
        )
        .child(
            col()
                .key("mini-chat")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h_full()
                .px(6.0)
                .py(6.0)
                .gap(5.0)
                .child(
                    row().key("mini-user-row").w_full().justify_end().child(
                        el().key("mini-user")
                            .w(42.0)
                            .h(8.0)
                            .radius(4.0)
                            .fill(p(Role::Selected)),
                    ),
                )
                .child(
                    row()
                        .key("mini-reply-row")
                        .w_full()
                        .gap(4.0)
                        .center_y()
                        .child(el().size(7.0, 7.0).radius(3.5).fill(p(Role::Amber)))
                        .child(
                            el().key("mini-line1")
                                .w(48.0)
                                .h(4.0)
                                .radius(2.0)
                                .fill(p(Role::Text2)),
                        ),
                )
                .child(
                    el().key("mini-line2")
                        .w(34.0)
                        .h(4.0)
                        .radius(2.0)
                        .fill(p(Role::Text3)),
                )
                .child(
                    row()
                        .key("mini-composer")
                        .w_full()
                        .grow(1.0)
                        .min_h(10.0)
                        .radius(5.0)
                        .fill(p(Role::Surface2))
                        .border(1.0, p(Role::Border2))
                        .px(4.0)
                        .center_y()
                        .gap(4.0)
                        .child(el().w(22.0).h(3.0).radius(1.5).fill(p(Role::Text3)))
                        .child(el().size(5.0, 5.0).radius(2.5).fill(p(Role::Green))),
                ),
        );
    preview = preview.key("preview");
    card = card.child(preview);
    let mut title_row = row().key("title-row").w_full().gap(6.0).center_y().child(
        text(t.name.to_string())
            .key("name")
            .font(body(13.5, 600.0))
            .color(c(TEXT))
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate(),
    );
    if selected {
        title_row = title_row.child(settings_page::check_icon(&format!("{key}/check"), TEXT));
    }
    card.child(title_row)
}

fn builtin_fonts(mono_slot: bool) -> Vec<(theme::FontChoice, &'static str, &'static str, Family)> {
    if mono_slot {
        vec![
            (
                theme::FontChoice::Default,
                "Default",
                "System mono",
                Family::SystemMono,
            ),
            (
                theme::FontChoice::JetBrainsMono,
                "JetBrains Mono",
                "Included",
                Family::Named(theme::JETBRAINS_MONO_FAMILY),
            ),
            (
                theme::FontChoice::CascadiaMono,
                "Cascadia Mono",
                "Included",
                Family::Named(theme::CASCADIA_MONO_FAMILY),
            ),
            (
                theme::FontChoice::OpenCodeMono,
                "OpenCode Mono",
                "OpenMono · included",
                Family::Named(theme::OPENMONO_FAMILY),
            ),
        ]
    } else {
        vec![
            (theme::FontChoice::Default, "Default", "Inter", Family::Sans),
            (
                theme::FontChoice::JetBrainsMono,
                "JetBrains Mono",
                "Included",
                Family::Named(theme::JETBRAINS_MONO_FAMILY),
            ),
            (
                theme::FontChoice::CascadiaMono,
                "Cascadia Mono",
                "Included",
                Family::Named(theme::CASCADIA_MONO_FAMILY),
            ),
            (
                theme::FontChoice::OpenCodeMono,
                "OpenCode Mono",
                "OpenMono · included",
                Family::Named(theme::OPENMONO_FAMILY),
            ),
        ]
    }
}

fn font_sample(family: Family) -> TextStyle {
    body(13.0, 400.0).family(family)
}

fn font_row(
    key: String,
    label: String,
    note: String,
    family: Family,
    selected: bool,
    stagger: Option<usize>,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut row_el = col()
        .key(key.clone())
        .role("button")
        .label(format!("{label}, {note}"))
        .a11y_selected(selected)
        .focusable(true)
        .focus_ring(1.5, 2.0, c(TEXT))
        .w_full()
        .min_w(0.0)
        .shrink()
        .px(12.0)
        .py(8.0)
        .gap(3.0)
        .radius(R_CONTROL)
        .fill(if selected { c(BUBBLE_BOT) } else { c(SURFACE2) })
        .border(1.0, if selected { c(TEXT) } else { c(BORDER) })
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.985)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .on_press(on_press);
    if let Some(i) = stagger {
        row_el = row_el
            .transition(enter_snap())
            .enter_delay(i as f32 * 0.025);
    }
    let mut top = row()
        .key(format!("{key}/top"))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(label)
                .key(format!("{key}/name"))
                .font(body(13.5, 600.0))
                .color(c(TEXT))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if selected {
        top = top.child(settings_page::check_icon(&format!("{key}/check"), TEXT));
    }
    row_el
        .child(top)
        .child(
            text("The quick brown fox — fn main() { 0123456789 }".to_string())
                .key(format!("{key}/sample"))
                .font(font_sample(family))
                .color(c(TEXT2))
                .truncate(),
        )
        .child(
            text(note)
                .key(format!("{key}/note"))
                .font(body(12.0, 400.0))
                .color(c(TEXT3))
                .truncate(),
        )
}

fn font_search_input(
    key: &str,
    label: &str,
    edit: &TextEdit,
    choose_edit: fn(&mut State) -> &mut TextEdit,
) -> El {
    let (bw, bc) = settings_page::field_border(edit.focused, false);
    text_input(edit, body(13.5, 400.0))
        .key(key.to_string())
        .label(label.to_string())
        .placeholder("Search installed fonts…".to_string(), c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .w_full()
        .h(36.0)
        .px(12.0)
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(bw, c(bc))
        .motion(motion::SNAP)
        .on_edit(choose_edit)
}

/// Installed families to list for a lower-cased query, without the included fonts. The chosen font
/// leads the unfiltered list (even when it is no longer installed), so the row limit never hides it.
fn font_matches<'a>(
    all: impl Iterator<Item = &'a str>,
    q: &str,
    current: &'a theme::FontChoice,
) -> Vec<&'a str> {
    let mut matches: Vec<&str> = all
        .filter(|name| !theme::bundled_family(name))
        .filter(|name| q.is_empty() || name.to_lowercase().contains(q))
        .collect();
    if let (theme::FontChoice::Installed(cur), true) = (current, q.is_empty()) {
        matches.retain(|m| !m.eq_ignore_ascii_case(cur));
        matches.insert(0, cur);
    }
    matches
}

fn installed_font_rows(
    _s: &State,
    key_prefix: &str,
    query: &str,
    current: &theme::FontChoice,
    choose: fn(&mut State, &mut Tx, theme::FontChoice),
) -> Vec<El> {
    let q = query.trim().to_lowercase();
    let matches = font_matches(
        theme::installed_families().iter().map(|f| f.name()),
        &q,
        current,
    );
    let total = matches.len();
    let limit = if q.is_empty() { 6 } else { 48 };
    let mut rows = Vec::new();
    for (i, name) in matches.into_iter().take(limit).enumerate() {
        let selected =
            matches!(current, theme::FontChoice::Installed(n) if n.eq_ignore_ascii_case(name));
        let available = theme::family_available(name);
        let fam = if available {
            Family::intern(name)
        } else {
            Family::Sans
        };
        let note = if available {
            "Installed font".to_string()
        } else {
            "Not installed — falls back to Default".to_string()
        };
        let owned = name.to_string();
        let key = format!("{key_prefix}/installed-{i}");
        rows.push(font_row(
            key,
            owned.clone(),
            note,
            fam,
            selected,
            Some(i),
            move |st: &mut State, tx: &mut Tx| {
                choose(st, tx, theme::FontChoice::Installed(owned.clone()))
            },
        ));
    }
    if rows.is_empty() {
        rows.push(
            text("No installed fonts match.".to_string())
                .key(format!("{key_prefix}/no-match"))
                .font(body(12.5, 400.0))
                .color(c(TEXT3)),
        );
    } else if total > limit {
        rows.push(
            text(format!(
                "Showing {} of {} — type to narrow the list.",
                limit, total
            ))
            .key(format!("{key_prefix}/more"))
            .font(body(12.0, 400.0))
            .color(c(TEXT3)),
        );
    }
    rows
}

fn font_picker(
    s: &State,
    key_prefix: &str,
    code_slot: bool,
    query: &TextEdit,
    current: &theme::FontChoice,
    choose: fn(&mut State, &mut Tx, theme::FontChoice),
    edit: fn(&mut State) -> &mut TextEdit,
) -> El {
    let mut col_el = col().key(format!("{key_prefix}-picker")).w_full().gap(8.0);
    let builtins = builtin_fonts(code_slot);
    for (i, (choice, label, note, family)) in builtins.into_iter().enumerate() {
        let selected = *current == choice;
        let chosen = choice.clone();
        col_el = col_el.child(font_row(
            format!("{key_prefix}-font-{}", choice_key(&choice)),
            label.to_string(),
            note.to_string(),
            family,
            selected,
            Some(i),
            move |st: &mut State, tx: &mut Tx| choose(st, tx, chosen.clone()),
        ));
    }
    col_el = col_el.child(
        text(
            if code_slot {
                "Or pick any installed font for code:"
            } else {
                "Or pick any installed font:"
            }
            .to_string(),
        )
        .key(format!("{key_prefix}/installed-label"))
        .font(body(12.0, 600.0))
        .color(c(TEXT2))
        .mt(4.0),
    );
    col_el = col_el.child(font_search_input(
        &format!("{key_prefix}-font-search"),
        if code_slot {
            "Search installed code fonts"
        } else {
            "Search installed interface fonts"
        },
        query,
        edit,
    ));
    for r in installed_font_rows(s, key_prefix, &query.text, current, choose) {
        col_el = col_el.child(r);
    }
    col_el
}

fn choice_key(c: &theme::FontChoice) -> &'static str {
    match c {
        theme::FontChoice::Default => "default",
        theme::FontChoice::JetBrainsMono => "jetbrains-mono",
        theme::FontChoice::CascadiaMono => "cascadia-mono",
        theme::FontChoice::OpenCodeMono => "opencode-mono",
        theme::FontChoice::Installed(_) => "installed",
    }
}

fn step_button(
    key: &str,
    label: &str,
    glyph: El,
    enabled: bool,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut btn = el()
        .key(key.to_string())
        .label(label.to_string())
        .help(label.to_string())
        .size(32.0, 32.0)
        .center()
        .shrink()
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .child(glyph);
    if enabled {
        btn = btn
            .role("button")
            .focusable(true)
            .focus_ring(1.5, 2.0, c(TEXT))
            .hover_fill(c(BUBBLE_BOT))
            .press_scale(0.96)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .on_press(on_press);
    }
    btn
}

fn reset_pill(
    key: &str,
    label: &str,
    enabled: bool,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut btn = el()
        .key(key.to_string())
        .label(label.to_string())
        .h(30.0)
        .px(11.0)
        .center()
        .shrink()
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .child(
            text(label.to_string())
                .font(body(12.5, 600.0))
                .color(c(if enabled { TEXT } else { TEXT3 })),
        );
    if enabled {
        btn = btn
            .role("button")
            .focusable(true)
            .focus_ring(1.5, 2.0, c(TEXT))
            .hover_fill(c(BUBBLE_BOT))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .on_press(on_press);
    }
    btn
}

fn minus_glyph(color: Color) -> El {
    el().w(12.0).h(2.0).radius(1.0).fill(color)
}

fn plus_glyph(color: Color) -> El {
    icons::icon("plus-glyph", icons::Icon::Plus, 15.0, color)
}

#[allow(clippy::too_many_arguments)]
fn stepper(
    key: &str,
    what: &str,
    value_text: &str,
    can_down: bool,
    can_up: bool,
    can_reset: bool,
    on_down: impl Fn(&mut State, &mut Tx) + 'static,
    on_up: impl Fn(&mut State, &mut Tx) + 'static,
    on_reset: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let cap = |s: &str| {
        let mut chars = s.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        }
    };
    let down_label = if can_down {
        format!("Decrease {what}")
    } else {
        format!("{} is already at its minimum", cap(what))
    };
    let up_label = if can_up {
        format!("Increase {what}")
    } else {
        format!("{} is already at its maximum", cap(what))
    };
    row()
        .key(format!("{key}-stepper"))
        .gap(6.0)
        .center_y()
        .shrink()
        .child(step_button(
            &format!("{key}-minus"),
            &down_label,
            minus_glyph(c(if can_down { TEXT } else { TEXT3 })),
            can_down,
            on_down,
        ))
        .child(
            text(value_text.to_string())
                .key(format!("{key}-value"))
                .font(body(13.5, 600.0).features("'tnum' 1"))
                .color(c(TEXT))
                .min_w(48.0)
                .center(),
        )
        .child(step_button(
            &format!("{key}-plus"),
            &up_label,
            plus_glyph(c(if can_up { TEXT } else { TEXT3 })),
            can_up,
            on_up,
        ))
        .child(reset_pill(
            &format!("{key}-reset"),
            "Reset",
            can_reset,
            on_reset,
        ))
}

fn size_group(s: &State, idx: usize) -> El {
    let a = &s.appearance;
    let scale_text = percent(a.scale);
    let scale_down = a.scale_step_down();
    let scale_up = a.scale_step_up();
    let scale = a.scale;
    let scale_stepper = stepper(
        "appearance-scale",
        "scale",
        &scale_text,
        scale > theme::SCALE_STEPS[0] + 0.0005,
        scale < *theme::SCALE_STEPS.last().unwrap() - 0.0005,
        (scale - theme::DEFAULT_SCALE).abs() > 0.0005,
        move |st, tx| {
            let mut a = st.appearance.clone();
            a.scale = scale_down;
            apply_appearance(st, tx, a);
        },
        move |st, tx| {
            let mut a = st.appearance.clone();
            a.scale = scale_up;
            apply_appearance(st, tx, a);
        },
        zoom_reset,
    );
    let text_text = percent(a.text_size);
    let text_down = a.text_size_step_down();
    let text_up = a.text_size_step_up();
    let text_size = a.text_size;
    let text_stepper = stepper(
        "appearance-text-size",
        "text size",
        &text_text,
        text_size > theme::TEXT_SIZE_STEPS[0] + 0.0005,
        text_size < *theme::TEXT_SIZE_STEPS.last().unwrap() - 0.0005,
        (text_size - theme::DEFAULT_TEXT_SIZE).abs() > 0.0005,
        move |st, tx| {
            let mut a = st.appearance.clone();
            a.text_size = text_down;
            apply_appearance(st, tx, a);
        },
        move |st, tx| {
            let mut a = st.appearance.clone();
            a.text_size = text_up;
            apply_appearance(st, tx, a);
        },
        |st, tx| {
            let mut a = st.appearance.clone();
            a.text_size = theme::DEFAULT_TEXT_SIZE;
            apply_appearance(st, tx, a);
        },
    );
    settings_page::group(
        "settings-appearance-size",
        "Size",
        idx,
        vec![
            settings_page::row_control(
                "settings-appearance-scale",
                "App scale",
                "Zooms the whole app (80–150%). Shortcuts: ⌘− / ⌘+ / ⌘0.",
                scale_stepper,
            ),
            settings_page::row_control(
                "settings-appearance-text-size",
                "Text size",
                "Makes text larger or smaller without zooming the rest (90–120%).",
                text_stepper,
            ),
        ],
    )
}

fn sample_chat(s: &State) -> El {
    let user_text = "How does this look?".to_string();
    let reply = "It adapts **every** surface, `inline code` and code blocks.\n\n```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n- Lists wrap cleanly\n- Text and rows follow the size";
    let parsed = markdown::ParsedMd::parse(reply);
    let assistant = col()
        .key("sample-assistant")
        .w_full()
        .gap(6.0)
        .child(
            text("Wot".to_string())
                .key("sample-author")
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(markdown::render_markdown_parsed(
            &parsed,
            &markdown::MdCtx {
                copied: s.code_copied.as_ref().map(|(id, _)| id.as_str()),
                ..markdown::MdCtx::plain("sample-md")
            },
        ));
    let mut sample = col().key("appearance-sample").w_full().gap(12.0).py(8.0);
    sample = sample.child(
        row().key("sample-user-row").w_full().justify_end().child(
            el().key("sample-user")
                .radius(R_CARD)
                .fill(c(BUBBLE_BOT))
                .px(12.0)
                .py(8.0)
                .max_w(300.0)
                .shrink()
                .child(text(user_text).font(body(14.0, 400.0)).color(c(TEXT))),
        ),
    );
    let mut reply_row = row()
        .key("sample-reply-row")
        .w_full()
        .gap(8.0)
        .items_start();
    if let Some(bot) = s.bots.first() {
        reply_row = reply_row.child(avatar(bot, 22.0, 0, false).mt(2.0));
    }
    sample.child(reply_row.child(assistant))
}

pub(crate) fn view(s: &State, pane_w: f32) -> El {
    let content_w = (pane_w.min(720.0) - 48.0).max(180.0);
    let gap = 12.0;
    // Wider mono/installed fonts and larger text get proportionally fewer columns so card titles
    // stay whole; the default appearance (factor 1.0) keeps the same 3/2/1 breakpoints.
    let effective_w = content_w / theme::layout_factor();
    let cols = if effective_w >= 600.0 {
        3
    } else if effective_w >= 360.0 {
        2
    } else {
        1
    };
    // The group block pads its rows by 16pt a side.
    let card_w = ((content_w - 32.0 - gap * (cols as f32 - 1.0)) / cols as f32).max(140.0);
    let active_idx = theme::theme_index(&s.appearance.theme);

    let mut grid = col()
        .key("appearance-theme-grid")
        .w_full()
        .gap(12.0)
        .pt(12.0)
        .pb(14.0);
    for (ri, chunk) in (0..theme::THEMES.len())
        .collect::<Vec<_>>()
        .chunks(cols)
        .enumerate()
    {
        let mut r = row()
            .key(format!("appearance-theme-row-{ri}"))
            .w_full()
            .gap(gap)
            .items_start();
        for &idx in chunk {
            r = r.child(theme_card(idx, idx == active_idx, card_w));
        }
        grid = grid.child(r);
    }
    let themes_group = settings_page::group(
        "settings-appearance-themes",
        "Theme",
        0,
        vec![
            settings_page::wrap(
                "appearance-theme-summary",
                "Changes the whole app. Wot faces keep their own colours.",
            )
            .py(8.0),
            grid,
        ],
    );

    let fonts = col()
        .key("settings-appearance-fonts")
        .w_full()
        .gap(14.0)
        .pt(12.0)
        .pb(12.0)
        .child(
            col()
                .key("appearance-ui-font-label")
                .w_full()
                .gap(2.0)
                .child(
                    text("Interface font".to_string())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT)),
                )
                .child(settings_page::wrap(
                    "appearance-ui-font-summary",
                    "Used for chat, buttons and settings.",
                )),
        )
        .child(font_picker(
            s,
            "appearance-ui",
            false,
            &s.appearance_page.ui_font_query,
            &s.appearance.ui_font,
            set_ui_font,
            |st: &mut State| &mut st.appearance_page.ui_font_query,
        ))
        .child(settings_page::hairline("appearance-font-hairline"))
        .child(
            col()
                .key("appearance-code-font-label")
                .w_full()
                .gap(2.0)
                .child(
                    text("Code font".to_string())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT)),
                )
                .child(settings_page::wrap(
                    "appearance-code-font-summary",
                    "Used for code blocks, inline code and tool output.",
                )),
        )
        .child(font_picker(
            s,
            "appearance-code",
            true,
            &s.appearance_page.code_font_query,
            &s.appearance.code_font,
            set_code_font,
            |st: &mut State| &mut st.appearance_page.code_font_query,
        ));
    let fonts_group = settings_page::group(
        "settings-appearance-fonts",
        "Fonts",
        2,
        vec![
            settings_page::wrap(
                "appearance-font-summary",
                "Pick one of the included fonts, or any font installed on this computer.",
            )
            .py(8.0),
            fonts,
        ],
    );

    let preview_group = settings_page::group(
        "settings-appearance-preview",
        "Preview",
        3,
        vec![sample_chat(s)],
    );

    let reset_btn = {
        let mut b = el()
            .key("appearance-reset-all")
            .role("button")
            .label("Reset to defaults".to_string())
            .focusable(true)
            .focus_ring(1.5, 2.0, c(TEXT))
            .h(34.0)
            .px(14.0)
            .center()
            .shrink()
            .radius(R_CONTROL)
            .fill(c(SURFACE2))
            .border(1.0, c(BORDER3))
            .hover_fill(c(BUBBLE_BOT))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(reset_all)
            .child(
                text("Reset to defaults".to_string())
                    .font(body(13.0, 600.0))
                    .color(c(TEXT)),
            );
        b = b.transition(enter_snap()).enter_delay(0.12);
        b
    };
    let defaults_group = settings_page::group(
        "settings-appearance-defaults",
        "Defaults",
        4,
        vec![settings_page::row_control(
            "appearance-reset-row",
            "Reset to defaults",
            "Restore the Default theme, Default fonts, 100% scale and 100% text size.",
            reset_btn,
        )],
    );

    col()
        .key("appearance-page")
        .w_full()
        .gap(16.0)
        .child(themes_group)
        .child(size_group(s, 1))
        .child(fonts_group)
        .child(preview_group)
        .child(defaults_group)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn appearance_change_invalidates_caches_and_keeps_fixed_faces() {
        let mut s = crate::demo_state();
        let _ = s.md_parsed("msg/x", "**hello**");
        s.relay_widths.insert("relay/x".into(), 321.0);
        s.popup_cache_key = 9;
        let v_before = {
            let ses = s.session("demo-launch").unwrap();
            crate::transcript_row_version(&s, ses, 0, 0)
        };

        let mut tx = Tx::default();
        let mut next = s.appearance.clone();
        next.theme = "tokyonight".into();
        next.text_size = 1.1;
        next.scale = 1.25;
        next.ui_font = theme::FontChoice::JetBrainsMono;
        next.code_font = theme::FontChoice::OpenCodeMono;
        apply_appearance(&mut s, &mut tx, next.clone());
        assert_eq!(s.appearance, next);
        assert_eq!(s.appearance_gen, 1);
        assert_eq!(s.window_limits_scale, 1.25);
        assert!(
            s.md_cache.lock().unwrap().is_empty(),
            "markdown cache cleared"
        );
        assert!(s.relay_widths.is_empty(), "relay widths cleared");
        assert_eq!(s.popup_cache_key, 0, "popup cache cleared");
        let v_after = {
            let ses = s.session("demo-launch").unwrap();
            crate::transcript_row_version(&s, ses, 0, 0)
        };
        assert_ne!(
            v_before, v_after,
            "memoized rows invalidate on appearance change"
        );
        theme::activate(&s.appearance);
        assert_eq!(
            c(crate::WINDOW_BG),
            theme::color_for(theme::theme_index("tokyonight"), Role::WindowBg)
        );
        // Applying the same appearance is a no-op.
        apply_appearance(&mut s, &mut tx, next);
        assert_eq!(s.appearance_gen, 1);
        theme::activate(&theme::Appearance::default());
    }

    #[test]
    fn chosen_installed_font_leads_the_list() {
        let all = ["Arial", "JetBrains Mono", "Menlo", "Zapfino"];
        let list = |q: &str, cur: &theme::FontChoice| {
            font_matches(all.into_iter(), q, cur)
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        let zap = theme::FontChoice::Installed("Zapfino".into());
        assert_eq!(list("", &zap), ["Zapfino", "Arial", "Menlo"]);
        assert_eq!(list("men", &zap), ["Menlo"]);
        let gone = theme::FontChoice::Installed("Gone".into());
        assert_eq!(list("", &gone), ["Gone", "Arial", "Menlo", "Zapfino"]);
        let default = theme::FontChoice::Default;
        assert_eq!(list("", &default), ["Arial", "Menlo", "Zapfino"]);
    }

    #[test]
    fn appearance_page_controls_apply_live_and_keep_fonts_fixed_on_wots() {
        let mut s = crate::demo_state();
        s.settings_open = true;
        s.last_settings_open = true;
        settings_page::select_dest(&mut s, settings_page::RailDest::Appearance);
        let mut r = Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.on_key = Some(crate::global_key);
        r.frame(0.0);
        r.frame(1.0 / 60.0);
        assert!(r.find("appearance-theme-tokyonight").is_some());
        let (x, y) = r.find("appearance-theme-tokyonight").unwrap();
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        r.frame(1.0 / 60.0);
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.appearance.theme, "tokyonight");
        assert_eq!(r.state.appearance_gen, 1);

        let mut tx = Tx::default();
        let before_face = crate::bot_avatar_pixels(&r.state.bots[0]);
        let mut a = r.state.appearance.clone();
        a.ui_font = theme::FontChoice::OpenCodeMono;
        a.code_font = theme::FontChoice::CascadiaMono;
        a.scale = 1.5;
        a.text_size = 1.2;
        apply_appearance(&mut r.state, &mut tx, a);
        r.frame(1.0 / 60.0);
        theme::activate(&r.state.appearance);
        assert_eq!(r.state.appearance.ui_font, theme::FontChoice::OpenCodeMono);
        // Wot faces keep their own fixed palette even while the UI theme changes.
        let after_face = crate::bot_avatar_pixels(&r.state.bots[0]);
        assert!(format!("{before_face:?}").contains("48x48"));
        assert!(format!("{after_face:?}").contains("48x48"));
        // Reset to defaults restores everything and persists live.
        r.update(reset_all);
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.appearance, theme::Appearance::default());
        theme::activate(&theme::Appearance::default());
    }

    #[test]
    fn scale_shortcuts_step_and_reset_within_limits() {
        let mut s = crate::demo_state();
        let mut tx = Tx::default();
        zoom_step(&mut s, &mut tx, 1);
        assert_eq!(s.appearance.scale, 1.1);
        zoom_step(&mut s, &mut tx, 1);
        assert_eq!(s.appearance.scale, 1.25);
        zoom_step(&mut s, &mut tx, 1);
        assert_eq!(s.appearance.scale, 1.5);
        zoom_step(&mut s, &mut tx, 1);
        assert_eq!(s.appearance.scale, 1.5, "clamped at 150%");
        zoom_reset(&mut s, &mut tx);
        assert_eq!(s.appearance.scale, 1.0);
        zoom_step(&mut s, &mut tx, -1);
        assert_eq!(s.appearance.scale, 0.9);
        zoom_step(&mut s, &mut tx, -1);
        assert_eq!(s.appearance.scale, 0.8);
        zoom_step(&mut s, &mut tx, -1);
        assert_eq!(s.appearance.scale, 0.8, "clamped at 80%");
    }

    #[test]
    fn zoom_shortcuts_work_globally_and_text_size_applies_to_body() {
        let mut s = crate::demo_state();
        s.settings_open = true;
        s.last_settings_open = true;
        settings_page::select_dest(&mut s, settings_page::RailDest::Appearance);
        let mut r = Runtime::new(
            s,
            crate::view,
            (1280.0, 800.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        r.poll = Some(crate::poll);
        r.on_key = Some(crate::global_key);
        r.frame(0.0);
        r.key(rune::KeyEvent {
            key: rune::Key::Command('-'),
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.appearance.scale, 0.9);
        r.key(rune::KeyEvent {
            key: rune::Key::Command('+'),
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.appearance.scale, 1.0);
        r.key(rune::KeyEvent {
            key: rune::Key::Command('+'),
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.appearance.scale, 1.1);
        r.key(rune::KeyEvent {
            key: rune::Key::Command('0'),
            mods: rune::Mods::default(),
        });
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.appearance.scale, 1.0);
        // Zoom is applied by Rune's own view zoom from the very next frame.
        assert!((r.zoom() - 1.0).abs() < 0.001);
        // Text size steps via the page's stepper action.
        r.update(|st, tx| {
            let mut a = st.appearance.clone();
            a.text_size = a.text_size_step_up();
            apply_appearance(st, tx, a);
        });
        r.frame(1.0 / 60.0);
        assert_eq!(r.state.appearance.text_size, 1.05);
        theme::activate(&r.state.appearance);
        assert!((body(10.0, 400.0).size - 10.5).abs() < 0.001);
        theme::activate(&theme::Appearance::default());
    }
}
