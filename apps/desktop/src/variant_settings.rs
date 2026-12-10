//! Variant-settings designer file: scenes `variant-settings-a|b`
//! (`which` = 1|2). Owns the whole root element for those scenes.
//!
//! A: grouped rows in one scroll. Each group is one rounded surface block,
//! rows inside split by hairlines, help merged into a one-line summary.
//! Round 2: A's one accent is teal `ACCENTS[0].0` (Save, on-switch tracks,
//! selected open-menu option); B is unchanged and keeps `MENTION` Save.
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

fn hairline(key: &str) -> El {
    el().key(key.to_string()).w_full().h(1.0).fill(c(BORDER))
}

/// A-only value pill (S1): a real-looking button — role, hairline border,
/// surface-step hover, press scale, and a trailing chevron glyph (`⌄`, the
/// existing glyph token used by the sidebar variant) so it reads tappable.
fn value_pill(key: &str, label: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .h(28.0)
        .px(12.0)
        .center()
        .radius(14.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .child(
            row()
                .key(format!("{key}/inner"))
                .center_y()
                .gap(6.0)
                .child(
                    text(label.to_string())
                        .font(body(12.5, 500.0))
                        .color(c(TEXT2)),
                )
                .child(
                    text("\u{2304}".to_string())
                        .font(body(12.0, 500.0))
                        .color(c(TEXT3)),
                ),
        )
}

/// A-only switch (S2, `design/ideals.md` "Switch" roles with this product's
/// one colour moved onto the on-track): on = flat teal `ACCENTS[0].0` track,
/// off = mid-grey `MUTED` track (the existing constant nearest the ideal's
/// neutral mid-grey off-track), thumb near-white `TEXT` in both states.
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
        .fill(c(if on { ACCENTS[0].0 } else { MUTED }));
    let track = if on { track.justify_end() } else { track };
    track.child(
        el().key(format!("{key}/thumb"))
            .size(20.0, 20.0)
            .radius(10.0)
            .fill(c(TEXT)),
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

/// A-only Save (S3/X1): the same filled pill in the one teal accent,
/// enabled because the pinned footer specimen is dirty ("Unsaved changes").
/// `save_button` above is left untouched: variant B still uses it.
fn save_button_a(key: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label("Save".to_string())
        .h(36.0)
        .px(20.0)
        .center()
        .radius(18.0)
        .fill(c(ACCENTS[0].0))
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
        texts = texts.child(wrap(&format!("{key}/summary"), sum));
    }
    row()
        .key(key.to_string())
        .w_full()
        .center_y()
        .gap(16.0)
        .py(7.0)
        .child(texts)
        .child(control)
}

/// One option row inside the open Effort menu (S1 specimen, look-only per
/// OQ8): quiet button row; the selected option's text is the one teal accent.
fn menu_option_a(key: &str, label: &str, selected: bool) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .w_full()
        .h(30.0)
        .px(10.0)
        .center_y()
        .radius(8.0)
        .hover_fill(c(BORDER2))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .child(
            text(label.to_string())
                .font(body(13.0, if selected { 600.0 } else { 500.0 }))
                .color(c(if selected { ACCENTS[0].0 } else { TEXT2 })),
        )
}

/// The Effort row plus its open menu (S1's one open-pill specimen): menu
/// card right-aligned under the pill, in flow inside the Basics block so
/// the page still wraps and scrolls as one column.
fn effort_row_with_menu_a() -> El {
    let menu = col()
        .key("a-effort-menu")
        .w(176.0)
        .radius(12.0)
        .fill(c(BUBBLE_BOT))
        .border(1.0, c(BORDER2))
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .child(menu_option_a("a-effort-menu-high", "High", true))
        .child(menu_option_a("a-effort-menu-medium", "Medium", false))
        .child(menu_option_a("a-effort-menu-low", "Low", false));
    col()
        .key("a-row-effort-wrap")
        .w_full()
        .gap(8.0)
        .child(row_a(
            "a-row-effort",
            "Effort",
            Some("How much thinking to spend before answering."),
            value_pill("a-val-effort", "High"),
        ))
        .child(
            row()
                .key("a-effort-menu-row")
                .w_full()
                .justify_end()
                .child(menu),
        )
}

/// One group = one rounded surface block; small plain bold label above it.
fn group_a(prefix: &str, title: &str, rows: Vec<El>) -> El {
    let mut block = col()
        .key(format!("{prefix}-block"))
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .px(18.0)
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
    let wot = default_wot(s);
    let basics = group_a(
        "a-basics",
        "Basics",
        vec![
            row_a(
                "a-row-model",
                "Default model",
                Some(LONG_SUMMARY),
                value_pill("a-val-model", "deepseek-v4.1-flash"),
            ),
            effort_row_with_menu_a(),
            row_a(
                "a-row-approval",
                "Approval mode",
                Some("Reads and workspace writes run freely. Riskier commands ask first."),
                value_pill("a-val-approval", "Auto"),
            ),
            row_a(
                "a-row-wot",
                "Default wot",
                None,
                value_pill("a-val-wot", &wot),
            ),
        ],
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
            // S2 off specimen, paired with the on switch directly above.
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
            row_a(
                "a-row-tokens",
                "Max run tokens",
                Some("Stop a run after this many tokens."),
                value_pill("a-val-tokens", "120,000"),
            ),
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
                value_pill("a-val-method", "Auto"),
            ),
            row_a(
                "a-row-summary-model",
                "Summary model",
                None,
                value_pill("a-val-summary-model", "deepseek-v4.1-flash"),
            ),
        ],
    );

    let inner = col()
        .key("a-inner")
        .w_full()
        .max_w(720.0)
        .px(32.0)
        .pt(18.0)
        .pb(16.0)
        .gap(12.0)
        .child(page_title("a-title"))
        .child(basics)
        .child(learning)
        .child(guard)
        .child(compaction);

    // S3: pinned footer bar for the page content (outside the scroll, hairline
    // on top, same 720/32 measure as the scroll content). Left: the quiet
    // dirty-state status paired with the enabled teal Save. Quiet Revert
    // beside Save per S3. Disabled/saving/saved/error button states are
    // build states (OQ8 look-only round); the footer status text swaps then.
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
                .px(32.0)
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
                        .px(10.0)
                        .center()
                        .radius(18.0)
                        .hover_fill(c(SURFACE2))
                        .press_scale(0.97)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .child(
                            text("Revert".to_string())
                                .font(body(13.0, 500.0))
                                .color(c(TEXT3)),
                        ),
                )
                .child(save_button_a("a-save")),
        );

    col()
        .key("variant-settings-a")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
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
        .child(footer)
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
