//! The `remote` tool: the default wot helps the user reach their wots from a phone, through a
//! tunnel they own. The pairing link never passes through here: the app fetches it itself and
//! draws the QR code, and the wot only hears how the pairing ended.

use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use wot_protocol::RemoteInfo;

use super::{Risk, Tool, ToolCtx, ToolResult};
use crate::llm::ToolSpec;

/// What the daemon provides, bound to the calling wot and its chat.
pub trait RemoteProvider: Send + Sync {
    fn info(&self) -> Result<RemoteInfo, String>;
    fn set(
        &self,
        enabled: bool,
        url: Option<String>,
        port: Option<u16>,
    ) -> BoxFuture<'_, Result<RemoteInfo, String>>;
    /// Whether the public address reaches this computer; either way in words for the user.
    fn check(&self) -> BoxFuture<'_, Result<String, String>>;
    /// Show a pairing QR code in the chat.
    fn pair(&self) -> Result<(), String>;
    fn revoke(&self, id: &str) -> Result<(), String>;
}

#[derive(Clone)]
pub struct RemoteCtx {
    pub provider: Arc<dyn RemoteProvider>,
}

impl std::fmt::Debug for RemoteCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RemoteCtx")
    }
}

/// Given with `status` rather than in the tool's description, which every request pays for.
fn guide(port: u16) -> String {
    format!(
        "Setting it up with a Cloudflare tunnel (needs a domain on the user's Cloudflare account; \
         any other tunnel or reverse proxy that carries WebSockets works too). Do these with \
         `bash`, one at a time, telling the user what is next:\n\
         1. `cloudflared --version`; if missing, install it (macOS: `brew install cloudflared`).\n\
         2. Ask which address to use, e.g. wot.their-domain.com.\n\
         3. If ~/.cloudflared/cert.pem is missing: run `cloudflared tunnel login` in the \
         background, give the user the link it prints to approve in a browser, and wait: you get \
         a message when it finishes.\n\
         4. `cloudflared tunnel list`; reuse a fitting tunnel or `cloudflared tunnel create wot`. \
         Then `cloudflared tunnel route dns wot <address>`.\n\
         5. Write ~/.cloudflared/config.yml with `tunnel`, `credentials-file` and `ingress`: \
         hostname <address> -> service http://localhost:{port}, then the catch-all \
         `service: http_status:404`. If the file exists, read it first, keep every rule in it, and \
         show the user the change before making it.\n\
         6. Run it as a service so it survives restarts. macOS: `cloudflared service install` \
         (no sudo; starts at login). Linux: `sudo cloudflared --config <full path> service \
         install`, which the user may have to run themselves. Do not leave it as a background task.\n\
         7. `remote on` with the address, then `remote check`, then `remote pair`.\n\
         Forward only port {port}. Never forward the web UI's port: it has no login."
    )
}

fn describe(i: &RemoteInfo) -> String {
    let mut out = match (&i.url, i.enabled, i.listening) {
        (Some(url), true, true) => format!(
            "Phone access is on at {url}. The tunnel must forward to http://localhost:{}.",
            i.port
        ),
        (_, true, false) => format!(
            "Phone access is on, but port {} could not be opened (in use?). Turn it on again with \
             another `port`.",
            i.port
        ),
        (Some(url), ..) => format!("Phone access is off. The saved address is {url}."),
        _ => "Phone access is off and was never set up.".into(),
    };
    if i.devices.is_empty() {
        out.push_str("\nNo phones are paired.");
    }
    for d in &i.devices {
        let seen = match (d.connected, d.last_seen_ms) {
            (true, _) => "connected now".to_owned(),
            (_, Some(ms)) => format!("last seen {}", crate::jobs::fmt_local(ms)),
            _ => "never connected".to_owned(),
        };
        out.push_str(&format!("\n- \"{}\" (id {}): {seen}", d.name, d.id));
    }
    out
}

fn action_of(args: &Value) -> &str {
    args.get("action").and_then(Value::as_str).unwrap_or("")
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    let s = args.get(key).and_then(Value::as_str)?.trim();
    (!s.is_empty()).then_some(s)
}

pub struct RemoteTool;

impl Tool for RemoteTool {
    fn name(&self) -> &str {
        "remote"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "remote".into(),
            description: "Help the user reach their wots from their phone, end-to-end encrypted, \
                 through a tunnel they own. Start with `status`: it shows what is set up, the \
                 paired phones, and the setup steps while something is missing. `on` turns it on at \
                 a public `url` (the user approves). `check` tests that the address really reaches \
                 this computer. `pair` shows a QR code in this chat for the user to scan, valid \
                 once for 10 minutes; you never see the code, and a `[Phone pairing ...]` message \
                 tells you when it is done, failed or expired, so end your turn after it instead of \
                 waiting. `revoke` unpairs a `phone`. `off` disconnects every phone. The user can \
                 do all of this in Settings > Phones too."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["status", "on", "check", "pair", "revoke", "off"]},
                    "url": {"type": "string", "description": "on: public address, e.g. wss://wot.example.com (default: the saved one)"},
                    "port": {"type": "integer", "description": "on: local port the tunnel forwards to (default 6769)"},
                    "phone": {"type": "string", "description": "revoke: the phone's id from `status`"}
                },
                "required": ["action"]
            }),
        }
    }

    fn risk(&self, args: &Value, _: &Path) -> Risk {
        match action_of(args) {
            "on" | "off" | "revoke" => Risk::Other,
            _ => Risk::ReadOnly,
        }
    }

    fn session_approvable(&self, args: &Value) -> bool {
        !matches!(action_of(args), "on" | "off" | "revoke")
    }

    fn approval_summary(&self, args: &Value) -> Option<String> {
        match action_of(args) {
            "on" => {
                let url = str_arg(args, "url").unwrap_or("the saved address");
                let port = match args.get("port") {
                    Some(p) if !p.is_null() => format!(", local port {p}"),
                    _ => String::new(),
                };
                Some(format!(
                    "Turn on phone access at {url}{port}. Phones you pair can then use your wots \
                     from anywhere."
                ))
            }
            "off" => Some("Turn off phone access and disconnect every phone.".into()),
            "revoke" => Some(format!(
                "Unpair the phone {} and disconnect it.",
                str_arg(args, "phone").unwrap_or("?")
            )),
            _ => None,
        }
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Some(c) = &ctx.remote else {
                return ToolResult::err("phone access is not available here");
            };
            let done = match action_of(&args) {
                "status" => c.provider.info().map(|i| {
                    let ready = i.listening && !i.devices.is_empty();
                    let steps = if ready { String::new() } else { guide(i.port) };
                    format!("{}\n\n{steps}", describe(&i)).trim_end().to_owned()
                }),
                "on" => {
                    let port = match args.get("port").filter(|p| !p.is_null()) {
                        None => None,
                        Some(p) => match p.as_u64().and_then(|p| u16::try_from(p).ok()) {
                            Some(p) if p > 0 => Some(p),
                            _ => return ToolResult::err("`port` must be 1 to 65535"),
                        },
                    };
                    let url = str_arg(&args, "url").map(str::to_owned);
                    let on = c.provider.set(true, url, port).await;
                    on.map(|i| format!("{}\nNext: `check`.", describe(&i)))
                }
                "off" => c
                    .provider
                    .set(false, None, None)
                    .await
                    .map(|i| describe(&i)),
                "check" => c.provider.check().await,
                "pair" => c.provider.pair().map(|()| {
                    "A QR code is now showing in this chat. Tell the user to scan it with the wot \
                     app on their phone, then end your turn: a message tells you how it went."
                        .into()
                }),
                "revoke" => match str_arg(&args, "phone") {
                    Some(id) => c.provider.revoke(id).map(|()| "Unpaired.".into()),
                    None => Err("`phone` is required: its id from `status`".into()),
                },
                other => Err(format!("unknown action `{other}`")),
            };
            done.map_or_else(ToolResult::err, ToolResult::ok)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_looking_checking_and_pairing_run_without_a_card() {
        for (action, card) in [
            ("status", false),
            ("check", false),
            ("pair", false),
            ("on", true),
            ("off", true),
            ("revoke", true),
        ] {
            let args = json!({"action": action, "url": "wss://wot.example.com", "phone": "a1"});
            assert_eq!(RemoteTool.approval_summary(&args).is_some(), card);
            assert_eq!(RemoteTool.session_approvable(&args), !card);
            let risk = RemoteTool.risk(&args, Path::new("/"));
            assert_eq!(risk == Risk::Other, card, "{action}");
        }
        let on = json!({"action": "on", "url": "wss://wot.example.com", "port": 7000});
        let card = RemoteTool.approval_summary(&on).unwrap();
        assert!(card.contains("wss://wot.example.com") && card.contains("7000"));
    }
}
