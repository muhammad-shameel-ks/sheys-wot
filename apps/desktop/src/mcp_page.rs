//! MCP servers page: per-wot server list with status, sign-in, and add/remove.

use std::collections::HashSet;

use serde_json::Value;

use crate::*;

/// One configured MCP server, as reported in `McpServerInfo`.
#[derive(Clone, Debug)]
pub struct McpServer {
    pub name: String,
    pub scope: String,
    pub target: String,
    pub status: String,
    pub detail: String,
    pub tools: Vec<String>,
    pub oauth: bool,
}

pub struct McpState {
    pub loaded_bot: String,
    pub servers: Vec<McpServer>,
    pub status: String,
    pub status_error: bool,
    pub expanded: HashSet<String>,
    pub armed: HashSet<String>,
    pub auth_url: String,
    pub auth_name: String,
    pub form_name: TextEdit,
    pub form_target: TextEdit,
    pub form_args: TextEdit,
    pub form_global: bool,
    pub form_oauth: bool,
    pub callback_url: TextEdit,
    /// Live table filter (toolbar search field).
    pub query: TextEdit,
    /// Optional status filter (`None` = all, or `"connected"`,
    /// `"needs_auth"`, `"off"`, `"failed"`).
    pub filter_status: Option<String>,
    /// Optional scope filter (`None` = all, or `"wot"`, `"global"`).
    pub filter_scope: Option<String>,
    /// Whether the add/edit server drawer card is open.
    pub show_form: bool,
    /// `(scope, name)` of the server loaded into the add form for
    /// editing, if any. The daemon's `set_mcp` is an add-or-replace
    /// upsert by (scope, name), so editing needs no new op: same
    /// scope is a single replace, a scope change is remove + set.
    pub editing: Option<(String, String)>,
}

impl Default for McpState {
    fn default() -> Self {
        Self {
            loaded_bot: String::new(),
            servers: Vec::new(),
            status: String::new(),
            status_error: false,
            expanded: HashSet::new(),
            armed: HashSet::new(),
            auth_url: String::new(),
            auth_name: String::new(),
            form_name: TextEdit::new(""),
            form_target: TextEdit::new(""),
            form_args: TextEdit::new(""),
            form_global: false,
            form_oauth: false,
            callback_url: TextEdit::new(""),
            query: TextEdit::new(""),
            filter_status: None,
            filter_scope: None,
            show_form: false,
            editing: None,
        }
    }
}

fn refresh(s: &mut State) {
    let bot = s.mcp.loaded_bot.clone();
    let _ = send_op(s, serde_json::json!({ "type": "list_mcp", "bot": bot }));
}

fn seed_demo(s: &mut State) {
    s.mcp.servers = vec![
        McpServer {
            name: "filesystem".into(),
            scope: "global".into(),
            target: "npx -y @modelcontextprotocol/server-filesystem /tmp".into(),
            status: "connected".into(),
            detail: String::new(),
            tools: vec![
                "read_file".into(),
                "write_file".into(),
                "list_directory".into(),
            ],
            oauth: false,
        },
        McpServer {
            name: "github".into(),
            scope: "wot".into(),
            target: "https://api.githubcopilot.com/mcp/".into(),
            status: "needs_auth".into(),
            detail: "Sign-in required".into(),
            tools: Vec::new(),
            oauth: true,
        },
        McpServer {
            name: "legacy-weather".into(),
            scope: "wot".into(),
            target: "weather-mcp".into(),
            status: "off".into(),
            detail: String::new(),
            tools: Vec::new(),
            oauth: false,
        },
    ];
    s.mcp.status_error = false;
}

pub fn on_open(s: &mut State) {
    s.mcp.loaded_bot = s.display_bot();
    s.mcp.auth_url.clear();
    s.mcp.auth_name.clear();
    if !s.connected {
        seed_demo(s);
    } else {
        refresh(s);
    }
}

fn parse_server(v: &Value) -> McpServer {
    let scope = get_str(v, "scope");
    let status = get_str(v, "status");
    McpServer {
        name: get_str(v, "name"),
        scope: if scope == "global" {
            "global".into()
        } else {
            "wot".into()
        },
        target: get_str(v, "target"),
        status: if status.is_empty() {
            "off".into()
        } else {
            status
        },
        detail: get_str(v, "detail"),
        tools: get(v, "tools")
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.as_str().map(|x| x.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        oauth: get(v, "oauth").as_bool().unwrap_or(false),
    }
}

pub fn handle_mcp(s: &mut State, msg: &Value) -> bool {
    match get_str(msg, "type").as_str() {
        "mcp" => {
            let arr = get(msg, "servers").as_array().cloned().unwrap_or_default();
            s.mcp.servers = arr.iter().map(parse_server).collect();
            if s.mcp.status == "Refreshing servers…" || s.mcp.status == "Restarting servers…" {
                s.mcp.status.clear();
            }
            true
        }
        "mcp_auth" => {
            s.mcp.auth_url = get_str(msg, "url");
            s.mcp.status =
                "Finish signing in in your browser; the server connects by itself.".into();
            s.mcp.status_error = false;
            true
        }
        _ => false,
    }
}

/// Reset the add/edit form to its defaults: empty text fields and
/// This wot / OAuth off.
fn reset_form(s: &mut State) {
    s.mcp.form_name = TextEdit::new("");
    s.mcp.form_target = TextEdit::new("");
    s.mcp.form_args = TextEdit::new("");
    s.mcp.form_global = false;
    s.mcp.form_oauth = false;
}

fn clear_form_status(s: &mut State) {
    s.mcp.status.clear();
    s.mcp.status_error = false;
}

/// Close the add/edit form modal, clearing drafts and status (shared by
/// Cancel, the top-right X and modal dismissal).
fn close_form(s: &mut State) {
    s.mcp.editing = None;
    s.mcp.show_form = false;
    reset_form(s);
    clear_form_status(s);
}

/// Split an args string into argv tokens on whitespace, respecting
/// single/double quotes and backslash escapes (the quotes themselves are
/// stripped, shell-style).
fn split_args(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' {
                    if matches!(chars.peek(), Some('"') | Some('\\')) {
                        cur.push(chars.next().unwrap_or_default());
                    } else {
                        cur.push(ch);
                    }
                } else {
                    cur.push(ch);
                }
            }
            None => {
                if ch.is_whitespace() {
                    if in_token {
                        out.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                } else if ch == '\'' || ch == '"' {
                    in_token = true;
                    quote = Some(ch);
                } else if ch == '\\' {
                    in_token = true;
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                } else {
                    in_token = true;
                    cur.push(ch);
                }
            }
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

fn quote_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".into();
    }
    let needs_quote = arg
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '\'' | '"' | '\\'));
    if !needs_quote {
        return arg.to_string();
    }
    if !arg.contains('"') && !arg.contains('\\') {
        return format!("\"{arg}\"");
    }
    if !arg.contains('\'') {
        return format!("'{arg}'");
    }
    let mut out = String::from("\"");
    for ch in arg.chars() {
        if ch == '"' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// Join argv tokens back into a shell-like string so `split_args` can
/// recover the original tokens (tokens with spaces or quotes are quoted).
fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|a| quote_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Load a server into the add form for editing. The daemon reports a
/// local target as `command + args` joined with spaces (`describe`),
/// so the first token goes back to Target and the rest (quote-aware) to
/// Args; an http target is a URL and Args stays empty.
fn start_edit(s: &mut State, name: &str, scope: &str, target: &str, oauth: bool) {
    let (target_text, args_text) = if target.starts_with("http") {
        (target.to_string(), String::new())
    } else {
        let tokens = split_args(target);
        let first = tokens.first().cloned().unwrap_or_default();
        let rest = if tokens.len() > 1 {
            join_args(&tokens[1..])
        } else {
            String::new()
        };
        (first, rest)
    };
    s.mcp.form_name = TextEdit::new(name);
    s.mcp.form_target = TextEdit::new(&target_text);
    s.mcp.form_args = TextEdit::new(&args_text);
    s.mcp.form_global = scope == "global";
    s.mcp.form_oauth = oauth;
    s.mcp.show_form = true;
    s.mcp.editing = Some((scope.to_string(), name.to_string()));
    s.mcp.status = format!("Editing {name} — change the target or scope, then save.");
    s.mcp.status_error = false;
}

fn add_server(s: &mut State) {
    let editing = s.mcp.editing.clone();
    // While editing, the name is the server's identity (fixed text in
    // the form); scope may still change.
    let name = match &editing {
        Some((_, edit_name)) => edit_name.clone(),
        None => s.mcp.form_name.text.trim().to_string(),
    };
    let target = s.mcp.form_target.text.trim().to_string();
    if name.is_empty() || target.is_empty() {
        s.mcp.status =
            "Give the server a name and a target (a local command or an https:// URL).".into();
        s.mcp.status_error = true;
        return;
    }
    let args = split_args(&s.mcp.form_args.text);
    let bot = s.mcp.loaded_bot.clone();
    let scope = if s.mcp.form_global { "global" } else { "wot" };
    let spec = if target.starts_with("http") {
        serde_json::json!({ "url": target, "oauth": s.mcp.form_oauth })
    } else {
        serde_json::json!({ "command": target, "args": args })
    };
    // Editing reuses the daemon's add-or-replace upsert (`set_mcp`
    // keyed by (scope, name)); a scope change first removes the old
    // (scope, name) entry, then sets the new one.
    if let Some((old_scope, old_name)) = &editing {
        if old_scope != scope {
            send_op(
                s,
                serde_json::json!({
                    "type": "remove_mcp",
                    "bot": bot.clone(),
                    "scope": old_scope,
                    "name": old_name,
                }),
            );
        }
    }
    send_op(
        s,
        serde_json::json!({
            "type": "set_mcp",
            "bot": bot,
            "scope": scope,
            "name": name.clone(),
            "spec": spec,
        }),
    );
    reset_form(s);
    s.mcp.editing = None;
    s.mcp.show_form = false;
    s.mcp.status = if editing.is_some() {
        format!("Updated {name}.")
    } else {
        format!("Added {name}.")
    };
    s.mcp.status_error = false;
    refresh(s);
}

fn complete_callback(s: &mut State) {
    let url = s.mcp.callback_url.text.trim().to_string();
    if url.is_empty() {
        s.mcp.status = "Paste the browser redirect address first.".into();
        s.mcp.status_error = true;
        return;
    }
    send_op(
        s,
        serde_json::json!({ "type": "mcp_auth_callback", "url": url }),
    );
    s.mcp.callback_url = TextEdit::new("");
    s.mcp.status = "Sign-in completed — the server should connect shortly.".into();
    s.mcp.status_error = false;
    refresh(s);
}

fn scope_pill(srv: &McpServer) -> El {
    let label = if srv.scope == "global" {
        "Every wot"
    } else {
        "This wot"
    };
    el().key(format!("mcp-scope-pill/{}", srv.name))
        .h(24.0)
        .px(10.0)
        .center()
        .radius(R_CHIP)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .child(
            text(label.to_string())
                .font(body(11.5, 600.0))
                .color(c(TEXT2)),
        )
}

fn status_pill(srv: &McpServer) -> El {
    let (label, fg): (&str, &str) = match srv.status.as_str() {
        "connected" => ("Connected", GREEN_OK),
        "needs_auth" => ("Needs sign-in", AMBER),
        "failed" => ("Failed", RED),
        "off" => ("Off", MUTED),
        other => (other, TEXT2),
    };
    el().key(format!("mcp-status-pill/{}", srv.name))
        .h(24.0)
        .px(10.0)
        .center()
        .radius(R_CHIP)
        .fill(c("#101010"))
        .border(1.0, c(fg))
        .child(text(label.to_string()).font(body(11.5, 600.0)).color(c(fg)))
}

fn field_label(key: &str, label: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .font(body(12.0, 600.0))
        .color(c(TEXT2))
}

/// Visible server indices for the toolbar search: name-prefix hits
/// first (the `@`-popup ranking), then the rest in list order —
/// name substrings plus target, scope-label and status-label
/// substrings, all case-insensitive. An empty query shows all.
fn mcp_visible_indices(servers: &[McpServer], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..servers.len()).collect();
    }
    let qk = mention_key(query);
    let mut prefix: Vec<usize> = Vec::new();
    let mut rest: Vec<usize> = Vec::new();
    for (i, srv) in servers.iter().enumerate() {
        let name_key = mention_key(&srv.name);
        let pretty_key = mention_key(&prettify(&srv.name));
        if name_key.starts_with(&qk) || pretty_key.starts_with(&qk) {
            prefix.push(i);
            continue;
        }
        let scope_text = if srv.scope == "global" {
            "Every wot"
        } else {
            "This wot"
        };
        let status_text = match srv.status.as_str() {
            "connected" => "Connected",
            "needs_auth" => "Needs sign-in",
            "failed" => "Failed",
            "off" => "Off",
            other => other,
        };
        if name_key.contains(&qk)
            || pretty_key.contains(&qk)
            || srv.target.to_lowercase().contains(&q)
            || scope_text.to_lowercase().contains(&q)
            || srv.scope.to_lowercase().contains(&q)
            || status_text.to_lowercase().contains(&q)
            || srv.status.to_lowercase().contains(&q)
        {
            rest.push(i);
        }
    }
    prefix.extend(rest);
    prefix
}

/// Apply search query plus optional status and scope filters.
fn mcp_filtered_indices(
    servers: &[McpServer],
    query: &str,
    status_filter: Option<&str>,
    scope_filter: Option<&str>,
) -> Vec<usize> {
    mcp_visible_indices(servers, query)
        .into_iter()
        .filter(|&i| {
            let srv = &servers[i];
            let status_ok = status_filter.is_none_or(|f| srv.status == f);
            let scope_ok = scope_filter.is_none_or(|f| srv.scope == f);
            status_ok && scope_ok
        })
        .collect()
}

/// Column specs `(width fraction, min width)` shared by the header and
/// every row. Fractional widths keep the wide layout roomy; min widths
/// make the flex-wrap row break onto aligned lines inside the narrow
/// Settings pane instead of collapsing columns to zero width.
const MCP_COL_NAME: (f32, f32) = (0.16, 100.0);
const MCP_COL_SCOPE: (f32, f32) = (0.11, 76.0);
const MCP_COL_STATUS: (f32, f32) = (0.14, 96.0);
const MCP_COL_TOOLS: (f32, f32) = (0.10, 64.0);
const MCP_COL_TARGET: (f32, f32) = (0.17, 100.0);
const MCP_COL_ACTIONS: (f32, f32) = (0.22, 132.0);
const MCP_TABLE_GAP: f32 = 8.0;

fn mcp_cell(spec: (f32, f32)) -> El {
    row()
        .w_frac(spec.0)
        .min_w(spec.1 * theme::layout_factor())
        .center_y()
}

fn th_label(key: &str, label: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .font(body(12.5, 500.0))
        .color(c(TEXT3))
        .shrink()
}

fn table_header() -> El {
    row()
        .key("mcp-table-head")
        .w_full()
        .min_h(38.0)
        .px(14.0)
        .py(6.0)
        .gap(MCP_TABLE_GAP)
        .flex_wrap()
        .center_y()
        .child(mcp_cell(MCP_COL_NAME).child(th_label("mcp-th-name", "Name").truncate()))
        .child(mcp_cell(MCP_COL_SCOPE).child(th_label("mcp-th-scope", "Scope")))
        .child(mcp_cell(MCP_COL_STATUS).child(th_label("mcp-th-status", "Status")))
        .child(mcp_cell(MCP_COL_TOOLS).child(th_label("mcp-th-tools", "Tools")))
        .child(mcp_cell(MCP_COL_TARGET).child(th_label("mcp-th-target", "Target").truncate()))
        .child(
            mcp_cell(MCP_COL_ACTIONS)
                .justify_end()
                .child(th_label("mcp-th-actions", "Actions")),
        )
}

fn server_row(s: &State, srv: &McpServer, idx: usize) -> El {
    let expanded = s.mcp.expanded.contains(&format!("tools/{}", srv.name));
    let armed = s.mcp.armed.contains(&format!("rm/{}", srv.name));
    let delay = idx as f32 * 0.03;
    let count_text = text(format!(
        "{} tool{}",
        srv.tools.len(),
        if srv.tools.len() == 1 { "" } else { "s" }
    ))
    .key(format!("mcp-tools-count/{}", srv.name))
    .font(body(12.0, 400.0))
    .color(c(MUTED))
    .shrink();

    let mut head = row()
        .key(format!("mcp-server-head/{}", srv.name))
        .w_full()
        .min_h(48.0)
        .px(14.0)
        .py(6.0)
        .gap(MCP_TABLE_GAP)
        .flex_wrap()
        .center_y()
        .child(
            mcp_cell(MCP_COL_NAME).child(
                text(srv.name.clone())
                    .key(format!("mcp-server-name/{}", srv.name))
                    .font(body(14.0, 600.0))
                    .color(c(TEXT))
                    .w_full()
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            ),
        )
        .child(mcp_cell(MCP_COL_SCOPE).child(scope_pill(srv)))
        .child(mcp_cell(MCP_COL_STATUS).child(status_pill(srv)));
    let tools_cell = if srv.tools.is_empty() {
        mcp_cell(MCP_COL_TOOLS).child(count_text)
    } else {
        let toggle_name = srv.name.clone();
        let chevron_key = format!("mcp-tools-chevron/{toggle_name}");
        mcp_cell(MCP_COL_TOOLS).child(
            row()
                .key(format!("mcp-tools-toggle/{toggle_name}"))
                .role("button")
                .label(if expanded { "Hide tools" } else { "Show tools" })
                .gap(4.0)
                .center_y()
                .shrink()
                .on_press(move |st: &mut State| {
                    let k = format!("tools/{toggle_name}");
                    if !st.mcp.expanded.remove(&k) {
                        st.mcp.expanded.insert(k);
                    }
                })
                .child(count_text)
                .child(centre_chevron(&chevron_key, expanded)),
        )
    };
    head = head.child(tools_cell);
    head = head.child(
        mcp_cell(MCP_COL_TARGET).child(
            text(srv.target.clone())
                .key(format!("mcp-server-target/{}", srv.name))
                .font(body(12.0, 400.0).mono())
                .color(c(TEXT3))
                .w_full()
                .shrink()
                .min_w(0.0)
                .wrap_anywhere(),
        ),
    );

    let mut actions = row()
        .key(format!("mcp-actions/{}", srv.name))
        .w_frac(MCP_COL_ACTIONS.0)
        .min_w(MCP_COL_ACTIONS.1 * theme::layout_factor())
        .flex_wrap()
        .justify_end()
        .gap(6.0)
        .center_y();

    // Edit loads the server into the add form below; saving reuses
    // the daemon's `set_mcp` upsert (remove + set on a scope change).
    {
        let edit_name = srv.name.clone();
        let edit_scope = srv.scope.clone();
        let edit_target = srv.target.clone();
        let edit_oauth = srv.oauth;
        let is_editing = s.mcp.editing.as_ref() == Some(&(edit_scope.clone(), edit_name.clone()));
        let (fill, border_c, fg, hover) = if is_editing {
            (c("#f5f5f5"), c("#f5f5f5"), c("#111111"), c("#ffffff"))
        } else {
            (c("#1a1a1a"), c(BORDER3), c(TEXT), c("#2a2a2a"))
        };
        actions = actions.child(
            el().key(format!("mcp-edit/{edit_name}"))
                .role("button")
                .label("Edit")
                .h(30.0)
                .px(11.0)
                .center()
                .radius(R_CONTROL)
                .fill(fill)
                .border(1.0, border_c)
                .hover_fill(hover)
                .press_scale(0.96)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .motion(motion::SNAP)
                .on_press(move |st: &mut State| {
                    start_edit(st, &edit_name, &edit_scope, &edit_target, edit_oauth);
                })
                .child(text("Edit".to_string()).font(body(13.0, 600.0)).color(fg))
                .transition(enter_snap())
                .enter_in_instant(),
        );
    }

    let turn_on = srv.status == "off";
    let toggle_name = srv.name.clone();
    let toggle_scope = srv.scope.clone();
    actions = actions.child(
        mini_pill(
            &format!("mcp-toggle/{toggle_name}"),
            if turn_on { "Enable" } else { "Disable" },
            false,
            move |st: &mut State| {
                let bot = st.mcp.loaded_bot.clone();
                send_op(
                    st,
                    serde_json::json!({
                        "type": "set_mcp_enabled",
                        "bot": bot,
                        "scope": toggle_scope.clone(),
                        "name": toggle_name.clone(),
                        "enabled": turn_on,
                    }),
                );
                st.mcp.status = format!(
                    "{} {}.",
                    toggle_name,
                    if turn_on { "enabled" } else { "disabled" }
                );
                st.mcp.status_error = false;
                refresh(st);
            },
        )
        .transition(enter_snap())
        .enter_in_instant(),
    );

    if srv.status == "needs_auth" || srv.oauth {
        let sign_name = srv.name.clone();
        actions = actions.child(
            mini_pill(
                &format!("mcp-signin/{sign_name}"),
                "Sign in",
                true,
                move |st: &mut State| {
                    let bot = st.mcp.loaded_bot.clone();
                    st.mcp.auth_name = sign_name.clone();
                    send_op(
                        st,
                        serde_json::json!({
                            "type": "mcp_auth",
                            "bot": bot,
                            "name": sign_name.clone(),
                        }),
                    );
                    st.mcp.status = "Opening the sign-in page…".into();
                    st.mcp.status_error = false;
                },
            )
            .transition(enter_snap())
            .enter_in_instant(),
        );
    }

    if srv.oauth {
        let out_name = srv.name.clone();
        actions = actions.child(
            mini_pill(
                &format!("mcp-signout/{out_name}"),
                "Sign out",
                false,
                move |st: &mut State| {
                    let bot = st.mcp.loaded_bot.clone();
                    send_op(
                        st,
                        serde_json::json!({
                            "type": "mcp_sign_out",
                            "bot": bot,
                            "name": out_name.clone(),
                        }),
                    );
                    if st.mcp.auth_name == out_name {
                        st.mcp.auth_url.clear();
                        st.mcp.auth_name.clear();
                    }
                    st.mcp.status = format!("Signed out of {out_name}.");
                    st.mcp.status_error = false;
                    refresh(st);
                },
            )
            .transition(enter_snap())
            .enter_in_instant(),
        );
    }

    if armed {
        let confirm_name = srv.name.clone();
        let confirm_scope = srv.scope.clone();
        actions = actions.child(
            mini_pill(
                &format!("mcp-remove-confirm/{confirm_name}"),
                "Confirm remove",
                true,
                move |st: &mut State| {
                    let bot = st.mcp.loaded_bot.clone();
                    send_op(
                        st,
                        serde_json::json!({
                            "type": "remove_mcp",
                            "bot": bot,
                            "scope": confirm_scope.clone(),
                            "name": confirm_name.clone(),
                        }),
                    );
                    st.mcp.armed.remove(&format!("rm/{confirm_name}"));
                    st.mcp.status = format!("Removed {confirm_name}.");
                    st.mcp.status_error = false;
                    refresh(st);
                },
            )
            .transition(enter_snap())
            .enter_in_instant(),
        );
        let cancel_name = srv.name.clone();
        actions = actions.child(
            mini_pill(
                &format!("mcp-remove-cancel/{cancel_name}"),
                "Cancel",
                false,
                move |st: &mut State| {
                    st.mcp.armed.remove(&format!("rm/{cancel_name}"));
                },
            )
            .transition(enter_snap())
            .enter_in_instant(),
        );
    } else {
        let arm_name = srv.name.clone();
        actions = actions.child(
            mini_pill(
                &format!("mcp-remove/{arm_name}"),
                "Remove",
                false,
                move |st: &mut State| {
                    st.mcp.armed.insert(format!("rm/{arm_name}"));
                },
            )
            .transition(enter_snap())
            .enter_in_instant(),
        );
    }
    head = head.child(actions);

    let mut row_col = col()
        .key(format!("mcp-server/{}", srv.name))
        .w_full()
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(delay)
        .child(head);

    if expanded && (!srv.detail.is_empty() || !srv.tools.is_empty()) {
        let mut detail = col()
            .key(format!("mcp-server-detail-wrap/{}", srv.name))
            .w_full()
            .px(12.0)
            .pb(12.0)
            .gap(8.0)
            .transition(enter_snap())
            .enter_in_instant()
            .child(hairline_el(
                &format!("mcp-server-detail-hairline/{}", srv.name),
                BORDER,
            ));
        if !srv.detail.is_empty() {
            detail = detail.child(wrap_text(
                &format!("mcp-server-detail/{}", srv.name),
                &srv.detail,
                c(TEXT2),
                body(12.5, 400.0),
                None,
            ));
        }
        if !srv.tools.is_empty() {
            let mut tools = row()
                .key(format!("mcp-tools/{}", srv.name))
                .w_full()
                .flex_wrap()
                .gap(6.0);
            for tool in &srv.tools {
                tools = tools.child(
                    el().key(format!("mcp-tool/{}/{}", srv.name, tool))
                        .h(24.0)
                        .px(9.0)
                        .center()
                        .radius(R_CHIP)
                        .fill(c("#101010"))
                        .border(1.0, c(BORDER2))
                        .child(
                            text(tool.clone())
                                .font(body(11.5, 400.0).mono())
                                .color(c(TEXT2)),
                        ),
                );
            }
            detail = detail.child(tools);
        }
        row_col = row_col.child(detail);
    }

    if !s.mcp.auth_url.is_empty() && s.mcp.auth_name == srv.name {
        let auth_name = srv.name.clone();
        let copy_url = s.mcp.auth_url.clone();
        let copy_btn = el()
            .key(format!("mcp-auth-copy/{auth_name}"))
            .role("button")
            .label("Copy sign-in link")
            .h(30.0)
            .px(11.0)
            .center()
            .radius(R_CONTROL)
            .fill(c("#1a1a1a"))
            .border(1.0, c(BORDER2))
            .hover_fill(c("#2a2a2a"))
            .press_scale(0.96)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .motion(motion::SNAP)
            .on_press(move |_st: &mut State, tx: &mut Tx| {
                tx.copy(copy_url.clone());
            })
            .child(
                text("Copy".to_string())
                    .font(body(12.0, 600.0))
                    .color(c(TEXT)),
            );
        row_col = row_col.child(
            col()
                .key(format!("mcp-auth-wrap/{auth_name}"))
                .w_full()
                .px(12.0)
                .pb(12.0)
                .child(
                    col()
                        .key(format!("mcp-auth/{auth_name}"))
                        .w_full()
                        .radius(R_CARD)
                        .fill(c("#101010"))
                        .border(1.0, c(BORDER2))
                        .px(12.0)
                        .py(10.0)
                        .gap(8.0)
                        .transition(enter_snap())
                        .enter_in_instant()
                        .child(
                            text(s.mcp.auth_url.clone())
                                .key(format!("mcp-auth-url/{auth_name}"))
                                .font(body(12.0, 400.0).mono())
                                .color(c(TEXT2))
                                .w_full()
                                .truncate(),
                        )
                        .child(
                            row()
                                .key(format!("mcp-auth-row/{auth_name}"))
                                .w_full()
                                .gap(8.0)
                                .center_y()
                                .child(
                                    text(
                                        "Finish signing in in your browser; the server connects by itself."
                                            .to_string(),
                                    )
                                    .key(format!("mcp-auth-hint/{auth_name}"))
                                    .font(body(12.0, 400.0))
                                    .color(c(MUTED))
                                    .grow(1.0)
                                    .shrink()
                                    .min_w(0.0),
                                )
                                .child(copy_btn),
                        ),
                ),
        );
    }

    row_col
}

pub fn modal_view(s: &State) -> El {
    let editing_name = s.mcp.editing.as_ref().map(|(_, n)| n.clone());
    let name_field = text_input(&s.mcp.form_name, body(13.5, 400.0))
        .key("mcp-form-name")
        .label("Server name")
        .placeholder("Name (e.g. filesystem)", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .h(40.0)
        .px(12.0)
        .radius(R_CONTROL)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.mcp.form_name)
        .on_input_change(|st, _tx| clear_form_status(st));
    let target_field = text_input(&s.mcp.form_target, body(13.5, 400.0))
        .key("mcp-form-target")
        .label("Server target")
        .placeholder(
            "Local command (e.g. npx -y @modelcontextprotocol/server-filesystem) or https:// URL",
            c(TEXT3),
        )
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .h(40.0)
        .px(12.0)
        .radius(R_CONTROL)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.mcp.form_target)
        .on_input_change(|st, _tx| clear_form_status(st));
    let args_field = text_input(&s.mcp.form_args, body(13.5, 400.0))
        .key("mcp-form-args")
        .label("Server args")
        .placeholder("Args, space-separated (local only)", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .h(40.0)
        .px(12.0)
        .radius(R_CONTROL)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.mcp.form_args)
        .on_input_change(|st, _tx| clear_form_status(st));

    let oauth_label = if s.mcp.form_oauth {
        "OAuth: on"
    } else {
        "OAuth: off"
    };
    let options = row()
        .key("mcp-form-options")
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y()
        .child(mini_pill(
            "mcp-form-scope-wot",
            "This wot",
            !s.mcp.form_global,
            |st: &mut State| {
                st.mcp.form_global = false;
                clear_form_status(st);
            },
        ))
        .child(mini_pill(
            "mcp-form-scope-global",
            "Every wot",
            s.mcp.form_global,
            |st: &mut State| {
                st.mcp.form_global = true;
                clear_form_status(st);
            },
        ))
        .child(mini_pill(
            "mcp-form-oauth",
            oauth_label,
            s.mcp.form_oauth,
            |st: &mut State| {
                st.mcp.form_oauth = !st.mcp.form_oauth;
                clear_form_status(st);
            },
        ));

    // While editing, the name is the server's fixed identity — shown
    // as fixed text in a field-shaped box, never an editable field.
    let name_el = match &editing_name {
        Some(edit_name) => el()
            .key("mcp-form-name")
            .h(40.0)
            .px(12.0)
            .center_y()
            .radius(R_CONTROL)
            .fill(c("#101010"))
            .border(1.0, c(BORDER2))
            .child(
                text(edit_name.clone())
                    .font(body(13.5, 400.0))
                    .color(c(TEXT))
                    .shrink(),
            ),
        None => name_field,
    };
    let title_text = match &editing_name {
        Some(edit_name) => format!("Edit {edit_name}"),
        None => "Add a server".to_string(),
    };
    let submit_label = if editing_name.is_some() {
        "Save server"
    } else {
        "Add server"
    };
    let cancel_key = if editing_name.is_some() {
        "mcp-edit-cancel"
    } else {
        "mcp-form-cancel"
    };
    let cancel_btn = pill_button(
        cancel_key.into(),
        "Cancel".into(),
        false,
        |st: &mut State| close_form(st),
    );
    let add_row = row()
        .key("mcp-add-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(pill_button(
            "mcp-add-btn".into(),
            submit_label.into(),
            true,
            |st: &mut State| add_server(st),
        ));

    let mut card = col()
        .key("mcp-add")
        .w(560.0)
        .max_w(560.0)
        .radius(R_MODAL)
        .fill(c("#171717"))
        .border(1.0, c(BORDER2))
        .px(22.0)
        .py(20.0)
        .gap(8.0)
        .shadow(12.0, 40.0, c("#00000088"))
        .motion(motion::MORPH)
        .transition(enter_card())
        .enter_in_instant()
        .modal(true, close_form)
        .child(
            row()
                .key("mcp-add-head")
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(title_text)
                        .key("mcp-add-title")
                        .font(body(15.0, 600.0))
                        .color(c(TEXT))
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(cancel_btn)
                .child(
                    el().key("mcp-form-close")
                        .role("button")
                        .label("Close server form".to_string())
                        .size(30.0, 30.0)
                        .center()
                        .radius(R_CONTROL)
                        .fill(c("#1a1a1a"))
                        .border(1.0, c(BORDER3))
                        .hover_fill(c("#2a2a2a"))
                        .press_scale(0.96)
                        .token_press_motion(motion::INSTANT, motion::SNAP)
                        .motion(motion::SNAP)
                        .on_press(|st: &mut State| close_form(st))
                        .shrink()
                        .child(icons::icon(
                            "mcp-form-close-icon",
                            icons::Icon::X,
                            14.0,
                            c(TEXT2),
                        )),
                ),
        )
        .child(field_label("mcp-form-name-label", "Name"))
        .child(name_el)
        .child(field_label("mcp-form-target-label", "Target"))
        .child(target_field)
        .child(field_label("mcp-form-args-label", "Args"))
        .child(args_field)
        .child(options)
        .child(add_row);
    if s.mcp.status_error && !s.mcp.status.is_empty() {
        card = card.child(
            text(s.mcp.status.clone())
                .key("mcp-form-status")
                .font(body(12.5, 500.0))
                .color(c(RED))
                .w_full(),
        );
    }
    card.child(
        text(
            "Credentials go in the vault as {{secret:NAME}} — literal keys are refused."
                .to_string(),
        )
        .key("mcp-add-note")
        .font(body(12.0, 400.0))
        .color(c(MUTED))
        .w_full(),
    )
}

fn callback_card(s: &State) -> El {
    let field = text_input(&s.mcp.callback_url, body(13.5, 400.0))
        .key("mcp-callback-field")
        .label("Browser redirect address")
        .placeholder("Paste the browser redirect address", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .h(40.0)
        .px(12.0)
        .radius(R_CONTROL)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.mcp.callback_url);

    col()
        .key("mcp-callback")
        .w_full()
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(18.0)
        .py(14.0)
        .gap(10.0)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(0.16)
        .child(
            text("Finish sign-in by pasting the redirect".to_string())
                .key("mcp-callback-title")
                .font(body(15.0, 600.0))
                .color(c(TEXT)),
        )
        .child(
            row()
                .key("mcp-callback-row")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(field)
                .child(pill_button(
                    "mcp-callback-btn".into(),
                    "Complete sign-in".into(),
                    true,
                    |st: &mut State| complete_callback(st),
                )),
        )
        .child(
            text(
                "If the browser did not return to wotd, paste the full address it landed on."
                    .to_string(),
            )
            .key("mcp-callback-hint")
            .font(body(12.0, 400.0))
            .color(c(MUTED))
            .w_full(),
        )
}

pub fn view(s: &State) -> El {
    let mut root = col()
        .key("mcp-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(14.0);

    let mut chips = row()
        .key("mcp-bots")
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y()
        .transition(enter_snap())
        .enter_in_instant();
    for (i, bot) in s.bots.iter().enumerate() {
        let bot_id = bot.id.clone();
        let active = s.mcp.loaded_bot == bot.id;
        chips = chips.child(
            mini_pill(
                &format!("mcp-bot/{}", bot.id),
                &bot.label(),
                active,
                move |st: &mut State| {
                    st.mcp.loaded_bot = bot_id.clone();
                    st.mcp.auth_url.clear();
                    st.mcp.auth_name.clear();
                    st.mcp.query.clear();
                    st.mcp.query.focused = false;
                    st.mcp.editing = None;
                    refresh(st);
                },
            )
            .transition(enter_snap())
            .enter_in_instant()
            .enter_delay(i.min(8) as f32 * 0.03),
        );
    }
    root = root.child(chips);

    let (search_bw, search_bc) = if s.mcp.query.focused {
        (1.5, TEXT)
    } else {
        (1.0, BORDER2)
    };
    let search_field = text_input(&s.mcp.query, body(13.0, 400.0))
        .key("mcp-search")
        .label("Search servers")
        .placeholder("Search servers\u{2026}", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(160.0)
        .h(36.0)
        .px(14.0)
        .radius(R_CONTROL)
        .fill(c(SURFACE2))
        .border(search_bw, c(search_bc))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.mcp.query);
    let toolbar = row()
        .key("mcp-toolbar")
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y()
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(0.03)
        .child(search_field)
        .child(pill_button(
            "mcp-refresh".into(),
            "Refresh".into(),
            false,
            |st: &mut State| {
                let bot = st.mcp.loaded_bot.clone();
                send_op(
                    st,
                    serde_json::json!({ "type": "refresh_mcp", "bot": bot, "force": false }),
                );
                st.mcp.status = "Refreshing servers…".into();
                st.mcp.status_error = false;
            },
        ))
        .child(pill_button(
            "mcp-restart".into(),
            "Restart".into(),
            false,
            |st: &mut State| {
                let bot = st.mcp.loaded_bot.clone();
                send_op(
                    st,
                    serde_json::json!({ "type": "refresh_mcp", "bot": bot, "force": true }),
                );
                st.mcp.status = "Restarting servers…".into();
                st.mcp.status_error = false;
            },
        ))
        .child(pill_button(
            "mcp-open-add".into(),
            if s.mcp.show_form && s.mcp.editing.is_none() {
                "Close"
            } else {
                "+ Add server"
            }
            .into(),
            !(s.mcp.show_form && s.mcp.editing.is_none()),
            |st: &mut State| {
                if st.mcp.show_form && st.mcp.editing.is_none() {
                    close_form(st);
                } else {
                    st.mcp.editing = None;
                    reset_form(st);
                    clear_form_status(st);
                    st.mcp.show_form = true;
                }
            },
        ));
    root = root.child(toolbar);

    let mut filters = row()
        .key("mcp-filters")
        .w_full()
        .flex_wrap()
        .gap(6.0)
        .center_y()
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(0.035)
        .child(mini_pill(
            "mcp-filter-all",
            "All",
            s.mcp.filter_status.is_none() && s.mcp.filter_scope.is_none(),
            |st: &mut State| {
                st.mcp.filter_status = None;
                st.mcp.filter_scope = None;
            },
        ));
    for (status_val, label) in [
        ("connected", "Connected"),
        ("needs_auth", "Needs sign-in"),
        ("off", "Off"),
        ("failed", "Failed"),
    ] {
        let active = s.mcp.filter_status.as_deref() == Some(status_val);
        let val = status_val.to_string();
        filters = filters.child(mini_pill(
            &format!("mcp-filter-status-{status_val}"),
            label,
            active,
            move |st: &mut State| {
                if st.mcp.filter_status.as_deref() == Some(val.as_str()) {
                    st.mcp.filter_status = None;
                } else {
                    st.mcp.filter_status = Some(val.clone());
                }
            },
        ));
    }
    filters = filters.child(
        el().key("mcp-filter-sep")
            .w(1.0)
            .h(16.0)
            .mx(4.0)
            .fill(c(BORDER2)),
    );
    for (scope_val, label) in [("wot", "This wot"), ("global", "Every wot")] {
        let active = s.mcp.filter_scope.as_deref() == Some(scope_val);
        let val = scope_val.to_string();
        filters = filters.child(mini_pill(
            &format!("mcp-filter-scope-{scope_val}"),
            label,
            active,
            move |st: &mut State| {
                if st.mcp.filter_scope.as_deref() == Some(val.as_str()) {
                    st.mcp.filter_scope = None;
                } else {
                    st.mcp.filter_scope = Some(val.clone());
                }
            },
        ));
    }
    root = root.child(filters);

    if !s.mcp.status.is_empty() {
        root = root.child(
            text(s.mcp.status.clone())
                .key("mcp-status")
                .font(body(12.5, 400.0))
                .color(if s.mcp.status_error { c(RED) } else { c(MUTED) })
                .w_full()
                .transition(enter_snap())
                .enter_in_instant(),
        );
    }

    // One grouped table: header, hairline-separated rows, and the
    // empty / no-match states as rows inside the same card.
    let visible = mcp_filtered_indices(
        &s.mcp.servers,
        &s.mcp.query.text,
        s.mcp.filter_status.as_deref(),
        s.mcp.filter_scope.as_deref(),
    );
    let mut table = col()
        .key("mcp-table")
        .w_full()
        .radius(R_CARD)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(0.04)
        .child(table_header());
    if s.mcp.servers.is_empty() {
        table = table
            .child(hairline_el("mcp-table-div-empty", BORDER))
            .child(
                col().key("mcp-empty").w_full().px(14.0).py(16.0).child(
                    text(
                        "No MCP servers yet. Click + Add server above to connect one.".to_string(),
                    )
                    .key("mcp-empty-text")
                    .font(body(13.0, 400.0))
                    .color(c(MUTED)),
                ),
            );
    } else if visible.is_empty() {
        let msg = if s.mcp.query.text.trim().is_empty() {
            "No servers match the active filters.".to_string()
        } else {
            format!("No servers match \"{}\".", s.mcp.query.text)
        };
        table = table
            .child(hairline_el("mcp-table-div-nomatch", BORDER))
            .child(
                row()
                    .key("mcp-no-match-row")
                    .w_full()
                    .px(14.0)
                    .py(12.0)
                    .gap(10.0)
                    .center_y()
                    .child(
                        text(msg)
                            .key("mcp-no-match")
                            .font(body(13.0, 400.0))
                            .color(c(TEXT3))
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(mini_pill(
                        "mcp-clear-filters",
                        "Clear filters",
                        false,
                        |st: &mut State| {
                            st.mcp.query.clear();
                            st.mcp.filter_status = None;
                            st.mcp.filter_scope = None;
                        },
                    )),
            );
    } else {
        for (pos, &si) in visible.iter().enumerate() {
            if pos > 0 {
                table = table.child(hairline_el(&format!("mcp-table-div-{pos}"), BORDER));
            } else {
                table = table.child(hairline_el("mcp-table-div-head", BORDER));
            }
            table = table.child(server_row(s, &s.mcp.servers[si], pos));
        }
    }
    root = root.child(table);

    let show_callback = !s.mcp.auth_url.is_empty()
        || !s.mcp.auth_name.is_empty()
        || !s.mcp.callback_url.text.is_empty()
        || s.mcp.servers.iter().any(|srv| srv.status == "needs_auth");
    if show_callback {
        root = root.child(callback_card(s));
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_mcp_parses_servers_and_auth() {
        let mut s = crate::demo_state();
        let msg = serde_json::json!({
            "type": "mcp",
            "req_id": "r1",
            "servers": [
                {
                    "name": "filesystem",
                    "scope": "global",
                    "target": "npx -y @modelcontextprotocol/server-filesystem /tmp",
                    "status": "connected",
                    "detail": "",
                    "tools": ["read_file", "write_file"],
                    "oauth": false
                },
                {
                    "name": "github",
                    "scope": "wot",
                    "target": "https://api.githubcopilot.com/mcp/",
                    "status": "needs_auth",
                    "detail": "Sign-in required",
                    "tools": [],
                    "oauth": true
                }
            ]
        });
        assert!(handle_mcp(&mut s, &msg));
        assert_eq!(s.mcp.servers.len(), 2);
        assert_eq!(s.mcp.servers[0].status, "connected");
        assert_eq!(s.mcp.servers[0].scope, "global");
        assert_eq!(s.mcp.servers[1].status, "needs_auth");
        assert!(s.mcp.servers[1].oauth);

        let auth = serde_json::json!({
            "type": "mcp_auth",
            "req_id": "r2",
            "url": "https://example.com/signin"
        });
        assert!(handle_mcp(&mut s, &auth));
        assert_eq!(s.mcp.auth_url, "https://example.com/signin");
        assert!(!s.mcp.status.is_empty());
        assert!(!handle_mcp(
            &mut s,
            &serde_json::json!({ "type": "ack", "req_id": "r3" })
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

    fn mcp_runtime_at(s: State, w: f32, h: f32) -> rune::Runtime<State> {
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

    fn mcp_runtime(s: State) -> rune::Runtime<State> {
        mcp_runtime_at(s, 1280.0, 800.0)
    }

    fn mcp_state() -> State {
        let mut s = crate::demo_state();
        s.settings_open = true;
        s.last_settings_open = true;
        crate::settings_page::open_at(&mut s, crate::settings_page::RailDest::Mcp);
        let bot = s.display_bot();
        s.last_display_bot = bot.clone();
        s.last_settings_rail = Some(crate::settings_page::RailDest::Mcp);
        s.mcp.loaded_bot = bot;
        seed_demo(&mut s);
        s
    }

    #[test]
    fn mcp_filter_ranks_name_prefix_then_substrings() {
        let s = mcp_state();
        let sv = &s.mcp.servers;
        assert_eq!(mcp_visible_indices(sv, ""), vec![0, 1, 2]);
        assert_eq!(mcp_visible_indices(sv, "git"), vec![1]);
        assert_eq!(mcp_visible_indices(sv, "FILE"), vec![0]);
        // Target substring.
        assert_eq!(mcp_visible_indices(sv, "server-filesystem"), vec![0]);
        // Scope label and status label text.
        assert_eq!(mcp_visible_indices(sv, "every"), vec![0]);
        assert_eq!(mcp_visible_indices(sv, "needs sign-in"), vec![1]);
        assert_eq!(mcp_visible_indices(sv, "zzz"), Vec::<usize>::new());
        // Prefix hits rank ahead of substring hits, order kept within.
        let custom = vec![
            McpServer {
                name: "xfile".into(),
                ..sv[0].clone()
            },
            McpServer {
                name: "filex".into(),
                ..sv[1].clone()
            },
        ];
        assert_eq!(mcp_visible_indices(&custom, "file"), vec![1, 0]);
    }

    #[test]
    fn mcp_table_search_and_edit_prefill() {
        let mut r = mcp_runtime(mcp_state());
        for key in [
            "mcp-table",
            "mcp-th-name",
            "mcp-th-scope",
            "mcp-th-status",
            "mcp-th-tools",
            "mcp-th-target",
            "mcp-th-actions",
            "mcp-search",
            "mcp-server-name/filesystem",
            "mcp-server-name/github",
            "mcp-server-target/github",
            "mcp-scope-pill/filesystem",
            "mcp-status-pill/filesystem",
            "mcp-tools-count/filesystem",
            "mcp-tools-toggle/filesystem",
            "mcp-edit/github",
            "mcp-toggle/filesystem",
            "mcp-signin/github",
            "mcp-signout/github",
            "mcp-remove/legacy-weather",
        ] {
            assert!(r.find(key).is_some(), "present: {key}");
        }

        // Edit press loads the server into the form (target split
        // back into command + args for local servers).
        press_key(&mut r, "mcp-edit/filesystem");
        assert_eq!(
            r.state.mcp.editing,
            Some(("global".to_string(), "filesystem".to_string()))
        );
        assert_eq!(r.state.mcp.form_name.text, "filesystem");
        assert_eq!(r.state.mcp.form_target.text, "npx");
        assert_eq!(
            r.state.mcp.form_args.text,
            "-y @modelcontextprotocol/server-filesystem /tmp"
        );
        assert!(r.state.mcp.form_global);
        assert!(!r.state.mcp.form_oauth);
        assert!(r.state.mcp.status.starts_with("Editing filesystem"));
        assert!(
            r.find("mcp-edit-cancel").is_some(),
            "cancel shown while editing"
        );

        // Cancel clears the edit state and the form, sends nothing.
        press_key(&mut r, "mcp-edit-cancel");
        assert_eq!(r.state.mcp.editing, None);
        assert!(r.state.mcp.form_name.text.is_empty());
        assert!(r.state.mcp.form_target.text.is_empty());

        // The tools chevron expands the tool chips.
        press_key(&mut r, "mcp-tools-toggle/filesystem");
        assert!(r.state.mcp.expanded.contains("tools/filesystem"));
        assert!(r.find("mcp-tool/filesystem/read_file").is_some());

        // Live search narrows the rows; a miss shows the no-match row.
        press_key(&mut r, "mcp-search");
        r.update(|s, _tx| {
            s.mcp.query.focused = true;
        });
        r.frame(1.0 / 60.0);
        type_text(&mut r, "git");
        assert_eq!(r.state.mcp.query.text, "git");
        assert!(
            r.find("mcp-server-name/github").is_some(),
            "matching row stays"
        );
        assert!(
            r.find("mcp-server-name/filesystem").is_none(),
            "filtered out"
        );
        r.update(|s, _tx| {
            s.mcp.query.replace_text("zzz");
        });
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        assert!(r.find("mcp-no-match").is_some(), "no-match row shown");
        assert!(r.find("mcp-table-head").is_some(), "header stays");
        assert!(r.find("mcp-clear-filters").is_some(), "clear filters shown");

        // Clear filters resets query and brings all rows back.
        press_key(&mut r, "mcp-clear-filters");
        assert!(r.state.mcp.query.text.is_empty());
        assert!(r.find("mcp-server-name/filesystem").is_some());

        // Filter pills narrow by status and scope.
        press_key(&mut r, "mcp-filter-status-needs_auth");
        assert!(r.find("mcp-server-name/github").is_some());
        assert!(r.find("mcp-server-name/filesystem").is_none());
        press_key(&mut r, "mcp-filter-all");
        assert!(r.find("mcp-server-name/filesystem").is_some());
        press_key(&mut r, "mcp-filter-scope-global");
        assert!(r.find("mcp-server-name/filesystem").is_some());
        assert!(r.find("mcp-server-name/github").is_none());
        press_key(&mut r, "mcp-filter-all");

        // Add server button toggles the form drawer.
        assert!(r.find("mcp-add").is_none(), "add form hidden by default");
        press_key(&mut r, "mcp-open-add");
        assert!(r.find("mcp-add").is_some(), "add form opens");
        press_key(&mut r, "mcp-form-cancel");
        assert!(r.find("mcp-add").is_none(), "cancel closes add form");
    }

    /// Capture the ops `add_server` sends through a socket pair, in
    /// order, as parsed JSON lines.
    #[cfg(unix)]
    fn captured_ops(s: &mut State) -> std::os::unix::net::UnixStream {
        use std::os::unix::net::UnixStream;
        let (reader, writer) = UnixStream::pair().unwrap();
        reader
            .set_read_timeout(Some(std::time::Duration::from_millis(200)))
            .unwrap();
        *s.writer.lock().unwrap() = Some(writer);
        reader
    }

    #[cfg(unix)]
    fn drain_ops(reader: &mut std::os::unix::net::UnixStream) -> Vec<Value> {
        use std::io::Read;
        let mut text = String::new();
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => text.push_str(std::str::from_utf8(&buf[..n]).unwrap()),
                Err(_) => break,
            }
        }
        text.lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect()
    }

    fn op_types(ops: &[Value]) -> Vec<String> {
        ops.iter()
            .filter_map(|o| o["op"]["type"].as_str().map(|t| t.to_string()))
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn mcp_edit_submit_replaces_and_scope_change_removes_first() {
        // Same-scope edit of an http server: one set_mcp replace.
        let mut s = mcp_state();
        let mut reader = captured_ops(&mut s);
        start_edit(
            &mut s,
            "github",
            "wot",
            "https://api.githubcopilot.com/mcp/",
            true,
        );
        s.mcp.form_target = TextEdit::new("https://example.com/mcp/");
        add_server(&mut s);
        let ops = drain_ops(&mut reader);
        assert_eq!(op_types(&ops), vec!["set_mcp", "list_mcp"], "ops: {ops:?}");
        let set = &ops[0]["op"];
        assert_eq!(set["scope"], "wot");
        assert_eq!(set["name"], "github");
        assert_eq!(set["spec"]["url"], "https://example.com/mcp/");
        assert_eq!(set["spec"]["oauth"], true);
        assert_eq!(s.mcp.editing, None);
        assert!(s.mcp.form_name.text.is_empty());
        assert_eq!(s.mcp.status, "Updated github.");

        // Scope-change edit: remove the old (scope, name) first.
        let mut s = mcp_state();
        let mut reader = captured_ops(&mut s);
        start_edit(
            &mut s,
            "filesystem",
            "global",
            "npx -y @modelcontextprotocol/server-filesystem /tmp",
            false,
        );
        s.mcp.form_global = false;
        add_server(&mut s);
        let ops = drain_ops(&mut reader);
        assert_eq!(
            op_types(&ops),
            vec!["remove_mcp", "set_mcp", "list_mcp"],
            "ops: {ops:?}"
        );
        assert_eq!(ops[0]["op"]["scope"], "global");
        assert_eq!(ops[0]["op"]["name"], "filesystem");
        assert_eq!(ops[1]["op"]["scope"], "wot");
        assert_eq!(ops[1]["op"]["spec"]["command"], "npx");
        assert_eq!(ops[1]["op"]["spec"]["args"][0], "-y");
        assert_eq!(s.mcp.editing, None);
        assert_eq!(s.mcp.status, "Updated filesystem.");

        // Plain add (no editing) is unchanged.
        let mut s = mcp_state();
        let mut reader = captured_ops(&mut s);
        s.mcp.form_name = TextEdit::new("time");
        s.mcp.form_target = TextEdit::new("https://example.com/time");
        add_server(&mut s);
        let ops = drain_ops(&mut reader);
        assert_eq!(op_types(&ops), vec!["set_mcp", "list_mcp"], "ops: {ops:?}");
        assert_eq!(s.mcp.status, "Added time.");
    }

    #[test]
    fn mcp_validation_error_shows_in_modal_and_clears_on_edit() {
        let mut r = mcp_runtime(mcp_state());
        press_key(&mut r, "mcp-open-add");
        assert!(r.find("mcp-add").is_some(), "add modal opens");
        press_key(&mut r, "mcp-add-btn");
        assert!(
            r.find("mcp-add").is_some(),
            "empty submit keeps the modal mounted"
        );
        assert!(
            r.find("mcp-form-status").is_some(),
            "validation error renders inside the modal"
        );
        assert!(r.state.mcp.status_error);
        assert!(r.state.mcp.status.contains("Give the server a name"));
        let status_text = r
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("mcp-form-status") && !e.exiting)
            .and_then(|e| e.text)
            .unwrap_or_default();
        assert!(
            status_text.contains("Give the server a name"),
            "modal status text: {status_text:?}"
        );
        // Editing the name clears the error line.
        press_key(&mut r, "mcp-form-name");
        r.update(|s, _| s.mcp.form_name.focused = true);
        r.frame(1.0 / 60.0);
        type_text(&mut r, "time");
        assert_eq!(r.state.mcp.form_name.text, "time");
        assert!(!r.state.mcp.status_error);
        assert!(r.state.mcp.status.is_empty());
        assert!(
            r.find("mcp-form-status").is_none(),
            "error line gone after editing"
        );
        // Submitting with the target still empty errors again; toggling an
        // option clears it too.
        press_key(&mut r, "mcp-add-btn");
        assert!(r.find("mcp-form-status").is_some());
        press_key(&mut r, "mcp-form-scope-global");
        assert!(r.state.mcp.form_global);
        assert!(!r.state.mcp.status_error);
        assert!(r.find("mcp-form-status").is_none());
    }

    #[test]
    fn mcp_form_resets_scope_and_oauth_after_success() {
        let mut r = mcp_runtime(mcp_state());
        press_key(&mut r, "mcp-open-add");
        press_key(&mut r, "mcp-form-scope-global");
        press_key(&mut r, "mcp-form-oauth");
        assert!(r.state.mcp.form_global && r.state.mcp.form_oauth);
        r.update(|s, _| {
            s.mcp.form_name = TextEdit::new("time");
            s.mcp.form_target = TextEdit::new("https://example.com/time");
        });
        r.frame(1.0 / 60.0);
        press_key(&mut r, "mcp-add-btn");
        assert!(!r.state.mcp.show_form, "success closes the modal");
        assert_eq!(r.state.mcp.status, "Added time.");
        assert!(!r.state.mcp.form_global, "scope reset after success");
        assert!(!r.state.mcp.form_oauth, "OAuth reset after success");
        press_key(&mut r, "mcp-open-add");
        assert!(
            !r.state.mcp.form_global && !r.state.mcp.form_oauth,
            "reopened add form starts on This wot / OAuth off"
        );
    }

    #[test]
    fn mcp_args_quote_aware_split_and_join_round_trip() {
        let args = split_args(r#"--path "/tmp/my dir" --name 'a b' plain"#);
        assert_eq!(
            args,
            vec![
                "--path".to_string(),
                "/tmp/my dir".to_string(),
                "--name".to_string(),
                "a b".to_string(),
                "plain".to_string()
            ]
        );
        let joined = join_args(&[
            "--path".to_string(),
            "/tmp/my dir".to_string(),
            "--name".to_string(),
            "a b".to_string(),
            "plain".to_string(),
        ]);
        assert_eq!(joined, r#"--path "/tmp/my dir" --name "a b" plain"#);
        assert_eq!(split_args(&joined), args);
    }

    #[cfg(unix)]
    #[test]
    fn mcp_quoted_args_round_trip_through_edit_and_submit() {
        let mut s = mcp_state();
        let mut reader = captured_ops(&mut s);
        start_edit(
            &mut s,
            "files",
            "wot",
            r#"node server.js --path "/tmp/my dir""#,
            false,
        );
        assert_eq!(s.mcp.form_target.text, "node");
        assert_eq!(s.mcp.form_args.text, r#"server.js --path "/tmp/my dir""#);
        add_server(&mut s);
        let ops = drain_ops(&mut reader);
        assert_eq!(op_types(&ops), vec!["set_mcp", "list_mcp"], "ops: {ops:?}");
        assert_eq!(ops[0]["op"]["spec"]["command"], "node");
        assert_eq!(
            ops[0]["op"]["spec"]["args"],
            serde_json::json!(["server.js", "--path", "/tmp/my dir"])
        );
    }

    #[test]
    fn mcp_table_fits_narrow_settings_modal_at_900() {
        let r = mcp_runtime_at(mcp_state(), 900.0, 600.0);
        let elems = r.elements();
        let rect_of = |key: &str| {
            elems
                .iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("{key} present"))
        };
        let table = rect_of("mcp-table");
        assert!(
            rect_of("mcp-search")[2] >= 140.0,
            "search field stays usable at 900: {:?}",
            rect_of("mcp-search")
        );
        for key in [
            "mcp-th-name",
            "mcp-th-scope",
            "mcp-th-status",
            "mcp-th-tools",
            "mcp-th-target",
            "mcp-th-actions",
            "mcp-server-name/filesystem",
            "mcp-server-target/github",
            "mcp-actions/filesystem",
            "mcp-edit/filesystem",
            "mcp-toggle/filesystem",
            "mcp-remove/legacy-weather",
        ] {
            let rect = rect_of(key);
            assert!(rect[2] > 1.0, "{key} has positive width: {rect:?}");
        }
        assert!(
            rect_of("mcp-server-name/filesystem")[2] >= 60.0,
            "Name column has real width: {:?}",
            rect_of("mcp-server-name/filesystem")
        );
        assert!(
            rect_of("mcp-server-target/github")[2] >= 90.0,
            "Target column remains readable at 900: {:?}",
            rect_of("mcp-server-target/github")
        );
        assert!(
            rect_of("mcp-actions/filesystem")[2] >= 60.0,
            "Actions column has real width: {:?}",
            rect_of("mcp-actions/filesystem")
        );
        let btn = rect_of("mcp-edit/filesystem");
        assert!(
            btn[0] >= table[0] - 1.0 && btn[0] + btn[2] <= table[0] + table[2] + 1.0,
            "edit button inside table: {btn:?} vs {table:?}"
        );
        for e in &elems {
            if e.exiting {
                continue;
            }
            let Some(key) = e.key.as_deref() else {
                continue;
            };
            if key.starts_with("mcp-") {
                assert!(
                    e.rect[0] + e.rect[2] <= 901.0,
                    "element past window right edge: {key} rect={:?}",
                    e.rect
                );
            }
        }
    }
}
