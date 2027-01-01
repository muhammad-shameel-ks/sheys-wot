//! The message composer: one rounded card with the text on top and a toolbar below it (attach on
//! the left; model and the Send/Stop slot on the right), plus whatever is open on its top edge.
use crate::*;

/// The field auto-grows line by line up to this many wrapped lines, then scrolls inside the
/// card with the caret kept in view: room for a pasted paragraph, with the transcript still
/// readable above it.
pub(crate) const MAX_LINES: usize = 6;
#[cfg(test)]
pub(crate) const LINE_H: f32 = 22.5;
pub(crate) const RADIUS: f32 = crate::R_MODAL;
/// Height of everything in the toolbar.
pub(crate) const CONTROL: f32 = 32.0;
const PAD: f32 = 10.0;
const PAD_TOP: f32 = 12.0;
const ROW_GAP: f32 = 8.0;
/// Space under the card.
const ZONE_BOTTOM: f32 = 16.0;
/// Card height at one line, and with the field at its cap (attachments come on top).
#[cfg(test)]
pub(crate) const MIN_H: f32 = PAD_TOP + LINE_H + ROW_GAP + CONTROL + PAD;
#[cfg(test)]
pub(crate) const MAX_H: f32 = MIN_H + (MAX_LINES - 1) as f32 * LINE_H;

/// The bar under a popup card, for `dismiss_outside`: pressing it leaves the popup open. The
/// card sits on the bar's top edge, so everything below it is the composer.
pub(crate) fn on_bar(p: &PointerEvent) -> bool {
    p.y > p.h && p.x >= -RADIUS && p.x <= p.w + RADIUS
}

/// The toolbar's right part under a panel card, where the model label sits: its own press
/// toggles the panel, so the outside-press must not close it first. `bottom` is the chat's.
pub(crate) fn on_toolbar(p: &PointerEvent, bottom: f32) -> bool {
    let toolbar = bottom - ZONE_BOTTOM - PAD - CONTROL;
    on_bar(p) && p.window_y >= toolbar && p.x >= p.w * 0.35
}

/// The composer with its popups, pinned under the transcript.
///
/// The slot state is derived from the real draft/running state (M13): Stop while running, else
/// Send, armed (the chat wot's light colour with a near-black glyph) only when there is text or
/// a file to send. Nothing to send shows the same arrow dimmed and truly disabled: no role, no
/// press, no hover, no handler.
pub(crate) fn zone(s: &State, room: pane::Room, reduced_motion: bool) -> El {
    let ses = s.cur();
    let bot_id = s.display_bot();
    let (in_work, composing) = (work::in_view(s), work::composing(s));
    let bot = s.bot(&bot_id).filter(|_| !in_work);
    let has_text = !s.draft.text.trim().is_empty() || !s.attach.files.is_empty();
    let running_now = ses.is_some_and(|x| x.status == "running");
    let slot_kind = slot_state(has_text, running_now);
    // A new workspace can be made without a message.
    let can_send = if composing {
        work::can_start(s, has_text)
    } else {
        has_text
    };
    let slot_armed = running_now || can_send;
    let (slot_key, slot_label, slot_glyph_kind) = match slot_kind {
        SlotKind::Send if composing && !has_text => {
            ("composer-slot-send", "Make just the workspace", "send")
        }
        SlotKind::Send => ("composer-slot-send", "Send message", "send"),
        SlotKind::Stop => ("composer-slot-stop", "Stop this reply", "stop"),
    };
    let slot_glyph_color = match slot_kind {
        SlotKind::Send if can_send && in_work => c(SURFACE),
        SlotKind::Send if can_send => tc(Role::OnAccent),
        SlotKind::Stop => c(TEXT),
        SlotKind::Send => c(TEXT3), // dimmed arrow on the disabled Send
    };
    let slot_help = if slot_armed {
        slot_label
    } else {
        "Type a message or attach a file"
    };
    let mut slot = el()
        .key(slot_key.to_string())
        .help(slot_help)
        .help_above()
        .size(CONTROL, CONTROL)
        .center()
        .radius(crate::R_CHIP)
        .shrink()
        .motion(motion::MORPH)
        .transition(
            Transition::scale(0.92)
                .combined(Transition::opacity())
                .springs(motion::pair::MORPH),
        );
    if slot_armed {
        slot = slot
            .role("button")
            .label(slot_label.to_string())
            .press_scale(0.97)
            .focus_ring(1.5, 2.0, c(TEXT))
            .token_press_motion(motion::INSTANT, motion::MORPH);
    }
    // Send colour (M-B4): the display wot's light accent inside its own
    // chat/draft; neutral TEXT when no wot is in context.
    let send_fill = bot.map(|b| fixed(b.look.light.as_str())).unwrap_or(c(TEXT));
    slot = match slot_kind {
        SlotKind::Send if can_send => {
            slot.fill(send_fill)
                .hover_fill(send_fill)
                .on_press(pane::press_tx(|st: &mut State, tx: &mut Tx| {
                    send_current(st, tx)
                }))
        }
        SlotKind::Stop => {
            let sid = ses.map(|x| x.id.clone()).unwrap_or_default();
            slot.fill(c(BUBBLE_BOT))
                .border(1.0, c(BORDER3))
                .hover_fill(c(BORDER3))
                .on_press(pane::press(move |st: &mut State| stop_turn(st, &sid)))
        }
        // Disabled Send (empty draft, M-C1): raised fill + hairline with
        // the dimmed arrow from `slot_glyph_color` — visibly present,
        // responding to nothing.
        SlotKind::Send => slot.fill(c(BUBBLE_BOT)).border(1.0, c(BORDER3)),
    };
    let slot = slot.child(slot_glyph(
        &format!("{slot_key}-glyph"),
        slot_glyph_kind,
        slot_glyph_color,
    ));
    // A quick chat is a general assistant; only a wot's own chat is addressed by name.
    let quick = match ses {
        Some(ses) => ses.kind.as_deref() == Some("chat"),
        None => !s.draft_persistent,
    };
    let placeholder = if composing {
        "Describe the task".to_string()
    } else if in_work {
        "Message this agent".to_string()
    } else if quick {
        "Ask anything".to_string()
    } else {
        format!("Message {}", s.bot_label(&bot_id))
    };
    // The placeholder is drawn by the multi-line field, so an over-long
    // one wraps onto several lines when the bar is squeezed (long model
    // label slot at a narrow window). Cap the drawn hint to one line's
    // worth of characters; the accessible name keeps the full text.
    let placeholder_drawn = if placeholder.chars().count() > 28 {
        let head: String = placeholder.chars().take(27).collect();
        format!("{head}\u{2026}")
    } else {
        placeholder.clone()
    };
    // Mention pills in the draft: SURFACE2 capsule + BORDER3 ring +
    // the bot's raster face + a bold prettified-name label (no `@`;
    // weight via a per-frame span over each pill range; the marks
    // themselves live in `draft`, so caret/editing stay kit-native).
    // Same treatment as chat `mention_chip`, sized by kit pill metrics.
    let pill_bold: Vec<Span> = s
        .draft
        .pills()
        .map(|(r, _)| Span::new(r.start, r.end).weight(700.0))
        .collect();
    let pill_faces: HashMap<String, Pixels> = s
        .bots
        .iter()
        .map(|b| (b.id.clone(), bot_avatar_pixels(b)))
        .collect();
    let field = text_input(&s.draft, body(15.0, 400.0))
        .key("composer")
        .label(placeholder.clone())
        .placeholder(placeholder_drawn, c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .w_full()
        .shrink()
        .min_w(0.0)
        // `text_input` wraps only at spaces by default (its
        // `wrap_anywhere` is set for secure fields only), so a long
        // unbroken word's min-content is the whole word: the glyphs
        // paint past the field, over the Send slot and out of the
        // window. `El::wrap_anywhere` breaks inside a word only when
        // the word alone would overflow the line and lowers the
        // min-content width (rune `el/text/wrap.rs`). Spaced text
        // wraps exactly as before.
        .wrap_anywhere()
        .px(6.0)
        .pill_style(|_id| {
            PillStyle::new()
                .bg(c(BUBBLE_BOT))
                .fg(c(TEXT))
                .ring(c(BORDER3), 1.0)
                .radius(crate::R_CHIP)
                .pad_x(8.0)
                .margin_x(4.0)
        })
        .pill_image(move |id| pill_faces.get(id).cloned())
        .decorations(pill_bold)
        .on_edit(pane::field(|p| Some(&mut p.draft)))
        // `on_input_key`, not `on_key`: generic `on_key` is skipped
        // while a text field has focus (kit `element_key` bails when a
        // field is focused), so the popup/typed-mention interception
        // in `composer_on_key` must hang off the input itself. Popup
        // arrow/Enter navigation also hangs off `on_key_preview`,
        // the earliest element hook (it runs before the keymap, the
        // default button and `on_input_key`), and only while the
        // popup is open with a selection to move/accept.
        .on_key_preview(pane::given(composer_preview_key))
        .on_input_key(pane::given(composer_on_key))
        .on_input_paste(pane::given(attachments::paste))
        .on_submit(pane::press_tx(send_current));
    // Growth: the kit `auto_grow` viewport fits the field to its wrapped
    // lines (1..`MAX_LINES`), then scrolls inside with the caret
    // kept in view, so the bar grows in height instead of the text
    // overflowing horizontally or painting over the toolbar. The field
    // keeps its key and handlers (attached above, per `auto_grow`'s
    // contract).
    let field = auto_grow(field, 1, MAX_LINES)
        .key("composer-scroll")
        .w_full()
        .min_w(0.0);
    // Focus expansion: unfocused the bar rests at 0.98 paint scale
    // (layout box unchanged; kit scale pivots about the centre) and
    // expands to 1.0 on field focus while a pinned TEXT ring fades
    // in — paint-only, no reflow. Both ride mechanisms that play on
    // a landing commit (the field-press commit lands, so authored
    // scale/opacity property tracks snap — Runtime samples prove
    // it): the scale is a finite sequence swapped by focus state (a
    // changed spec restarts its track; the played-out pose holds),
    // and the ring mounts/unmounts with a SNAP presence fade, like
    // the composer popup. The ring is a plain border element (no
    // handler, hit flag, role or focus), so it never takes presses
    // meant for the field or bar buttons. Under Reduce Motion: no
    // sequence (scale stays 1.0) and the ring mounts/unmounts with
    // no transition. Focus source is the field itself
    // (`draft.focused`): the model label preserves field focus on
    // press, so pointer focus anywhere in the bar reads the same;
    // Tabbing off the field to a bar button blurs it and bar + ring
    // rest.
    let composer_focused = s.draft.focused;
    let mut composer = col()
        .key("composer-bar")
        .w_full()
        .max_w(720.0)
        .pt(PAD_TOP)
        .pb(PAD)
        .px(PAD)
        .gap(ROW_GAP)
        .radius(RADIUS)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER3))
        // The cards that open from the bar sit on its top edge, so that
        // edge stays put while the rest pose shrinks.
        .origin(0.5, 0.0)
        .motion(motion::SNAP);
    if !reduced_motion {
        static COMPOSER_FOCUS_BEATS: [Beat; 2] =
            [Beat::new(0.0).scale(0.98), Beat::new(0.25).scale(1.0)];
        static COMPOSER_REST_BEATS: [Beat; 2] =
            [Beat::new(0.0).scale(1.0), Beat::new(0.25).scale(0.98)];
        composer = composer.sequence(Sequence::new(if composer_focused {
            &COMPOSER_FOCUS_BEATS
        } else {
            &COMPOSER_REST_BEATS
        }));
    }
    // Always render the active model + reasoning pill right before the
    // Send/Stop slot; pressing toggles the 3-pane `/model` popover above.
    let active_prov = active_provider(s);
    let active_model = picker_chosen_model(s);
    let active_effort = active_effort_wire(s);
    let short_name = if work::model_unknown(s) {
        "Default model".to_string()
    } else {
        short_model_label(&model_label(s, &active_prov, &active_model))
    };
    let all_models = all_model_entries(s);
    let (toggle_only, non_reasoning) =
        settings_page::model_reasoning_flags(Some(&active_prov), &active_model, &all_models);
    let effort_label = if let Some(w) = &active_effort {
        Some(reasoning_wire_label(w))
    } else if toggle_only || non_reasoning {
        None
    } else {
        Some("Auto".to_string())
    };
    let label_text = match &effort_label {
        Some(e) => format!("{short_name} {e}"),
        None => short_name.clone(),
    };
    let open = s.expanded.contains(MODELS_PANEL_KEY);
    let model = row()
        .key("composer-model-label")
        .role("button")
        .label(label_text.clone())
        .h(CONTROL)
        .pl(10.0)
        .pr(6.0)
        .center_y()
        .gap(6.0)
        .radius(crate::R_CHIP)
        .fill(if open {
            c(BUBBLE_BOT)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .motion(motion::SNAP)
        .preserve_focus_on_press(true)
        .min_w(0.0)
        .max_w(300.0)
        // Toggle (not open-only): the panel's outside-press
        // observer exempts this label band so clicking it while open
        // closes cleanly instead of close-then-reopen.
        .on_press(pane::press(|st: &mut State| {
            if st.expanded.contains(MODELS_PANEL_KEY) {
                close_panels(st);
            } else {
                open_panel(st, MODELS_PANEL_KEY);
            }
        }))
        .shrink()
        .child(settings_page::provider_icon(
            Some(model_icon_provider(&active_prov, &active_model)),
            "composer-model-icon",
            true,
        ))
        .child(
            text(short_name)
                .key("composer-model-text")
                .font(body(13.0, 500.0))
                .color(c(TEXT2))
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .children(effort_label.map(|word| {
            // Thinking is its own thing next to the model: in the wot's colour, and quiet while
            // it is left to the model.
            text(word)
                .key("composer-effort-text")
                .font(body(13.0, 500.0))
                .color(if active_effort.is_some() {
                    effort_accent(s, false)
                } else {
                    c(TEXT3)
                })
                .motion(motion::SNAP)
                .shrink_by(0.0)
        }))
        .child(centre_chevron("composer-model-chevron", open));
    let attach = el()
        .key("composer-attach")
        .role("button")
        .label("Attach files")
        .help("Attach files")
        .help_above()
        .size(CONTROL, CONTROL)
        .shrink_by(0.0)
        .center()
        .radius(crate::R_CHIP)
        .fill(c(BUBBLE_BOT))
        .border(1.0, c(BORDER3))
        .hover_fill(c(BORDER3))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .preserve_focus_on_press(true)
        .on_press(pane::press_tx(attachments::pick))
        .child(icons::icon(
            "composer-attach-icon",
            icons::Icon::Plus,
            18.0,
            c(TEXT),
        ));
    if let Some(strip) = attachments::strip(s) {
        composer = composer.child(strip);
    }
    let mut composer = composer.child(field).child(
        row()
            .key("composer-toolbar")
            .w_full()
            .h(CONTROL)
            .gap(6.0)
            .center_y()
            .child(attach)
            .child(el().key("composer-toolbar-space").grow(1.0))
            .children(work_page::mode_pill(s))
            .child(model)
            .child(slot),
    );
    if composer_focused {
        let mut ring = el()
            .key("composer-ring")
            .pin(Some(-2.0), Some(-2.0), Some(-2.0), Some(-2.0))
            .radius(RADIUS + 2.0)
            .border(1.5, c(TEXT));
        if !reduced_motion {
            ring = ring
                .transition(Transition::opacity().springs(motion::pair::SNAP))
                .enter_in_instant();
        }
        composer = composer.child(ring);
    }
    let mut zone = col()
        .key("composer-zone")
        .w_full()
        .px(24.0)
        .pb(ZONE_BOTTOM)
        .pt(8.0);
    if let Some(panel) = models_panel(s, room).or_else(|| usage_panel(s, room)) {
        zone = zone.child(panel);
    } else if let Some(pop) = composer_popup(s) {
        zone = zone.child(pop);
    } else if let Some(panel) = activity::panel(s, room.win_h - attachments::strip_height(s)) {
        // Todos + sub-agents, attached to the composer's top edge. A
        // popup takes its place while open: there is no room for both.
        zone = zone.child(panel);
    }
    zone = zone.child(
        row()
            .key("composer-centre")
            .w_full()
            .center()
            .child(composer),
    );
    zone
}
