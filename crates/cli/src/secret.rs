//! `wot secret`: API keys wots can use but never read. Values are typed hidden (or piped on
//! stdin) and go straight to the daemon's encrypted vault.

use std::io::{IsTerminal, Read};

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use wot_protocol::{BotId, Op, SecretValue, ServerMessage};

use crate::daemon_ctl;

#[derive(Args)]
pub struct SecretArgs {
    #[command(subcommand)]
    cmd: SecretCmd,
}

#[derive(Subcommand)]
enum SecretCmd {
    /// List the secrets a wot can use (names only, never values)
    List {
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Store a secret. The value is typed hidden, or read from stdin when piped.
    Set {
        /// UPPER_SNAKE_CASE, e.g. GITHUB_TOKEN
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
        /// Make it available to every wot
        #[arg(long)]
        shared: bool,
        /// What it is for
        #[arg(short, long, default_value = "")]
        description: String,
        /// Let wots use it without asking each time (a guardian reviews every use). Needs --host.
        #[arg(long)]
        auto: bool,
        /// A host it may be sent to, e.g. api.linkedin.com or *.example.com (repeatable)
        #[arg(long = "host")]
        hosts: Vec<String>,
    },
    /// Delete a secret
    Delete {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
        /// It is a shared secret
        #[arg(long)]
        shared: bool,
    },
}

/// Read a secret without echo (or from a pipe).
pub fn read_hidden(prompt: &str) -> Result<String> {
    if std::io::stdin().is_terminal() {
        Ok(cliclack::password(prompt).mask('▪').interact()?)
    } else {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    }
}

pub async fn secret(args: SecretArgs) -> Result<()> {
    let mut client = daemon_ctl::connect_or_start().await?;
    match args.cmd {
        SecretCmd::List { bot } => {
            let ServerMessage::Secrets { secrets, .. } =
                client.request(Op::ListSecrets { bot: BotId(bot) }).await?
            else {
                bail!("unexpected reply from the daemon");
            };
            if secrets.is_empty() {
                outln!("No secrets stored.");
            }
            for s in secrets {
                outln!(
                    "{}{}{}{}",
                    s.name,
                    if s.shared { "  (shared)" } else { "" },
                    if s.autonomous {
                        format!("  autonomous → {}", s.hosts.join(", "))
                    } else {
                        "  asks each time".to_owned()
                    },
                    if s.description.is_empty() {
                        String::new()
                    } else {
                        format!("  {}", s.description)
                    }
                );
            }
            Ok(())
        }
        SecretCmd::Set {
            name,
            bot,
            shared,
            description,
            auto,
            hosts,
        } => {
            let value = read_hidden(&format!("Value for {name}"))?;
            client
                .request(Op::SetSecret {
                    bot: BotId(bot),
                    name: name.clone(),
                    value: SecretValue(value),
                    description,
                    shared,
                    autonomous: auto,
                    hosts,
                })
                .await?;
            outln!("Stored {name}.");
            Ok(())
        }
        SecretCmd::Delete { name, bot, shared } => {
            client
                .request(Op::DeleteSecret {
                    bot: BotId(bot),
                    name: name.clone(),
                    shared,
                })
                .await?;
            outln!("Deleted {name}.");
            Ok(())
        }
    }
}
