//! The `secret` tool: a wot asks the user for an API key and refers to it by name afterwards.
//!
//! The value never passes through the wot. `request` makes the agent loop show the user an input
//! field and wait; the daemon stores what they type straight into the vault. `bash` can then
//! inject the secret into one command's environment (`secrets: ["NAME"]`).

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Risk, Tool, ToolCtx, ToolResult};
use crate::llm::ToolSpec;

pub struct SecretTool;

impl Tool for SecretTool {
    fn name(&self) -> &str {
        "secret"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "secret".into(),
            description: "API keys and other credentials the user has entrusted to you. You can \
                never read a value. `list` shows the names you can use. `request` asks the user \
                to type a value into a private input field (say what it is for and where to get \
                it in `description`, and the `hosts` you will call); it stores the value under `name` and \
                waits for them. To use a secret, put `{{secret:NAME}}` in an `http` call (headers \
                or body), or pass its name in the `secrets` list of a `bash` call (it becomes that \
                environment variable for that command only). Values are hidden from all output. \
                Prefer `http`: a secret can only go to its allowed hosts. A secret the user marked \
                autonomous is used without asking them each time, but every use is reviewed, so \
                only do what the user asked for. \
                Never ask the user to paste a key into the chat. \
                There is no delete action for secrets: if the user asks you to delete or revoke one, \
                say plainly that you cannot delete it yourself and they can run \
                `wot secret delete NAME`."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "request"]},
                    "name": {"type": "string", "description": "request: UPPER_SNAKE_CASE, e.g. GITHUB_TOKEN"},
                    "description": {"type": "string", "description": "request: what it is for and where to get it"},
                    "hosts": {"type": "array", "items": {"type": "string"}, "description": "request: the hosts you will send it to, e.g. [\"api.linkedin.com\"]. The user decides whether to allow them and whether you may use it without asking each time."},
                    "shared": {"type": "boolean", "description": "request: make it available to every wot (default: only you)"},
                    "replace": {"type": "boolean", "description": "request: ask again even if a secret with this name exists"}
                },
                "required": ["action"]
            }),
        }
    }

    fn approval_summary(&self, _: &Value) -> Option<String> {
        None
    }

    fn risk(&self, _: &Value, _: &std::path::Path) -> Risk {
        Risk::ReadOnly
    }

    fn is_parallel_safe(&self, args: &Value, _: &std::path::Path) -> bool {
        args.get("action").and_then(Value::as_str) == Some("list")
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Some(v) = &ctx.vault else {
                return ToolResult::err("the secret vault is not available");
            };
            match args.get("action").and_then(Value::as_str) {
                Some("list") => match v.vault.list(&v.bot) {
                    Ok(l) if l.is_empty() => ToolResult::ok("no secrets stored yet"),
                    Ok(l) => ToolResult::ok(
                        l.iter()
                            .map(|s| {
                                let mut line = s.name.clone();
                                if s.shared {
                                    line.push_str(" (shared)");
                                }
                                if s.autonomous {
                                    line.push_str(&format!(
                                        " (use freely; hosts: {})",
                                        s.hosts.join(", ")
                                    ));
                                } else {
                                    line.push_str(" (asks the user each time)");
                                }
                                if !s.description.is_empty() {
                                    line.push_str(&format!(": {}", s.description));
                                }
                                line
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                    Err(e) => ToolResult::err(e.to_string()),
                },
                // The agent loop handles `request` (it has to talk to the user).
                _ => ToolResult::err("action must be `list` or `request`"),
            }
        })
    }
}
