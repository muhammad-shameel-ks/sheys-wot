//! Variant-settings designer file: scenes `variant-settings-a|b`
//! (`which` = 1|2). Owns the whole root element for those scenes.
//!
//! A: reference modal shell in one scroll — left rail, right pane, grouped
//! hairline cards. Round 3: global chrome is neutral (raised `SURFACE2` /
//! `BUBBLE_BOT` steps, `TEXT` Save and selected segment); no teal anywhere
//! in A. The default-wot pill's mini blob is the one per-wot colour in A
//! (that wot's own accent, identity §1.2). B is unchanged, keeps `MENTION`.
//! B: left sub-nav shell. Selected item is accent text only; the content
//! pane shows flat Basics rows, value big with its explanation under it.

use super::*;

/// Long summary sentence, shared by both variants on the Default model row.
/// Proves wrapping: two lines in A's wide label column, wrapped again in
/// B's narrower value column.
const LONG_SUMMARY: &str = "New turns use this model unless a job or delegated run picks \
its own for that run; the override ends when the run ends.";

fn default_wot(s: &State) -> String {
    s.bots
        .iter()
        .find(|b| b.is_default)
        .map(|b| b.id.clone())
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| "default".to_string())
}

/// Wrapping muted summary text (the word-span path wraps, plain text does not).
fn wrap(key: &str, s: &str) -> El {
    rich_text(s, c(TEXT3), body(12.5, 400.0)).key(key.to_string())
}

/// A-only summary at the 13px caption floor (S8); B keeps `wrap` above.
fn wrap_a(key: &str, s: &str) -> El {
    rich_text(s, c(TEXT3), body(13.0, 400.0)).key(key.to_string())
}

fn hairline(key: &str) -> El {
    el().key(key.to_string()).w_full().h(1.0).fill(c(BORDER))
}

/// A-only dropdown pill (S3/S9, identity §3.3): outlined h36 pill, value
/// left at `px(12)` in `TEXT`, real chevron glyph (`⌄`, the existing glyph
/// token in `main.rs`) pinned right in a 16px slot. `full` fills its field
/// column and truncates the value before the chevron is ever squeezed;
/// `leading` carries the default wot's own mini blob (S3 owner context).
fn dropdown_pill_a(key: &str, field: &str, value: &str, full: bool, leading: Option<El>) -> El {
    let mut pill = el()
        .key(key.to_string())
        .role("button")
        .label(format!("{field}, currently {value}"))
        .h(36.0)
        .px(12.0)
        .center_y()
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP);
    if full {
        pill = pill.w_full();
    }
    let mut inner = row().key(format!("{key}/inner")).center_y().gap(8.0);
    if full {
        inner = inner.w_full();
    }
    if let Some(blob) = leading {
        inner = inner.child(blob);
    }
    let mut val = text(value.to_string())
        .font(body(13.5, 500.0))
        .color(c(TEXT));
    if full {
        val = val.grow(1.0).shrink().min_w(0.0).truncate();
    }
    inner = inner.child(val).child(
        el().key(format!("{key}/chev-slot"))
            .w(16.0)
            .h(20.0)
            .center()
            .child(
                text("\u{2304}".to_string())
                    .font(body(13.0, 500.0))
                    .color(c(TEXT3)),
            ),
    );
    pill.child(inner)
}

/// A-only segmented control (S2, identity §3.2): one full-width track,
/// equal segments; selected = raised `BUBBLE_BOT` pill with `TEXT` label,
/// unselected muted. Neutral always — never a wot colour.
fn segmented_a(key: &str, options: &[(&str, bool)]) -> El {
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
    for (i, (label, selected)) in options.iter().enumerate() {
        let selected = *selected;
        let mut seg = el()
            .key(format!("{key}/seg-{i}"))
            .role("button")
            .label(label.to_string())
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(30.0)
            .center()
            .radius(15.0);
        if selected {
            seg = seg.fill(c(BUBBLE_BOT));
        }
        track = track.child(
            seg.child(
                text(label.to_string())
                    .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                    .color(c(if selected { TEXT } else { TEXT3 })),
            ),
        );
    }
    track
}

/// A-only rail row (S1, identity §3.1): 16px glyph slot + label at an 8px
/// gap; selected = raised pill filling the rail width, `TEXT` icon+label,
/// others muted. No real icon assets exist in `main.rs`, so one consistent
/// simple-glyph family at 13px (gear, bars, pencil, shield, stack, dots).
fn rail_item_a(key: &str, glyph: &str, label: &str, selected: bool) -> El {
    let mut item = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .radius(10.0)
        .hover_fill(c(if selected { BUBBLE_BOT } else { SURFACE2 }))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP);
    if selected {
        item = item.fill(c(BUBBLE_BOT));
    }
    item.child(
        row()
            .key(format!("{key}/inner"))
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                el().key(format!("{key}/icon"))
                    .w(16.0)
                    .h(20.0)
                    .center()
                    .child(
                        text(glyph.to_string())
                            .font(body(13.0, 500.0))
                            .color(c(if selected { TEXT } else { TEXT3 })),
                    ),
            )
            .child(
                text(label.to_string())
                    .font(body(13.5, if selected { 600.0 } else { 500.0 }))
                    .color(c(if selected { TEXT } else { TEXT2 })),
            ),
    )
}

/// A-only switch (S6, neutral law): on-track `TEXT` (near-white) with an
/// `APP_BG` thumb, off-track `BORDER3` with a `TEXT` thumb — thumb/track
/// contrast reads in both states (~5:1), recoloured from teal to neutral.
/// Thumb 20px in a 46×26 track at `px(3)`, press 0.97, SNAP motion.
fn switch_stub(key: &str, on: bool) -> El {
    let track = el()
        .key(key.to_string())
        .role("button")
        .label(if on { "On" } else { "Off" }.to_string())
        .w(46.0)
        .h(26.0)
        .px(3.0)
        .center_y()
        .radius(13.0)
        .fill(c(if on { TEXT } else { BORDER3 }))
        .border(1.0, c(if on { TEXT } else { BORDER3 }))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP);
    let track = if on { track.justify_end() } else { track };
    track.child(
        el().key(format!("{key}/thumb"))
            .size(20.0, 20.0)
            .radius(10.0)
            .fill(c(if on { APP_BG } else { TEXT }))
            .border(1.0, c(if on { APP_BG } else { TEXT }))
            .motion(motion::SNAP),
    )
}

/// The one filled accent element on the page.
fn save_button(key: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label("Save".to_string())
        .h(36.0)
        .px(20.0)
        .center()
        .radius(18.0)
        .fill(c(MENTION))
        .press_scale(0.96)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .child(
            text("Save".to_string())
                .font(body(13.5, 600.0))
                .color(c(APP_BG)),
        )
}

/// A-only Save (S7): neutral raised white pill — `TEXT` fill, `APP_BG`
/// label — enabled because the pinned footer specimen is dirty ("Unsaved
/// changes"). `save_button` above is left untouched: variant B still uses it.
fn save_button_a(key: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label("Save".to_string())
        .h(36.0)
        .px(20.0)
        .center()
        .radius(18.0)
        .fill(c(TEXT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .child(
            text("Save".to_string())
                .font(body(13.5, 600.0))
                .color(c(APP_BG)),
        )
}

fn page_title(key: &str) -> El {
    text("Settings".to_string())
        .key(key.to_string())
        .font(body(24.0, 600.0))
        .color(c(TEXT))
}

// ---------------------------------------------------------------- variant A

fn row_a(key: &str, label: &str, summary: Option<&str>, control: El) -> El {
    let mut texts = col()
        .key(format!("{key}/texts"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(label.to_string())
                .font(body(13.5, 600.0))
                .color(c(TEXT)),
        );
    if let Some(sum) = summary {
        texts = texts.child(wrap_a(&format!("{key}/summary"), sum));
    }
    row()
        .key(key.to_string())
        .w_full()
        .center_y()
        .gap(16.0)
        .py(10.0)
        .child(texts)
        .child(control)
}

/// One option row inside the open model menu (S5 specimen, look-only per
/// OQ8): selected row raised one step (`BUBBLE_BOT`) with `TEXT` label and
/// a trailing check; unselected `TEXT2`. Accent-free — no teal text.
fn menu_option_a(key: &str, label: &str, selected: bool) -> El {
    let mut opt = el()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .w_full()
        .h(32.0)
        .px(10.0)
        .center_y()
        .radius(8.0)
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP);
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
        inner = inner.child(
            text("\u{2713}".to_string())
                .key(format!("{key}/check"))
                .font(body(13.0, 500.0))
                .color(c(TEXT)),
        );
    }
    opt.child(inner)
}

/// The open Default-model menu (S5's one open-dropdown specimen): anchored
/// directly under its pill at the pill's own width (`w_full` of the field
/// column, 4px gap applied by the caller), raised `SURFACE2` card, radius
/// 12, hairline border. Two real model options; selected carries the check.
fn model_menu_a() -> El {
    col()
        .key("a-model-menu")
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .child(menu_option_a(
            "a-model-menu-flash",
            "deepseek-v4.1-flash",
            true,
        ))
        .child(menu_option_a("a-model-menu-kimi", "kimi-k3", false))
}

/// Max run tokens row (S4): label + helper left ("Stop a run after this
/// many tokens"), outlined numeric field right — value left, comma-grouped,
/// NO chevron — with the inline invalid specimen under the field, value kept.
fn tokens_row_a() -> El {
    let field = el()
        .key("a-val-tokens")
        .role("button")
        .label("Max run tokens, currently 120,000".to_string())
        .h(36.0)
        .w_full()
        .px(12.0)
        .center_y()
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .child(
            row().key("a-val-tokens/inner").w_full().center_y().child(
                text("120,000".to_string())
                    .font(body(14.0, 400.0))
                    .color(c(TEXT)),
            ),
        );
    let field_col = col().key("a-tokens-fieldcol").w(180.0).child(field).child(
        rich_text("Tokens must be a whole number", c(RED), body(13.0, 400.0))
            .key("a-row-tokens-invalid")
            .w_full()
            .mt(4.0),
    );
    row()
        .key("a-row-tokens")
        .w_full()
        .center_y()
        .gap(16.0)
        .py(10.0)
        .child(
            col()
                .key("a-row-tokens/texts")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Max run tokens".to_string())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT)),
                )
                .child(wrap_a(
                    "a-row-tokens/summary",
                    "Stop a run after this many tokens.",
                )),
        )
        .child(field_col)
}

/// One group = one rounded surface block; small plain bold label above it.
fn group_a(prefix: &str, title: &str, rows: Vec<El>) -> El {
    let mut block = col()
        .key(format!("{prefix}-block"))
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER))
        .px(16.0)
        .py(2.0);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            block = block.child(hairline(&format!("{prefix}-rule-{i}")));
        }
        block = block.child(r);
    }
    col()
        .key(format!("{prefix}-group"))
        .w_full()
        .gap(6.0)
        .child(
            text(title.to_string())
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(block)
}

fn variant_a(s: &State) -> El {
    let wot_id = default_wot(s);
    // The default wot's own mini blob beside its name in the pill (S3 owner
    // context, identity §1.2) — the only per-wot colour in global Settings.
    let wot_blob = s
        .bots
        .iter()
        .find(|b| b.is_default)
        .map(|b| avatar(b, 18.0, 0, false));

    // S3: Default model + Default wot side by side, small muted label ABOVE
    // each outlined pill (6px gap), consequence summaries below at 13px.
    // The model field carries the one open dropdown menu (S5), anchored 4px
    // under its pill at the pill's width; its consequence sentence sits
    // full-width under the fields block.
    let model_col = col()
        .key("a-field-model")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text("Default model".to_string())
                .key("a-field-model-label")
                .font(body(13.0, 500.0))
                .color(c(TEXT3)),
        )
        .child(
            dropdown_pill_a(
                "a-val-model",
                "Default model",
                "deepseek-v4.1-flash",
                true,
                None,
            )
            .mt(6.0),
        )
        .child(model_menu_a().mt(4.0));
    let wot_col = col()
        .key("a-field-wot")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(
            text("Default wot".to_string())
                .key("a-field-wot-label")
                .font(body(13.0, 500.0))
                .color(c(TEXT3)),
        )
        .child(dropdown_pill_a("a-val-wot", "Default wot", &wot_id, true, wot_blob).mt(6.0))
        .child(wrap_a("a-row-wot-summary", "New chats open with this wot.").mt(6.0));
    let fields_block = col()
        .key("a-fields")
        .w_full()
        .py(10.0)
        .child(
            row()
                .key("a-fields-row")
                .w_full()
                .gap(16.0)
                .child(model_col)
                .child(wot_col),
        )
        .child(wrap_a("a-row-model-summary", LONG_SUMMARY).mt(8.0));

    // S2: Effort and Approval are full-width segmented tracks under
    // label + consequence summary — never dropdown menus.
    let effort_block = col()
        .key("a-row-effort")
        .w_full()
        .py(10.0)
        .child(
            text("Effort".to_string())
                .font(body(13.5, 600.0))
                .color(c(TEXT)),
        )
        .child(
            wrap_a(
                "a-row-effort-summary",
                "Higher effort spends more thinking before answering.",
            )
            .mt(2.0),
        )
        .child(
            segmented_a(
                "a-seg-effort",
                &[("Low", false), ("Medium", false), ("High", true)],
            )
            .mt(8.0),
        );
    let approval_block = col()
        .key("a-row-approval")
        .w_full()
        .py(10.0)
        .child(
            text("Approval mode".to_string())
                .font(body(13.5, 600.0))
                .color(c(TEXT)),
        )
        .child(
            wrap_a(
                "a-row-approval-summary",
                "Reads and workspace writes run freely. Riskier commands ask first.",
            )
            .mt(2.0),
        )
        .child(
            segmented_a(
                "a-seg-approval",
                &[("Ask", false), ("Auto", true), ("Yolo", false)],
            )
            .mt(8.0),
        );

    let basics = group_a(
        "a-basics",
        "Basics",
        vec![fields_block, effort_block, approval_block],
    );
    let learning = group_a(
        "a-learning",
        "Learning",
        vec![
            row_a(
                "a-row-passive",
                "Passive learning",
                Some("Skill reviews, dreaming and housekeeping run in the background."),
                switch_stub("a-val-passive", true),
            ),
            // Neutral off specimen, paired with the on switch directly above.
            row_a(
                "a-row-embeddings",
                "Embeddings",
                Some("Keyword recall only until an embeddings endpoint is set."),
                switch_stub("a-val-embeddings", false),
            ),
        ],
    );
    let guard = group_a(
        "a-guard",
        "Guard",
        vec![
            row_a(
                "a-row-stuck",
                "Stuck detection",
                Some("Pauses a run that loops or repeats the same error."),
                switch_stub("a-val-stuck", true),
            ),
            tokens_row_a(),
        ],
    );
    let compaction = group_a(
        "a-compaction",
        "Compaction",
        vec![
            row_a(
                "a-row-method",
                "Compaction tier",
                Some("Auto picks the cheapest tier that fits the model in use."),
                dropdown_pill_a("a-val-method", "Compaction tier", "Auto", false, None),
            ),
            row_a(
                "a-row-summary-model",
                "Summary model",
                Some("Used to summarize older context when a session is compacted."),
                dropdown_pill_a(
                    "a-val-summary-model",
                    "Summary model",
                    "deepseek-v4.1-flash",
                    false,
                    None,
                ),
            ),
        ],
    );

    // S1: left rail inside the page (~200px, hairline divider at its right).
    // General is selected; the pane below still scrolls as one column of
    // grouped cards (A's one-scroll rule), so the rail is the shell, not a
    // pane switcher, in this specimen.
    let rail_items: [(&str, &str, &str, bool); 6] = [
        ("a-rail-general", "\u{2699}\u{FE0E}", "General", true),
        ("a-rail-basics", "\u{2261}", "Basics", false),
        ("a-rail-learning", "\u{270E}\u{FE0E}", "Learning", false),
        ("a-rail-guard", "\u{26E8}\u{FE0E}", "Guard", false),
        ("a-rail-compaction", "\u{29C9}\u{FE0E}", "Compaction", false),
        ("a-rail-embeddings", "\u{22EE}", "Embeddings", false),
    ];
    let mut rail = col()
        .key("a-rail")
        .w(200.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .px(12.0)
        .pt(20.0)
        .gap(2.0);
    for (key, glyph, label, selected) in rail_items.iter() {
        rail = rail.child(rail_item_a(key, glyph, label, *selected));
    }

    // Right-pane header: title left, quiet X close circle top-right. No
    // hairline under the header — spacing alone separates it (§3.1).
    let header = row()
        .key("a-header")
        .w_full()
        .center_y()
        .child(page_title("a-title"))
        .child(el().key("a-header-spacer").grow(1.0).shrink().min_w(0.0))
        .child(
            el().key("a-close")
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
                .child(
                    text("\u{2715}".to_string())
                        .font(body(13.0, 500.0))
                        .color(c(TEXT2)),
                ),
        );

    let inner = col()
        .key("a-inner")
        .w_full()
        .max_w(720.0)
        .px(24.0)
        .pt(20.0)
        .pb(16.0)
        .child(header)
        .child(basics.mt(20.0))
        .child(learning.mt(24.0))
        .child(guard.mt(24.0))
        .child(compaction.mt(24.0));

    // S7: pinned footer bar for the right pane (outside the scroll, hairline
    // on top, same 720/24 measure as the scroll content). Left: the quiet
    // dirty-state status paired with the enabled neutral Save. Revert is a
    // quiet outlined pill beside Save (same h36). Disabled/saving/saved
    // states are build states (OQ8 look-only round); status text swaps then.
    let footer = col()
        .key("a-savebar")
        .w_full()
        .shrink()
        .child(hairline("a-savebar-rule"))
        .child(
            row()
                .key("a-savebar-row")
                .w_full()
                .max_w(720.0)
                .px(24.0)
                .py(10.0)
                .center_y()
                .gap(12.0)
                .child(
                    col()
                        .key("a-savebar-status-wrap")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text("Unsaved changes".to_string())
                                .key("a-savebar-status")
                                .font(body(13.0, 500.0))
                                .color(c(TEXT2)),
                        ),
                )
                .child(
                    el().key("a-revert")
                        .role("button")
                        .label("Revert".to_string())
                        .h(36.0)
                        .px(16.0)
                        .center()
                        .radius(18.0)
                        .border(1.0, c(BORDER2))
                        .hover_fill(c(SURFACE2))
                        .press_scale(0.97)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .child(
                            text("Revert".to_string())
                                .font(body(13.5, 500.0))
                                .color(c(TEXT2)),
                        ),
                )
                .child(save_button_a("a-save")),
        );

    // Modal shell: rail | hairline | right pane (scroll + pinned save bar).
    row()
        .key("variant-settings-a")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(rail)
        .child(el().key("a-rail-divider").w(1.0).h_full().fill(c(BORDER)))
        .child(
            col()
                .key("a-pane")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    col()
                        .key("a-scroll")
                        .w_full()
                        .grow(1.0)
                        .shrink()
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .scroll_edge_fade(16.0)
                        .child(inner),
                )
                .child(footer),
        )
}

// ---------------------------------------------------------------- variant B

fn nav_item(key: &str, label: &str, selected: bool) -> El {
    el().key(key.to_string())
        .label(label.to_string())
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .radius(10.0)
        .child(
            text(label.to_string())
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(c(if selected { MENTION } else { TEXT2 })),
        )
}

/// Flat row, no surface block: label left, value big right with the
/// explanation small underneath it.
fn row_b(key: &str, label: &str, value: &str, explanation: &str) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .gap(24.0)
        .py(14.0)
        .child(
            col()
                .key(format!("{key}/label"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(label.to_string())
                        .font(body(13.5, 600.0))
                        .color(c(TEXT)),
                ),
        )
        .child(
            col()
                .key(format!("{key}/value"))
                .w(320.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    row()
                        .key(format!("{key}/value-row"))
                        .w_full()
                        .justify_end()
                        .child(
                            text(value.to_string())
                                .font(body(17.0, 600.0))
                                .color(c(TEXT)),
                        ),
                )
                .child(wrap(&format!("{key}/explanation"), explanation)),
        )
}

fn variant_b(s: &State) -> El {
    let wot = default_wot(s);
    let mut basics = col().key("b-basics").w_full();
    let rows: [(&str, &str, &str, &str); 4] = [
        (
            "b-row-model",
            "Default model",
            "deepseek-v4.1-flash",
            LONG_SUMMARY,
        ),
        (
            "b-row-effort",
            "Effort",
            "High",
            "How much thinking to spend before answering.",
        ),
        (
            "b-row-approval",
            "Approval mode",
            "Auto",
            "Reads and workspace writes run freely. Riskier commands ask first.",
        ),
        (
            "b-row-wot",
            "Default wot",
            "",
            "New chats start with this wot.",
        ),
    ];
    for (i, (key, label, value, expl)) in rows.iter().enumerate() {
        if i > 0 {
            basics = basics.child(hairline(&format!("b-rule-{i}")));
        }
        let v = if key.ends_with("wot") {
            wot.as_str()
        } else {
            value
        };
        basics = basics.child(row_b(key, label, v, expl));
    }

    let nav = col()
        .key("b-nav")
        .w(224.0)
        .h_full()
        .shrink()
        .fill(c(SIDEBAR_BG))
        .px(12.0)
        .pt(24.0)
        .gap(2.0)
        .child(nav_item("b-nav-general", "General", false))
        .child(nav_item("b-nav-basics", "Basics", true))
        .child(nav_item("b-nav-learning", "Learning", false))
        .child(nav_item("b-nav-guard", "Guard", false))
        .child(nav_item("b-nav-compaction", "Compaction", false))
        .child(nav_item("b-nav-embeddings", "Embeddings", false));

    let inner = col()
        .key("b-inner")
        .w_full()
        .max_w(760.0)
        .px(36.0)
        .pt(28.0)
        .pb(28.0)
        .child(page_title("b-title"))
        .child(
            text("Basics".to_string())
                .key("b-section")
                .mt(26.0)
                .mb(6.0)
                .font(body(13.0, 600.0))
                .color(c(TEXT2)),
        )
        .child(basics)
        .child(
            row()
                .key("b-save-row")
                .w_full()
                .mt(24.0)
                .justify_end()
                .child(save_button("b-save")),
        );

    row()
        .key("variant-settings-b")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .child(nav)
        .child(el().key("b-divider").w(1.0).h_full().fill(c(BORDER)))
        .child(
            col()
                .key("b-scroll")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_edge_fade(16.0)
                .child(inner),
        )
}

// ---------------------------------------------------------------- entry

pub fn variant_settings(s: &State, which: u8) -> El {
    match which {
        1 => variant_a(s),
        _ => variant_b(s),
    }
}
