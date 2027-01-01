//! Secrets vault page.
//!
//! The daemon is the truth and it never sends secret values back: a
//! `list_secrets` reply carries names and metadata only (`SecretInfo`).
//! The add form is write-only — its value field is masked with `.secure()`
//! and cleared immediately after submit — and no value is ever logged or
//! rendered here.
use crate::*;
use rune::tok::motion;
use rune::{Align, TextEdit};

/// One stored secret as shown in the list. Names/metadata only — the
/// protocol never sends a value back, so there is nothing sensitive to show.
#[derive(Clone, Debug, Default)]
pub struct SecretRow {
    pub name: String,
    pub description: String,
    pub shared: bool,
    pub autonomous: bool,
    pub hosts: Vec<String>,
    pub created_ms: i64,
    pub last_used_ms: Option<i64>,
}

pub struct SecretsState {
    pub loaded_bot: String,
    pub secrets: Vec<SecretRow>,
    pub status: String,
    pub status_error: bool,
    pub form_name: TextEdit,
    pub form_value: TextEdit,
    pub form_description: TextEdit,
    pub form_hosts: TextEdit,
    pub form_shared: bool,
    pub form_autonomous: bool,
    pub query: TextEdit,
    pub filter_scope: Option<bool>,
    pub filter_auto: Option<bool>,
    pub show_form: bool,
    /// Names (scoped) whose delete button is armed for confirmation.
    pub armed: std::collections::HashSet<String>,
}

impl Default for SecretsState {
    fn default() -> Self {
        Self {
            loaded_bot: String::new(),
            secrets: Vec::new(),
            status: String::new(),
            status_error: false,
            form_name: TextEdit::new(""),
            form_value: TextEdit::new(""),
            form_description: TextEdit::new(""),
            form_hosts: TextEdit::new(""),
            form_shared: false,
            form_autonomous: false,
            query: TextEdit::new(""),
            filter_scope: None,
            filter_auto: None,
            show_form: false,
            armed: std::collections::HashSet::new(),
        }
    }
}

/// Comma-separated hosts, trimmed, with empties dropped.
pub(crate) fn split_hosts(input: &str) -> Vec<String> {
    input
        .split(',')
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .collect()
}

/// The wot whose secrets are loaded, falling back to the displayed wot.
fn active_bot(s: &State) -> String {
    if !s.secrets_admin.loaded_bot.is_empty() {
        return s.secrets_admin.loaded_bot.clone();
    }
    let shown = s.display_bot();
    if !shown.is_empty() {
        shown
    } else {
        s.default_bot()
    }
}

/// Ask the daemon for `loaded_bot`'s secrets (names/metadata only).
fn refresh(s: &mut State) {
    if !s.connected {
        return;
    }
    let bot = active_bot(s);
    let _ = send_op(s, serde_json::json!({ "type": "list_secrets", "bot": bot }));
}

fn demo_seed() -> Vec<SecretRow> {
    vec![
        SecretRow {
            name: "GEONAMES_USER".into(),
            description: "GeoNames username".into(),
            shared: true,
            autonomous: true,
            hosts: vec!["secure.geonames.org".into()],
            created_ms: 1_720_000_000_000,
            last_used_ms: Some(1_755_000_000_000),
        },
        SecretRow {
            name: "bank-feedable-api-key".into(),
            description: "Bank feed API (read-only)".into(),
            shared: false,
            autonomous: false,
            hosts: Vec::new(),
            created_ms: 1_700_000_000_000,
            last_used_ms: None,
        },
    ]
}

fn now_ms() -> i64 {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    i64::try_from(ms).unwrap_or(i64::MAX)
}

/// Milliseconds since the epoch -> `YYYY-MM-DD` (proleptic Gregorian, UTC).
fn fmt_ms(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}")
}

fn armed_key(sec: &SecretRow) -> String {
    format!(
        "{}:{}",
        if sec.shared { "shared" } else { "private" },
        sec.name
    )
}

pub fn on_open(s: &mut State) {
    s.secrets_admin.loaded_bot = s.display_bot();
    s.secrets_admin.armed.clear();
    if !s.connected {
        s.secrets_admin.secrets = demo_seed();
    } else {
        refresh(s);
    }
}

pub fn handle_secrets(s: &mut State, msg: &serde_json::Value) -> bool {
    if get_str(msg, "type") != "secrets" {
        return false;
    }
    if let Some(arr) = get(msg, "secrets").as_array() {
        s.secrets_admin.secrets = arr
            .iter()
            .map(|x| SecretRow {
                name: get_str(x, "name"),
                description: get_str(x, "description"),
                shared: get(x, "shared").as_bool().unwrap_or(false),
                autonomous: get(x, "autonomous").as_bool().unwrap_or(false),
                hosts: get(x, "hosts")
                    .as_array()
                    .map(|h| {
                        h.iter()
                            .filter_map(|v| v.as_str().map(|v| v.to_string()))
                            .collect()
                    })
                    .unwrap_or_default(),
                created_ms: get(x, "created_ms").as_i64().unwrap_or(0),
                last_used_ms: get(x, "last_used_ms").as_i64(),
            })
            .collect();
        s.secrets_admin.armed.clear();
    }
    true
}

/// A labelled form field block (label over a full-width input row).
fn text_field<F>(
    value: &TextEdit,
    key: &str,
    label: &'static str,
    placeholder: &'static str,
    secure: bool,
    on_edit: F,
) -> El
where
    F: Fn(&mut State) -> &mut TextEdit + 'static,
{
    let mut field = text_input(value, body(13.5, 400.0))
        .key(key.to_string())
        .label(label.to_string())
        .placeholder(placeholder, c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(40.0)
        .px(12.0)
        .radius(10.0)
        .fill(c("#101010"))
        .border(1.0, c(BORDER3))
        .motion(motion::SNAP)
        .on_edit(on_edit)
        .on_input_change(|st, _tx| clear_form_error(st));
    if secure {
        field = field.secure();
    }
    col()
        .key(format!("secrets-field-{key}"))
        .w_full()
        .gap(6.0)
        .child(
            text(label.to_string())
                .font(body(11.0, 600.0))
                .color(c(TEXT3)),
        )
        .child(
            row()
                .key(format!("secrets-field-{key}-row"))
                .w_full()
                .child(field),
        )
}

/// A small non-interactive pill (scope / autonomous badges on a secret row).
fn passive_pill(key: String, label: &str, fg: Color, border: Color) -> El {
    el().key(key)
        .h(24.0)
        .px(9.0)
        .center()
        .radius(12.0)
        .fill(c("#1a1a1a"))
        .border(1.0, border)
        .child(text(label.to_string()).font(body(11.0, 600.0)).color(fg))
}

/// Filter secrets by search query (name, description, hosts), scope, and autonomous mode.
fn secrets_visible_indices(
    secrets: &[SecretRow],
    query: &str,
    scope: Option<bool>,
    auto: Option<bool>,
) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    secrets
        .iter()
        .enumerate()
        .filter(|(_, sec)| {
            if let Some(s) = scope {
                if sec.shared != s {
                    return false;
                }
            }
            if let Some(a) = auto {
                if sec.autonomous != a {
                    return false;
                }
            }
            q.is_empty()
                || sec.name.to_lowercase().contains(&q)
                || sec.description.to_lowercase().contains(&q)
                || sec.hosts.iter().any(|h| h.to_lowercase().contains(&q))
        })
        .map(|(i, _)| i)
        .collect()
}

/// Column specs `(width fraction, min width)` shared by the header and
/// every row. Fractional widths keep the wide layout roomy; min widths
/// make the flex-wrap row break onto aligned lines inside the narrow
/// Settings pane instead of collapsing Name/Hosts to zero width.
const SEC_COL_NAME: (f32, f32) = (0.175, 108.0);
const SEC_COL_SCOPE: (f32, f32) = (0.095, 74.0);
const SEC_COL_MODE: (f32, f32) = (0.135, 92.0);
const SEC_COL_HOSTS: (f32, f32) = (0.16, 100.0);
const SEC_COL_USED: (f32, f32) = (0.165, 96.0);
const SEC_COL_ACTIONS: (f32, f32) = (0.155, 128.0);
const SEC_TABLE_GAP: f32 = 8.0;

fn sec_cell(spec: (f32, f32)) -> El {
    row()
        .w_frac(spec.0)
        .min_w(spec.1 * theme::layout_factor())
        .center_y()
}

fn secrets_th(key: &str, label: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .font(body(12.5, 500.0))
        .color(c(TEXT3))
        .shrink()
}

fn secrets_table_header() -> El {
    row()
        .key("secrets-table-head")
        .w_full()
        .min_h(38.0)
        .px(14.0)
        .py(6.0)
        .gap(SEC_TABLE_GAP)
        .flex_wrap()
        .center_y()
        .child(sec_cell(SEC_COL_NAME).child(secrets_th("secrets-th-name", "Name").truncate()))
        .child(sec_cell(SEC_COL_SCOPE).child(secrets_th("secrets-th-scope", "Scope")))
        .child(sec_cell(SEC_COL_MODE).child(secrets_th("secrets-th-mode", "Mode")))
        .child(sec_cell(SEC_COL_HOSTS).child(secrets_th("secrets-th-hosts", "Hosts").truncate()))
        .child(sec_cell(SEC_COL_USED).child(secrets_th("secrets-th-used", "Used / Added")))
        .child(
            sec_cell(SEC_COL_ACTIONS)
                .justify_end()
                .child(secrets_th("secrets-th-actions", "Actions")),
        )
}

/// Reset the add form to its defaults: empty fields, Private and
/// autonomous off.
fn reset_form(s: &mut State) {
    s.secrets_admin.form_value.clear();
    s.secrets_admin.form_name.clear();
    s.secrets_admin.form_description.clear();
    s.secrets_admin.form_hosts.clear();
    s.secrets_admin.form_shared = false;
    s.secrets_admin.form_autonomous = false;
}

fn clear_form_error(s: &mut State) {
    if s.secrets_admin.status_error {
        s.secrets_admin.status.clear();
        s.secrets_admin.status_error = false;
    }
}

/// Close the add-secret form modal, clearing drafts and status (shared by
/// Cancel, the top-right X and modal dismissal).
fn close_form(s: &mut State) {
    s.secrets_admin.show_form = false;
    reset_form(s);
    s.secrets_admin.status.clear();
    s.secrets_admin.status_error = false;
}

/// Two labelled date lines for a secret row: whether/when it was last
/// used and when it was added, so the header never promises an ambiguous
/// single date.
fn secret_date_lines(sec: &SecretRow) -> (String, String) {
    let used = match sec.last_used_ms {
        Some(ms) => format!("Used {}", fmt_ms(ms)),
        None => "Never used".to_string(),
    };
    (used, format!("Added {}", fmt_ms(sec.created_ms)))
}

pub fn modal_view(s: &State) -> El {
    let bot = active_bot(s);
    let shared_label = if s.secrets_admin.form_shared {
        "Shared — every wot".to_string()
    } else {
        format!("Private to {}", s.bot_tag(&bot))
    };
    let mut add = col()
        .key("secrets-add")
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
        .modal(true, close_form)
        .child(
            row()
                .key("secrets-add-head")
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text("Store a secret".to_string())
                        .font(body(15.0, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(pill_button(
                    "secrets-form-cancel".into(),
                    "Cancel".into(),
                    false,
                    |st: &mut State| close_form(st),
                ))
                .child(
                    el().key("secrets-form-close")
                        .role("button")
                        .label("Close secret form".to_string())
                        .help("Close secret form")
                        .size(30.0, 30.0)
                        .center()
                        .radius(15.0)
                        .fill(c("#1a1a1a"))
                        .border(1.0, c(BORDER3))
                        .hover_fill(c("#2a2a2a"))
                        .press_scale(0.96)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|st: &mut State| close_form(st))
                        .shrink()
                        .child(icons::icon(
                            "secrets-form-close-icon",
                            icons::Icon::X,
                            14.0,
                            c(TEXT2),
                        )),
                ),
        )
        .child(
            text("Stored encrypted. You will never see the value again — only its name.")
                .mt(3.0)
                .font(body(12.5, 400.0))
                .color(c(TEXT3))
                .w_full(),
        )
        .child(
            text_field(
                &s.secrets_admin.form_name,
                "secrets-form-name",
                "Name",
                "NAME — letters, digits, _ or -",
                false,
                |st: &mut State| &mut st.secrets_admin.form_name,
            )
            .mt(14.0),
        )
        .child(
            text_field(
                &s.secrets_admin.form_value,
                "secrets-form-value",
                "Value",
                "Value — stored encrypted, never shown again",
                true,
                |st: &mut State| &mut st.secrets_admin.form_value,
            )
            .mt(12.0),
        )
        .child(
            text_field(
                &s.secrets_admin.form_description,
                "secrets-form-description",
                "Description",
                "What is it for? (optional)",
                false,
                |st: &mut State| &mut st.secrets_admin.form_description,
            )
            .mt(12.0),
        )
        .child(
            text_field(
                &s.secrets_admin.form_hosts,
                "secrets-form-hosts",
                "Allowed hosts",
                "Allowed hosts, comma-separated — required for autonomous",
                false,
                |st: &mut State| &mut st.secrets_admin.form_hosts,
            )
            .mt(12.0),
        )
        .child(
            row()
                .key("secrets-form-toggles")
                .w_full()
                .gap(8.0)
                .mt(14.0)
                .center_y()
                .flex_wrap()
                .child(mini_pill(
                    "secrets-form-shared",
                    &shared_label,
                    s.secrets_admin.form_shared,
                    |st: &mut State| {
                        st.secrets_admin.form_shared = !st.secrets_admin.form_shared;
                        clear_form_error(st);
                    },
                ))
                .child(mini_pill(
                    "secrets-form-autonomous",
                    "Autonomous",
                    s.secrets_admin.form_autonomous,
                    |st: &mut State| {
                        st.secrets_admin.form_autonomous = !st.secrets_admin.form_autonomous;
                        clear_form_error(st);
                    },
                )),
        )
        .child(
            text(
                "Autonomous: used without asking, every use guardian-reviewed. \
                 Needs at least one host."
                    .to_string(),
            )
            .mt(8.0)
            .font(body(11.5, 400.0))
            .color(c(TEXT3))
            .w_full(),
        )
        .child(
            row()
                .key("secrets-form-actions")
                .gap(10.0)
                .mt(14.0)
                .center_y()
                .child(pill_button(
                    "secrets-store".into(),
                    "Store secret".into(),
                    true,
                    |st: &mut State| {
                        let name = st.secrets_admin.form_name.text.trim().to_string();
                        // The value is sent once and never logged or kept around.
                        let value = st.secrets_admin.form_value.text.clone();
                        let description = st.secrets_admin.form_description.text.trim().to_string();
                        let hosts_text = st.secrets_admin.form_hosts.text.clone();
                        let hosts = split_hosts(&hosts_text);
                        let shared = st.secrets_admin.form_shared;
                        let autonomous = st.secrets_admin.form_autonomous;
                        if name.is_empty() {
                            st.secrets_admin.status = "Give the secret a name first.".into();
                            st.secrets_admin.status_error = true;
                            return;
                        }
                        if value.trim().is_empty() {
                            st.secrets_admin.status =
                                "Paste the secret value — it is stored encrypted and \
                                 never shown again."
                                    .into();
                            st.secrets_admin.status_error = true;
                            return;
                        }
                        if autonomous && hosts.is_empty() {
                            st.secrets_admin.status =
                                "Autonomous secrets need at least one allowed host.".into();
                            st.secrets_admin.status_error = true;
                            return;
                        }
                        let bot = active_bot(st);
                        if st.connected {
                            let _ = send_op(
                                st,
                                serde_json::json!({
                                    "type": "set_secret",
                                    "bot": bot,
                                    "name": name.clone(),
                                    "value": value,
                                    "description": description,
                                    "shared": shared,
                                    "autonomous": autonomous,
                                    "hosts": hosts,
                                }),
                            );
                        } else {
                            // Demo/offline: keep the list alive locally. The
                            // value itself is not retained anywhere.
                            st.secrets_admin
                                .secrets
                                .retain(|x| !(x.name == name && x.shared == shared));
                            st.secrets_admin.secrets.push(SecretRow {
                                name: name.clone(),
                                description,
                                shared,
                                autonomous,
                                hosts,
                                created_ms: now_ms(),
                                last_used_ms: None,
                            });
                        }
                        reset_form(st);
                        st.secrets_admin.show_form = false;
                        st.secrets_admin.status =
                            format!("Stored {name} — write-only from here on.");
                        st.secrets_admin.status_error = false;
                        refresh(st);
                    },
                )),
        );
    if s.secrets_admin.status_error && !s.secrets_admin.status.is_empty() {
        add = add.child(
            text(s.secrets_admin.status.clone())
                .key("secrets-modal-status")
                .mt(10.0)
                .font(body(12.5, 500.0))
                .color(c(RED))
                .w_full(),
        );
    }
    add
}

pub fn view(s: &State) -> El {
    let bot = active_bot(s);
    let mut page = col()
        .key("secrets-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(14.0);

    // ---- explainer
    page = page.child(
        col()
            .key("secrets-explainer")
            .w_full()
            .radius(18.0)
            .fill(c(SURFACE))
            .border(1.0, c(BORDER2))
            .px(18.0)
            .py(14.0)
            .transition(enter_snap())
            .enter_in_instant()
            .child(
                text(
                    "The vault — API keys wots can use but never read. Values are encrypted \
                     at rest,\nwrite-only here and scrubbed from every tool output. Each use \
                     of an autonomous secret is reviewed by the guardian."
                        .to_string(),
                )
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .w_full()
                .shrink()
                .min_w(0.0)
                .wrap(),
            ),
    );

    // ---- bot chips
    let mut chips = row()
        .key("secrets-bots")
        .w_full()
        .gap(8.0)
        .center_y()
        .flex_wrap();
    for b in &s.bots {
        let bid = b.id.clone();
        chips = chips.child(mini_pill(
            &format!("secrets-bot/{}", b.id),
            &b.label(),
            b.id == bot,
            move |st: &mut State| {
                st.secrets_admin.loaded_bot = bid.clone();
                st.secrets_admin.armed.clear();
                st.secrets_admin.status.clear();
                st.secrets_admin.status_error = false;
                refresh(st);
            },
        ));
    }
    page = page.child(chips);

    // ---- toolbar: search + Add secret button on top right of table
    let (search_bw, search_bc) = if s.secrets_admin.query.focused {
        (1.5, TEXT)
    } else {
        (1.0, BORDER2)
    };
    let search_field = text_input(&s.secrets_admin.query, body(13.0, 400.0))
        .key("secrets-search")
        .label("Search secrets")
        .placeholder("Search secrets\u{2026}", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(160.0)
        .h(36.0)
        .px(14.0)
        .radius(18.0)
        .fill(c(SURFACE2))
        .border(search_bw, c(search_bc))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.secrets_admin.query);
    page = page.child(
        row()
            .key("secrets-toolbar")
            .w_full()
            .flex_wrap()
            .gap(8.0)
            .center_y()
            .child(search_field)
            .child(pill_button(
                "secrets-open-add".into(),
                if s.secrets_admin.show_form {
                    "Close"
                } else {
                    "+ Add secret"
                }
                .into(),
                !s.secrets_admin.show_form,
                |st: &mut State| {
                    if st.secrets_admin.show_form {
                        close_form(st);
                    } else {
                        reset_form(st);
                        clear_form_error(st);
                        st.secrets_admin.show_form = true;
                    }
                },
            )),
    );

    // ---- filters
    page = page.child(
        row()
            .key("secrets-filters")
            .w_full()
            .flex_wrap()
            .gap(6.0)
            .center_y()
            .child(mini_pill(
                "secrets-filter-all",
                "All",
                s.secrets_admin.filter_scope.is_none() && s.secrets_admin.filter_auto.is_none(),
                |st: &mut State| {
                    st.secrets_admin.filter_scope = None;
                    st.secrets_admin.filter_auto = None;
                },
            ))
            .child(mini_pill(
                "secrets-filter-private",
                "Private",
                s.secrets_admin.filter_scope == Some(false),
                |st: &mut State| {
                    st.secrets_admin.filter_scope = if st.secrets_admin.filter_scope == Some(false)
                    {
                        None
                    } else {
                        Some(false)
                    };
                },
            ))
            .child(mini_pill(
                "secrets-filter-shared",
                "Shared",
                s.secrets_admin.filter_scope == Some(true),
                |st: &mut State| {
                    st.secrets_admin.filter_scope = if st.secrets_admin.filter_scope == Some(true) {
                        None
                    } else {
                        Some(true)
                    };
                },
            ))
            .child(
                el().key("secrets-filter-sep")
                    .w(1.0)
                    .h(16.0)
                    .mx(4.0)
                    .fill(c(BORDER2)),
            )
            .child(mini_pill(
                "secrets-filter-auto",
                "Autonomous",
                s.secrets_admin.filter_auto == Some(true),
                |st: &mut State| {
                    st.secrets_admin.filter_auto = if st.secrets_admin.filter_auto == Some(true) {
                        None
                    } else {
                        Some(true)
                    };
                },
            )),
    );

    if !s.secrets_admin.status.is_empty() {
        page = page.child(
            text(s.secrets_admin.status.clone())
                .key("secrets-status")
                .font(body(12.5, 500.0))
                .color(c(if s.secrets_admin.status_error {
                    RED
                } else {
                    GREEN_OK
                }))
                .w_full(),
        );
    }

    // ---- table
    let visible = secrets_visible_indices(
        &s.secrets_admin.secrets,
        &s.secrets_admin.query.text,
        s.secrets_admin.filter_scope,
        s.secrets_admin.filter_auto,
    );
    let mut table = col()
        .key("secrets-table")
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .enter_in_instant()
        .child(secrets_table_header());

    if s.secrets_admin.secrets.is_empty() {
        table = table
            .child(hairline_el("secrets-table-div-empty", BORDER))
            .child(
                col().key("secrets-empty").w_full().px(14.0).py(16.0).child(
                    text(format!(
                        "No secrets for {} yet. Click + Add secret above to store one.",
                        s.bot_tag(&bot)
                    ))
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3))
                    .w_full(),
                ),
            );
    } else if visible.is_empty() {
        let msg = if s.secrets_admin.query.text.trim().is_empty() {
            "No secrets match the active filters.".to_string()
        } else {
            format!("No secrets match \"{}\".", s.secrets_admin.query.text)
        };
        table = table
            .child(hairline_el("secrets-table-div-nomatch", BORDER))
            .child(
                row()
                    .key("secrets-no-match-row")
                    .w_full()
                    .px(14.0)
                    .py(12.0)
                    .gap(10.0)
                    .center_y()
                    .child(
                        text(msg)
                            .key("secrets-no-match")
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(mini_pill(
                        "secrets-clear-filters",
                        "Clear filters",
                        false,
                        |st: &mut State| {
                            st.secrets_admin.query.clear();
                            st.secrets_admin.filter_scope = None;
                            st.secrets_admin.filter_auto = None;
                        },
                    )),
            );
    } else {
        for (pos, &si) in visible.iter().enumerate() {
            let sec = &s.secrets_admin.secrets[si];
            if pos > 0 {
                table = table.child(hairline_el(&format!("secrets-table-div-{pos}"), BORDER));
            } else {
                table = table.child(hairline_el("secrets-table-div-head", BORDER));
            }
            let scope = if sec.shared { "shared" } else { "private" };
            let row_key = format!("secret-row/{scope}-{}", sec.name);
            let arm_key = armed_key(sec);
            let armed = s.secrets_admin.armed.contains(&arm_key);
            let hosts_line = if sec.hosts.is_empty() {
                "Any approved".to_string()
            } else {
                sec.hosts.join(", ")
            };
            let (used_line, added_line) = secret_date_lines(sec);
            let del_name = sec.name.clone();
            let del_shared = sec.shared;
            let del_key = arm_key;
            let mut name_col = col()
                .key(format!("{row_key}-name"))
                .w_frac(SEC_COL_NAME.0)
                .min_w(SEC_COL_NAME.1 * theme::layout_factor())
                .gap(2.0)
                .child(
                    text(sec.name.clone())
                        .font(body(13.5, 600.0).mono())
                        .color(c(TEXT))
                        .w_full()
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                );
            if !sec.description.is_empty() {
                name_col = name_col.child(
                    text(sec.description.clone())
                        .font(body(11.5, 400.0))
                        .color(c(TEXT3))
                        .w_full()
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                );
            }
            let mode_cell = if sec.autonomous {
                passive_pill(
                    format!("{row_key}-autonomous"),
                    "Autonomous",
                    c(AMBER),
                    c(AMBER),
                )
            } else {
                passive_pill(format!("{row_key}-ask"), "Ask", c(TEXT3), c(BORDER3))
            };
            let used_color = if sec.last_used_ms.is_some() {
                TEXT2
            } else {
                TEXT3
            };
            table = table.child(
                row()
                    .key(row_key.clone())
                    .w_full()
                    .min_h(48.0)
                    .px(14.0)
                    .py(8.0)
                    .gap(SEC_TABLE_GAP)
                    .flex_wrap()
                    .center_y()
                    .transition(enter_snap())
                    .enter_in_instant()
                    .enter_delay(pos as f32 * 0.03)
                    .child(name_col)
                    .child(sec_cell(SEC_COL_SCOPE).child(passive_pill(
                        format!("{row_key}-scope"),
                        if sec.shared { "Shared" } else { "Private" },
                        if sec.shared { c(TEXT) } else { c(TEXT3) },
                        c(BORDER3),
                    )))
                    .child(sec_cell(SEC_COL_MODE).child(mode_cell))
                    .child(
                        sec_cell(SEC_COL_HOSTS)
                            .key(format!("{row_key}-hosts"))
                            .child(
                                text(hosts_line)
                                    .font(body(12.0, 400.0).mono())
                                    .color(c(MUTED))
                                    .w_full()
                                    .shrink()
                                    .min_w(0.0)
                                    .wrap_anywhere(),
                            ),
                    )
                    .child(
                        sec_cell(SEC_COL_USED).child(
                            col()
                                .key(format!("{row_key}-dates"))
                                .w_full()
                                .shrink()
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(used_line)
                                        .key(format!("{row_key}-used"))
                                        .font(body(11.5, 400.0))
                                        .color(c(used_color))
                                        .w_full()
                                        .min_w(0.0)
                                        .truncate(),
                                )
                                .child(
                                    text(added_line)
                                        .key(format!("{row_key}-added"))
                                        .font(body(11.5, 400.0))
                                        .color(c(TEXT3))
                                        .w_full()
                                        .min_w(0.0)
                                        .truncate(),
                                ),
                        ),
                    )
                    .child(
                        sec_cell(SEC_COL_ACTIONS)
                            .key(format!("{row_key}-actions"))
                            .justify_end()
                            .child(pill_button(
                                format!("secret-delete/{scope}-{}", sec.name),
                                if armed {
                                    "Confirm delete".into()
                                } else {
                                    "Delete?".into()
                                },
                                armed,
                                move |st: &mut State| {
                                    if st.secrets_admin.armed.remove(&del_key) {
                                        let bot = active_bot(st);
                                        if st.connected {
                                            let _ = send_op(
                                                st,
                                                serde_json::json!({
                                                    "type": "delete_secret",
                                                    "bot": bot,
                                                    "name": del_name.clone(),
                                                    "shared": del_shared,
                                                }),
                                            );
                                        } else {
                                            st.secrets_admin.secrets.retain(|x| {
                                                !(x.name == del_name && x.shared == del_shared)
                                            });
                                        }
                                        st.secrets_admin.status = format!("Deleted {del_name}.");
                                        st.secrets_admin.status_error = false;
                                        refresh(st);
                                    } else {
                                        st.secrets_admin.armed.insert(del_key.clone());
                                    }
                                },
                            )),
                    ),
            );
        }
    }
    page = page.child(table);
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_hosts_trims_and_drops_empties() {
        assert_eq!(
            split_hosts("a.com, b.com ,,  c.com "),
            vec![
                "a.com".to_string(),
                "b.com".to_string(),
                "c.com".to_string()
            ]
        );
        assert!(split_hosts("").is_empty());
        assert!(split_hosts(" , ,").is_empty());
    }

    #[test]
    fn fmt_ms_formats_utc_dates() {
        assert_eq!(fmt_ms(0), "1970-01-01");
        assert_eq!(fmt_ms(1_700_000_000_000), "2023-11-14");
    }

    #[test]
    fn handle_secrets_parses_a_minimal_list_reply() {
        let mut s = crate::demo_state();
        let msg = serde_json::json!({
            "type": "secrets",
            "req_id": "r1",
            "secrets": [
                {
                    "name": "GEONAMES_USER",
                    "description": "GeoNames username",
                    "shared": true,
                    "autonomous": true,
                    "hosts": ["secure.geonames.org"],
                    "created_ms": 1_700_000_000_000_i64,
                    "last_used_ms": null
                },
                {
                    "name": "LOCAL_TOKEN",
                    "description": "",
                    "shared": false,
                    "autonomous": false,
                    "hosts": [],
                    "created_ms": 1_720_000_000_000_i64,
                    "last_used_ms": 1_755_000_000_000_i64
                }
            ]
        });
        assert!(handle_secrets(&mut s, &msg));
        let got = &s.secrets_admin.secrets;
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].name, "GEONAMES_USER");
        assert!(got[0].shared && got[0].autonomous);
        assert_eq!(got[0].hosts, vec!["secure.geonames.org".to_string()]);
        assert_eq!(got[0].last_used_ms, None);
        assert_eq!(got[1].name, "LOCAL_TOKEN");
        assert!(!got[1].shared && !got[1].autonomous);
        assert_eq!(got[1].last_used_ms, Some(1_755_000_000_000));
        // Other message types are not ours.
        assert!(!handle_secrets(
            &mut s,
            &serde_json::json!({ "type": "bots", "bots": [] })
        ));
    }

    fn press_key(r: &mut rune::Runtime<State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("press {key} present"));
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        for _ in 0..3 {
            r.frame(1.0 / 60.0);
        }
    }

    fn type_text(r: &mut rune::Runtime<State>, text: &str) {
        for ch in text.chars() {
            r.key(rune::KeyEvent {
                key: rune::Key::Text(ch.to_string()),
                mods: rune::Mods::default(),
            });
            r.frame(1.0 / 60.0);
        }
    }

    fn secrets_runtime_at(s: State, w: f32, h: f32) -> rune::Runtime<State> {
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
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
        r
    }

    fn secrets_state() -> State {
        let mut s = crate::demo_state();
        s.settings_open = true;
        s.last_settings_open = true;
        crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Secrets);
        let bot = s.display_bot();
        s.last_display_bot = bot.clone();
        s.last_settings_rail = Some(crate::settings_page::RailDest::Secrets);
        s.secrets_admin.loaded_bot = bot;
        s.secrets_admin.secrets = demo_seed();
        s
    }

    #[test]
    fn secrets_form_resets_toggles_after_cancel_and_success() {
        let mut r = secrets_runtime_at(secrets_state(), 1280.0, 800.0);
        press_key(&mut r, "secrets-open-add");
        assert!(r.find("secrets-add").is_some(), "add modal opens");
        press_key(&mut r, "secrets-form-shared");
        press_key(&mut r, "secrets-form-autonomous");
        assert!(r.state.secrets_admin.form_shared);
        assert!(r.state.secrets_admin.form_autonomous);
        press_key(&mut r, "secrets-form-cancel");
        assert!(!r.state.secrets_admin.show_form);
        assert!(!r.state.secrets_admin.form_shared, "shared reset on cancel");
        assert!(
            !r.state.secrets_admin.form_autonomous,
            "autonomous reset on cancel"
        );
        press_key(&mut r, "secrets-open-add");
        assert!(
            !r.state.secrets_admin.form_shared && !r.state.secrets_admin.form_autonomous,
            "reopened form is Private + autonomous off after cancel"
        );
        assert!(r.state.secrets_admin.form_name.text.is_empty());

        // Toggle both on again, fill valid fields, store; defaults return.
        press_key(&mut r, "secrets-form-shared");
        press_key(&mut r, "secrets-form-autonomous");
        r.update(|s, _| {
            s.secrets_admin.form_name = TextEdit::new("TOKEN");
            s.secrets_admin.form_value = TextEdit::new("v");
            s.secrets_admin.form_hosts = TextEdit::new("example.com");
        });
        for _ in 0..3 {
            r.frame(1.0 / 60.0);
        }
        press_key(&mut r, "secrets-store");
        assert!(!r.state.secrets_admin.show_form, "store closes the modal");
        assert!(r.state.secrets_admin.status.starts_with("Stored TOKEN"));
        assert!(
            !r.state.secrets_admin.form_shared && !r.state.secrets_admin.form_autonomous,
            "toggles reset after successful store"
        );
        press_key(&mut r, "secrets-open-add");
        assert!(
            !r.state.secrets_admin.form_shared && !r.state.secrets_admin.form_autonomous,
            "reopened form is Private + autonomous off after store"
        );
        assert!(r.state.secrets_admin.form_name.text.is_empty());
        assert!(r.state.secrets_admin.form_value.text.is_empty());
    }

    #[test]
    fn secrets_validation_error_clears_on_edit() {
        let mut r = secrets_runtime_at(secrets_state(), 1280.0, 800.0);
        press_key(&mut r, "secrets-open-add");
        press_key(&mut r, "secrets-store");
        assert!(r.find("secrets-add").is_some());
        assert!(r.find("secrets-modal-status").is_some());
        assert!(r.state.secrets_admin.status_error);
        press_key(&mut r, "secrets-form-name");
        r.update(|s, _| s.secrets_admin.form_name.focused = true);
        r.frame(1.0 / 60.0);
        type_text(&mut r, "TOKEN");
        assert_eq!(r.state.secrets_admin.form_name.text, "TOKEN");
        assert!(!r.state.secrets_admin.status_error);
        assert!(r.state.secrets_admin.status.is_empty());
        assert!(r.find("secrets-modal-status").is_none());

        // Autonomous without hosts errors; toggling clears it.
        r.update(|s, _| {
            s.secrets_admin.form_value = TextEdit::new("v");
            s.secrets_admin.form_autonomous = true;
        });
        r.frame(1.0 / 60.0);
        press_key(&mut r, "secrets-store");
        assert!(r.state.secrets_admin.status.contains("allowed host"));
        assert!(r.find("secrets-modal-status").is_some());
        press_key(&mut r, "secrets-form-autonomous");
        assert!(!r.state.secrets_admin.status_error);
        assert!(r.find("secrets-modal-status").is_none());
    }

    #[test]
    fn secrets_used_added_header_and_cell_dates_are_truthful() {
        let rows = demo_seed();
        let (used, added) = secret_date_lines(&rows[0]);
        assert_eq!(used, format!("Used {}", fmt_ms(1_755_000_000_000)));
        assert_eq!(added, format!("Added {}", fmt_ms(1_720_000_000_000)));
        let (used2, added2) = secret_date_lines(&rows[1]);
        assert_eq!(used2, "Never used");
        assert_eq!(added2, format!("Added {}", fmt_ms(1_700_000_000_000)));

        let r = secrets_runtime_at(secrets_state(), 1280.0, 800.0);
        let text_of = |r: &rune::Runtime<State>, key: &str| {
            r.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .and_then(|e| e.text)
                .unwrap_or_else(|| panic!("{key} has text"))
        };
        assert_eq!(text_of(&r, "secrets-th-used"), "Used / Added");
        assert_eq!(
            text_of(&r, "secret-row/shared-GEONAMES_USER-used"),
            format!("Used {}", fmt_ms(1_755_000_000_000))
        );
        assert_eq!(
            text_of(&r, "secret-row/shared-GEONAMES_USER-added"),
            format!("Added {}", fmt_ms(1_720_000_000_000))
        );
        assert_eq!(
            text_of(&r, "secret-row/private-bank-feedable-api-key-used"),
            "Never used"
        );
        assert_eq!(
            text_of(&r, "secret-row/private-bank-feedable-api-key-added"),
            format!("Added {}", fmt_ms(1_700_000_000_000))
        );
    }

    #[test]
    fn secrets_table_fits_narrow_settings_modal_at_900() {
        let r = secrets_runtime_at(secrets_state(), 900.0, 600.0);
        let elems = r.elements();
        let rect_of = |key: &str| {
            elems
                .iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("{key} present"))
        };
        let table = rect_of("secrets-table");
        assert!(
            rect_of("secrets-search")[2] >= 140.0,
            "search field stays usable at 900: {:?}",
            rect_of("secrets-search")
        );
        for key in [
            "secrets-th-name",
            "secrets-th-scope",
            "secrets-th-mode",
            "secrets-th-hosts",
            "secrets-th-used",
            "secrets-th-actions",
            "secret-row/private-bank-feedable-api-key-name",
            "secret-row/private-bank-feedable-api-key-hosts",
            "secret-row/shared-GEONAMES_USER-dates",
            "secret-row/private-bank-feedable-api-key-actions",
            "secret-delete/private-bank-feedable-api-key",
        ] {
            let rect = rect_of(key);
            assert!(rect[2] > 1.0, "{key} has positive width: {rect:?}");
        }
        assert!(
            rect_of("secret-row/private-bank-feedable-api-key-name")[2] >= 60.0,
            "Name column has real width: {:?}",
            rect_of("secret-row/private-bank-feedable-api-key-name")
        );
        assert!(
            rect_of("secret-row/private-bank-feedable-api-key-hosts")[2] >= 90.0,
            "Hosts column remains readable at 900: {:?}",
            rect_of("secret-row/private-bank-feedable-api-key-hosts")
        );
        let btn = rect_of("secret-delete/private-bank-feedable-api-key");
        assert!(
            btn[0] >= table[0] - 1.0 && btn[0] + btn[2] <= table[0] + table[2] + 1.0,
            "delete button inside table: {btn:?} vs {table:?}"
        );
        for e in &elems {
            if e.exiting {
                continue;
            }
            let Some(key) = e.key.as_deref() else {
                continue;
            };
            if key.starts_with("secret") {
                assert!(
                    e.rect[0] + e.rect[2] <= 901.0,
                    "element past window right edge: {key} rect={:?}",
                    e.rect
                );
            }
        }
    }
}
