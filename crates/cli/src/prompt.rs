//! `wot prompt`: view, set, or clear the user-defined global system prompt.

use std::io::{IsTerminal, Read as _};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use wot_core::settings::SettingsStore;

use crate::ui;

#[derive(Args)]
pub struct PromptArgs {
    #[command(subcommand)]
    cmd: Option<PromptCmd>,
}

#[derive(Subcommand)]
enum PromptCmd {
    /// Set the global system prompt (pass text, --file <path>, or pipe via stdin)
    Set {
        /// Prompt text to apply to every bot
        text: Option<String>,
        /// Read the prompt text from a file
        #[arg(long, short)]
        file: Option<PathBuf>,
    },
    /// Clear the user-defined global system prompt
    Clear,
}

pub fn prompt(args: PromptArgs) -> Result<()> {
    let store = SettingsStore::default_location();
    match args.cmd {
        None => {
            let current = store.load()?.global_prompt;
            match current {
                Some(text) => outln!("{text}"),
                None => outln!("{}", ui::dim("(no global prompt set)")),
            }
        }
        Some(PromptCmd::Clear) => {
            store.set_global_prompt(None)?;
            outln!("Global prompt cleared.");
        }
        Some(PromptCmd::Set { text, file }) => {
            let raw = match (text, file) {
                (Some(_), Some(_)) => bail!("pass either prompt text or --file, not both"),
                (Some(t), None) => t,
                (None, Some(path)) => std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?,
                (None, None) => {
                    if std::io::stdin().is_terminal() {
                        bail!("pass prompt text, `--file <path>`, or pipe text on stdin");
                    }
                    let mut buf = String::new();
                    std::io::stdin()
                        .read_to_string(&mut buf)
                        .context("reading prompt from stdin")?;
                    buf
                }
            };
            match store.set_global_prompt(Some(&raw))? {
                Some(saved) => outln!("Global prompt saved ({} bytes).", saved.len()),
                None => outln!("Global prompt cleared."),
            }
        }
    }
    Ok(())
}
