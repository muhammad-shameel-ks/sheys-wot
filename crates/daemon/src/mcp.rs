//! MCP server management ops (`wot mcp ...`, the web UI). The `mcp` tool does the same from
//! inside a chat; both go through `wot_core::mcp` so the rules are identical.

use std::sync::Arc;

use wot_core::mcp::config::{Scope, ServerConfig};
use wot_core::mcp::hub::Health;
use wot_core::mcp::manage::{set_enabled, vet};
use wot_protocol::{BotId, ErrorCode, McpScope, McpServerInfo, McpServerSpec, Op};

use crate::daemon::{Daemon, OpError};

fn scope(s: McpScope) -> Scope {
    match s {
        McpScope::Global => Scope::Global,
        McpScope::Wot => Scope::Wot,
    }
}

fn proto_scope(s: Scope) -> McpScope {
    match s {
        Scope::Global => McpScope::Global,
        Scope::Wot => McpScope::Wot,
    }
}

fn to_config(spec: McpServerSpec) -> ServerConfig {
    ServerConfig {
        command: spec.command.filter(|s| !s.is_empty()),
        args: spec.args,
        env: spec.env,
        url: spec.url.filter(|s| !s.is_empty()),
        headers: spec.headers,
        oauth: spec.oauth,
        enabled: true,
        allow: spec.allow,
        deny: spec.deny,
        trust_read_only: spec.trust_read_only,
    }
}

fn bad(msg: impl Into<String>) -> OpError {
    OpError::new(ErrorCode::BadRequest, msg)
}

impl Daemon {
    /// Tell the MCP sign-in where the browser comes back to (the web server's address).
    pub fn set_web_addr(&self, addr: std::net::SocketAddr) {
        self.mcp
            .set_redirect_uri(format!("http://{addr}/oauth/callback"));
    }

    /// The MCP connection pool (for tests and tools that inspect it).
    pub fn mcp_hub(&self) -> &Arc<wot_core::mcp::hub::Hub> {
        &self.mcp
    }

    /// The secret vault (for tests and tools that inspect it).
    pub fn secret_vault(&self) -> &Arc<wot_core::vault::Vault> {
        &self.vault
    }

    /// Every server configured for `bot` (enabled or not) with its live state.
    pub(crate) fn mcp_info(&self, bot: &BotId) -> Vec<McpServerInfo> {
        let layout = self.mcp.layout();
        let live = self.mcp.status(&bot.0);
        let tools = self.mcp.snapshot(&bot.0);
        let mut out: Vec<McpServerInfo> = Vec::new();
        let global = layout.entries(Scope::Global, &bot.0).unwrap_or_default();
        let own = layout.entries(Scope::Wot, &bot.0).unwrap_or_default();
        let mut names: Vec<(Scope, String)> = Vec::new();
        for (sc, file) in [(Scope::Global, &global), (Scope::Wot, &own)] {
            for n in file.servers.keys() {
                names.push((sc, n.clone()));
            }
        }
        for (sc, name) in names {
            let cfg = match sc {
                Scope::Global => &global,
                Scope::Wot => &own,
            }
            .servers[&name]
                .clone();
            // The entry that wins for this wot is the one that runs; a global entry that the
            // wot's own file overrides or switches off is shown as off.
            let overridden = sc == Scope::Global && own.servers.contains_key(&name);
            let (status, detail) = if !cfg.enabled || overridden {
                (
                    "off".to_owned(),
                    if overridden && cfg.enabled {
                        "overridden by this wot's own entry".to_owned()
                    } else {
                        String::new()
                    },
                )
            } else if cfg.command.is_none() && cfg.url.is_none() {
                ("off".to_owned(), String::new())
            } else {
                match live.iter().find(|s| s.name == name && s.scope == sc) {
                    Some(s) => match &s.health {
                        Health::Connected => ("connected".to_owned(), String::new()),
                        Health::Failed(e) => ("failed".to_owned(), e.clone()),
                        Health::NeedsAuth(_) => {
                            ("needs_auth".to_owned(), "sign-in required".to_owned())
                        }
                    },
                    None => ("failed".to_owned(), "not started yet".to_owned()),
                }
            };
            out.push(McpServerInfo {
                target: cfg.describe(),
                oauth: cfg.oauth,
                tools: tools
                    .iter()
                    .filter(|t| t.server == name && status == "connected")
                    .map(|t| t.name.clone())
                    .collect(),
                name,
                scope: proto_scope(sc),
                status,
                detail,
            });
        }
        out
    }

    /// `McpAuth`: the link the user opens to sign in to a remote server.
    pub async fn mcp_auth(self: &Arc<Self>, bot: &BotId, name: &str) -> Result<String, OpError> {
        self.require_bot(bot)?;
        let ws = self.bots.dir(&bot.0);
        self.mcp.begin_auth(&bot.0, &ws, name).await.map_err(bad)
    }

    /// `McpAuthCallback` and the web server's `/oauth/callback`: finish a sign-in.
    pub async fn mcp_auth_callback(
        self: &Arc<Self>,
        url: &str,
    ) -> Result<(String, String), OpError> {
        self.mcp.finish_auth(url).await.map_err(bad)
    }

    /// `ListMcp`, `SetMcp`, `RemoveMcp`, `SetMcpEnabled`, `RefreshMcp`: apply, reconnect at once,
    /// and report the servers as they are afterwards.
    pub async fn mcp_op(self: &Arc<Self>, op: Op) -> Result<Vec<McpServerInfo>, OpError> {
        let (bot, force) = match &op {
            Op::ListMcp { bot }
            | Op::SetMcp { bot, .. }
            | Op::RemoveMcp { bot, .. }
            | Op::SetMcpEnabled { bot, .. } => (bot.clone(), false),
            Op::RefreshMcp { bot, force } => (bot.clone(), *force),
            // signing out must drop the live connection too
            Op::McpSignOut { bot, .. } => (bot.clone(), true),
            _ => return Err(bad("not an MCP op")),
        };
        self.require_bot(&bot)?;
        let layout = self.mcp.layout().clone();
        match op {
            Op::SetMcp {
                scope: sc,
                name,
                spec,
                ..
            } => {
                let cfg = to_config(spec);
                vet(&self.mcp, &bot.0, &cfg).map_err(bad)?;
                layout.upsert(scope(sc), &bot.0, &name, cfg).map_err(bad)?;
            }
            Op::RemoveMcp {
                scope: sc, name, ..
            } => match layout.remove(scope(sc), &bot.0, &name) {
                Ok(true) => {}
                Ok(false) => return Err(OpError::new(ErrorCode::NotFound, "no such MCP server")),
                Err(e) => return Err(bad(e)),
            },
            Op::SetMcpEnabled {
                scope: sc,
                name,
                enabled,
                ..
            } => set_enabled(&layout, scope(sc), &bot.0, &name, enabled).map_err(bad)?,
            Op::McpSignOut { name, .. } => {
                self.mcp.sign_out(&bot.0, &name).map_err(bad)?;
            }
            _ => {}
        }
        let ws = self.bots.dir(&bot.0);
        self.mcp.refresh(&bot.0, &ws, force).await;
        Ok(self.mcp_info(&bot))
    }
}
