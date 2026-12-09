//! `wot mcp`: MCP servers for wots. Global ones serve every wot, the rest belong to one wot.
//! Changes take effect at once; no restart. A wot can also do all this itself when you ask it
//! to ("add this MCP server") and you approve the card.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use wot_protocol::{BotId, McpScope, McpServerInfo, McpServerSpec, Op, ServerMessage};

use crate::daemon_ctl;

#[derive(Args)]
pub struct McpArgs {
    #[command(subcommand)]
    cmd: McpCmd,
}

#[derive(Subcommand)]
enum McpCmd {
    /// List the MCP servers a wot runs and how they are doing
    List {
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Add or replace a server. Local: `wot mcp add NAME -- npx -y some-server`. Remote: `--url`.
    Add {
        /// lowercase letters, digits, - and _ (becomes part of the tool names)
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
        /// Serve every wot, not just --bot
        #[arg(long)]
        global: bool,
        /// Remote server (streamable HTTP, https)
        #[arg(long, conflicts_with = "command")]
        url: Option<String>,
        /// Environment variable for a local server: KEY=VALUE (repeatable). Use KEY={{secret:NAME}}
        /// for keys; store them first with `wot secret set`.
        #[arg(long = "env", value_name = "KEY=VALUE")]
        env: Vec<String>,
        /// Header for a remote server: Name=Value (repeatable). Use Authorization="Bearer {{secret:NAME}}".
        #[arg(long = "header", value_name = "NAME=VALUE")]
        headers: Vec<String>,
        /// The server signs in with OAuth
        #[arg(long)]
        oauth: bool,
        /// Only offer these tools (repeatable)
        #[arg(long = "allow")]
        allow: Vec<String>,
        /// Never offer these tools (repeatable)
        #[arg(long = "deny")]
        deny: Vec<String>,
        /// Believe the server's read-only hints: those tools run without asking
        #[arg(long)]
        trust_read_only: bool,
        /// Local server: the program and its arguments, after `--`
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// Remove a server
    Rm {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
        #[arg(long)]
        global: bool,
    },
    /// Switch a server on (for a global server, --bot alone switches it back on for that wot)
    Enable {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
        #[arg(long)]
        global: bool,
    },
    /// Switch a server off (a global server can be switched off for just --bot)
    Disable {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
        #[arg(long)]
        global: bool,
    },
    /// Sign in to a remote server that uses OAuth: prints a link to open in your browser
    Auth {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Finish a sign-in by hand: paste the address your browser was sent to after you approved.
    /// Needed only when the daemon runs on another machine, so the redirect could not reach it.
    AuthCallback {
        /// The full address from the browser's address bar (starts with http://127.0.0.1:...)
        url: String,
    },
    /// Forget a server's stored sign-in
    SignOut {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Reconnect and re-read every server's tools (--force restarts them all)
    Refresh {
        #[arg(short, long, default_value = "default")]
        bot: String,
        #[arg(long)]
        force: bool,
    },
}

fn kv(items: &[String], what: &str) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for i in items {
        let Some((k, v)) = i.split_once('=') else {
            bail!("{what} must look like KEY=VALUE, got `{i}`");
        };
        out.insert(k.trim().to_owned(), v.to_owned());
    }
    Ok(out)
}

fn scope(global: bool) -> McpScope {
    if global {
        McpScope::Global
    } else {
        McpScope::Wot
    }
}

fn show(servers: &[McpServerInfo]) {
    if servers.is_empty() {
        outln!("No MCP servers. Add one with `wot mcp add`, or ask a wot to add it.");
    }
    for s in servers {
        let scope = match s.scope {
            McpScope::Global => "global",
            McpScope::Wot => "wot   ",
        };
        let state = match s.status.as_str() {
            "connected" => format!("connected, {} tools", s.tools.len()),
            "failed" => format!("FAILED: {}", s.detail),
            "needs_auth" => "needs sign-in".to_owned(),
            _ if s.detail.is_empty() => "off".to_owned(),
            _ => format!("off ({})", s.detail),
        };
        outln!("{}  {scope}  {state}", s.name);
        outln!("    {}", s.target);
    }
}

pub async fn mcp(args: McpArgs) -> Result<()> {
    let mut client = daemon_ctl::connect_or_start().await?;
    // Sign-in replies differ from the server list, so they are handled on their own.
    match &args.cmd {
        McpCmd::Auth { name, bot } => {
            let ServerMessage::McpAuth { url, .. } = client
                .request(Op::McpAuth {
                    bot: BotId(bot.clone()),
                    name: name.clone(),
                })
                .await?
            else {
                bail!("unexpected reply from the daemon");
            };
            outln!("Open this link in your browser and approve access:\n\n  {url}\n");
            outln!(
                "The server connects by itself once you finish. If the page does not load after \
                 you approve (the daemon is on another machine), copy the address from the \
                 browser and run:\n  wot mcp auth-callback '<address>'"
            );
            return Ok(());
        }
        McpCmd::AuthCallback { url } => {
            client
                .request(Op::McpAuthCallback { url: url.clone() })
                .await?;
            outln!("Signed in. The server is connecting; check with `wot mcp list`.");
            return Ok(());
        }
        _ => {}
    }
    let op = match args.cmd {
        McpCmd::List { bot } => Op::ListMcp { bot: BotId(bot) },
        McpCmd::Add {
            name,
            bot,
            global,
            url,
            env,
            headers,
            oauth,
            allow,
            deny,
            trust_read_only,
            command,
        } => {
            if url.is_none() && command.is_empty() {
                bail!("give a local command after `--`, or a remote `--url`");
            }
            let mut it = command.into_iter();
            let spec = McpServerSpec {
                command: it.next(),
                args: it.collect(),
                env: kv(&env, "--env")?,
                url,
                headers: kv(&headers, "--header")?,
                oauth,
                allow,
                deny,
                trust_read_only,
            };
            Op::SetMcp {
                bot: BotId(bot),
                scope: scope(global),
                name,
                spec,
            }
        }
        McpCmd::Rm { name, bot, global } => Op::RemoveMcp {
            bot: BotId(bot),
            scope: scope(global),
            name,
        },
        McpCmd::Enable { name, bot, global } => Op::SetMcpEnabled {
            bot: BotId(bot),
            scope: scope(global),
            name,
            enabled: true,
        },
        McpCmd::Disable { name, bot, global } => Op::SetMcpEnabled {
            bot: BotId(bot),
            scope: scope(global),
            name,
            enabled: false,
        },
        McpCmd::SignOut { name, bot } => Op::McpSignOut {
            bot: BotId(bot),
            name,
        },
        McpCmd::Auth { .. } | McpCmd::AuthCallback { .. } => unreachable!("handled above"),
        McpCmd::Refresh { bot, force } => Op::RefreshMcp {
            bot: BotId(bot),
            force,
        },
    };
    let ServerMessage::Mcp { servers, .. } = client.request(op).await? else {
        bail!("unexpected reply from the daemon");
    };
    show(&servers);
    Ok(())
}
