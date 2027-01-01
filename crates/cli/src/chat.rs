//! `wot chat "<prompt>"` starts a quick chat (a fresh session with its own scratch directory) with
//! the default wot, or with `--bot`. `wot default-bot` chooses that default.

use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Args;
use wot_client::{Client, ClientError};
use wot_core::settings::SettingsStore;
use wot_protocol::{BotId, Op, ServerMessage, SessionId, TurnOptions};

use crate::{auth, daemon_ctl, run, ui};

#[derive(Args)]
pub struct ChatArgs {
    /// The first message
    #[arg(required = true)]
    prompt: Vec<String>,
    /// Chat with this wot instead of the default one
    #[arg(short, long)]
    bot: Option<String>,
    /// Model id; repeat to build a fallback chain
    #[arg(short, long)]
    model: Vec<String>,
    /// Thinking effort for this chat
    #[arg(short, long, value_enum)]
    effort: Option<auth::EffortArg>,
    /// Approval mode for this chat (defaults to the one saved by `wot mode`)
    #[arg(long, value_enum)]
    mode: Option<auth::ModeArg>,
    /// Approve every tool call that still asks, without prompting (for scripts)
    #[arg(short, long)]
    yes: bool,
}

pub async fn chat(args: ChatArgs) -> Result<ExitCode> {
    let prompt = args.prompt.join(" ").trim().to_owned();
    if prompt.is_empty() {
        bail!("the message is empty");
    }
    let mut client = daemon_ctl::connect_or_start().await?;
    let options = TurnOptions {
        models: args.model.clone(),
        effort: args.effort.map(auth::EffortArg::into_choice),
        max_steps: None,
        mode: args.mode.map(auth::ModeArg::into_mode),
        ..Default::default()
    };
    let session = start(&mut client, args.bot, prompt, options).await?;
    outln!("{}", ui::dim(&format!("quick chat {session}")));
    // Replay from the start: the turn may already have begun.
    client
        .request(Op::Subscribe {
            session: session.clone(),
            since_seq: Some(0),
        })
        .await?;
    run::follow(&mut client, &session, args.yes).await
}

async fn start(
    client: &mut Client,
    bot: Option<String>,
    text: String,
    options: TurnOptions,
) -> Result<SessionId> {
    let reply = client
        .request(Op::StartChat {
            bot: bot.map(BotId),
            text,
            idempotency_key: SessionId::new().0,
            options,
            attachments: Vec::new(),
        })
        .await;
    match reply {
        Ok(ServerMessage::SessionCreated { session, .. }) => Ok(session),
        Ok(other) => bail!("unexpected reply from the daemon: {other:?}"),
        Err(ClientError::Server { message, .. }) => bail!("{message}"),
        Err(e) => Err(e.into()),
    }
}

#[derive(Args)]
pub struct DefaultBotArgs {
    /// The wot to open quick chats with; omit to show the current one
    bot: Option<String>,
    /// Forget the choice (the built-in `default` wot is used)
    #[arg(long, conflicts_with = "bot")]
    clear: bool,
}

/// `wot default-bot [name]`: choose the wot that quick chats open with.
pub fn default_bot(args: DefaultBotArgs) -> Result<()> {
    let settings = SettingsStore::default_location();
    let bots_dir = wot_core::paths::bots_dir();
    if args.clear {
        settings
            .set_default_bot(None)
            .context("saving the setting")?;
        outln!("default wot cleared");
        return Ok(());
    }
    match args.bot {
        Some(name) => {
            let name = name.trim_start_matches('@').to_ascii_lowercase();
            if !bots_dir.join(&name).is_dir() {
                bail!("no such wot: @{name} (create it first)");
            }
            settings
                .set_default_bot(Some(&name))
                .context("saving the setting")?;
            outln!("quick chats now open with @{name}");
        }
        None => {
            let current = settings
                .load()?
                .default_bot
                .filter(|b| bots_dir.join(b).is_dir())
                .unwrap_or_else(|| "default".to_owned());
            outln!("@{current}");
        }
    }
    Ok(())
}
