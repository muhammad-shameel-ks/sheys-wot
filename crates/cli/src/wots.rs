//! `wot wots`: list wots and delete one (the default wot cannot be deleted).

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use wot_protocol::{BotId, Op, ServerMessage};

use crate::daemon_ctl;

#[derive(Args)]
pub struct WotsArgs {
    #[command(subcommand)]
    cmd: Option<WotsCmd>,
}

#[derive(Subcommand)]
enum WotsCmd {
    /// List every wot (the default). The default wot is marked
    List,
    /// Delete a wot and everything it owns: persona, workspace, sessions, jobs, memory. Irreversible
    #[command(visible_alias = "delete")]
    Rm {
        name: String,
        /// Skip the confirmation prompt
        #[arg(short, long)]
        yes: bool,
    },
}

pub async fn wots(args: WotsArgs) -> Result<()> {
    let mut client = daemon_ctl::connect_or_start().await?;
    match args.cmd.unwrap_or(WotsCmd::List) {
        WotsCmd::List => {
            let ServerMessage::Bots { bots, .. } = client.request(Op::ListBots).await? else {
                bail!("unexpected reply from the daemon");
            };
            for b in bots {
                let name = b.display_name.map(|n| format!("  {n}")).unwrap_or_default();
                let default = if b.is_default { "  (default)" } else { "" };
                outln!("@{}{name}{default}", b.id);
            }
        }
        WotsCmd::Rm { name, yes } => {
            let name = name.trim_start_matches('@').to_ascii_lowercase();
            if !yes
                && !cliclack::confirm(format!(
                    "Delete @{name} and all its sessions, jobs and memory? This cannot be undone."
                ))
                .interact()?
            {
                outln!("cancelled");
                return Ok(());
            }
            client
                .request(Op::DeleteBot {
                    bot: BotId(name.clone()),
                })
                .await?;
            outln!("deleted @{name}");
        }
    }
    Ok(())
}
