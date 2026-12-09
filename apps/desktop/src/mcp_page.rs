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

fn add_server(s: &mut State) {
    let name = s.mcp.form_name.text.trim().to_string();
    let target = s.mcp.form_target.text.trim().to_string();
    if name.is_empty() || target.is_empty() {
        s.mcp.status =
            "Give the server a name and a target (a local command or an https:// URL).".into();
        s.mcp.status_error = true;
        return;
    }
    let args: Vec<String> = s
        .mcp
        .form_args
        .text
        .split_whitespace()
        .map(|a| a.to_string())
        .collect();
    let bot = s.mcp.loaded_bot.clone();
    let scope = if s.mcp.form_global { "global" } else { "wot" };
    let spec = if target.starts_with("http") {
        serde_json::json!({ "url": target, "oauth": s.mcp.form_oauth })
    } else {
        serde_json::json!({ "command": target, "args": args })
    };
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
    s.mcp.form_name = TextEdit::new("");
    s.mcp.form_target = TextEdit::new("");
    s.mcp.form_args = TextEdit::new("");
    s.mcp.status = format!("Added {name}.");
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
        .radius(12.0)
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
        .radius(12.0)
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

fn server_card(s: &State, srv: &McpServer, idx: usize) -> El {
    let expanded = s.mcp.expanded.contains(&format!("tools/{}", srv.name));
    let armed = s.mcp.armed.contains(&format!("rm/{}", srv.name));
    let delay = 0.04 + idx as f32 * 0.04;
    let mut card = col()
        .key(format!("mcp-server/{}", srv.name))
        .w_full()
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(18.0)
        .py(14.0)
        .gap(8.0)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(delay);

    let mut head = row()
        .key(format!("mcp-server-head/{}", srv.name))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(srv.name.clone())
                .key(format!("mcp-server-name/{}", srv.name))
                .font(body(14.5, 600.0))
                .color(c(TEXT))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(scope_pill(srv))
        .child(status_pill(srv))
        .child(
            text(format!(
                "{} tool{}",
                srv.tools.len(),
                if srv.tools.len() == 1 { "" } else { "s" }
            ))
            .key(format!("mcp-tools-count/{}", srv.name))
            .font(body(12.0, 400.0))
            .color(c(MUTED)),
        );
    if !srv.tools.is_empty() {
        let toggle_name = srv.name.clone();
        head = head.child(
            mini_pill(
                &format!("mcp-tools-toggle/{toggle_name}"),
                if expanded { "Hide tools" } else { "Show tools" },
                expanded,
                move |st: &mut State| {
                    let k = format!("tools/{toggle_name}");
                    if !st.mcp.expanded.remove(&k) {
                        st.mcp.expanded.insert(k);
                    }
                },
            )
            .transition(enter_snap())
            .enter_in_instant(),
        );
    }
    card = card.child(head);

    if !srv.detail.is_empty() {
        card = card.child(
            text(srv.detail.clone())
                .key(format!("mcp-server-detail/{}", srv.name))
                .font(body(12.5, 400.0))
                .color(c(TEXT2))
                .w_full(),
        );
    }
    card = card.child(
        text(srv.target.clone())
            .key(format!("mcp-server-target/{}", srv.name))
            .font(body(12.0, 400.0).mono())
            .color(c(TEXT3))
            .w_full()
            .truncate(),
    );

    if expanded && !srv.tools.is_empty() {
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
                    .radius(12.0)
                    .fill(c("#101010"))
                    .border(1.0, c(BORDER2))
                    .child(
                        text(tool.clone())
                            .font(body(11.5, 400.0).mono())
                            .color(c(TEXT2)),
                    ),
            );
        }
        card = card.child(tools);
    }

    let mut actions = row()
        .key(format!("mcp-actions/{}", srv.name))
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y();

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
    card = card.child(actions);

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
            .radius(15.0)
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
        card = card.child(
            col()
                .key(format!("mcp-auth/{auth_name}"))
                .w_full()
                .radius(12.0)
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
        );
    }

    card
}

fn add_card(s: &State) -> El {
    let name_field = text_input(&s.mcp.form_name, body(13.5, 400.0))
        .key("mcp-form-name")
        .label("Server name")
        .placeholder("Name (e.g. filesystem)", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .h(40.0)
        .px(12.0)
        .radius(10.0)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.mcp.form_name);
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
        .radius(10.0)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.mcp.form_target);
    let args_field = text_input(&s.mcp.form_args, body(13.5, 400.0))
        .key("mcp-form-args")
        .label("Server args")
        .placeholder("Args, space-separated (local only)", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .h(40.0)
        .px(12.0)
        .radius(10.0)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.mcp.form_args);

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
            },
        ))
        .child(mini_pill(
            "mcp-form-scope-global",
            "Every wot",
            s.mcp.form_global,
            |st: &mut State| {
                st.mcp.form_global = true;
            },
        ))
        .child(mini_pill(
            "mcp-form-oauth",
            oauth_label,
            s.mcp.form_oauth,
            |st: &mut State| {
                st.mcp.form_oauth = !st.mcp.form_oauth;
            },
        ));

    col()
        .key("mcp-add")
        .w_full()
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(18.0)
        .py(14.0)
        .gap(10.0)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(0.12)
        .child(
            text("Add a server".to_string())
                .key("mcp-add-title")
                .font(body(15.0, 600.0))
                .color(c(TEXT)),
        )
        .child(field_label("mcp-form-name-label", "Name"))
        .child(name_field)
        .child(field_label("mcp-form-target-label", "Target"))
        .child(target_field)
        .child(field_label("mcp-form-args-label", "Args"))
        .child(args_field)
        .child(options)
        .child(
            row()
                .key("mcp-add-row")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(pill_button(
                    "mcp-add-btn".into(),
                    "Add server".into(),
                    true,
                    |st: &mut State| add_server(st),
                )),
        )
        .child(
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
        .radius(10.0)
        .fill(c("#101010"))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.mcp.callback_url);

    col()
        .key("mcp-callback")
        .w_full()
        .radius(18.0)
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
                &prettify(&bot.id),
                active,
                move |st: &mut State| {
                    st.mcp.loaded_bot = bot_id.clone();
                    st.mcp.auth_url.clear();
                    st.mcp.auth_name.clear();
                    refresh(st);
                },
            )
            .transition(enter_snap())
            .enter_in_instant()
            .enter_delay(i.min(8) as f32 * 0.03),
        );
    }
    root = root.child(chips);

    let toolbar = row()
        .key("mcp-toolbar")
        .w_full()
        .gap(8.0)
        .center_y()
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(0.03)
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
            "Restart servers".into(),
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
        ));
    root = root.child(toolbar);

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

    if s.mcp.servers.is_empty() {
        root = root.child(
            col()
                .key("mcp-empty")
                .w_full()
                .radius(18.0)
                .fill(c(SURFACE))
                .border(1.0, c(BORDER2))
                .px(18.0)
                .py(14.0)
                .transition(enter_snap())
                .enter_in_instant()
                .enter_delay(0.04)
                .child(
                    text("No MCP servers yet.".to_string())
                        .key("mcp-empty-text")
                        .font(body(13.0, 400.0))
                        .color(c(MUTED)),
                ),
        );
    } else {
        for (i, srv) in s.mcp.servers.iter().enumerate() {
            root = root.child(server_card(s, srv, i));
        }
    }

    root = root.child(add_card(s));
    root = root.child(callback_card(s));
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
}
