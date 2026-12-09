//! `wot memory`: look inside a wot's long-term memory, and run a dream pass.

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use wot_core::memory::fmt_date;
use wot_protocol::{BotId, MemoryFact, Op, ServerMessage};

use crate::{daemon_ctl, ui};

#[derive(Args)]
pub struct MemoryArgs {
    #[command(subcommand)]
    cmd: MemoryCmd,
}

#[derive(Subcommand)]
enum MemoryCmd {
    /// Show a wot's core notes and what it remembers
    Show {
        /// Which wot (default: the built-in one)
        #[arg(short, long, default_value = "default")]
        bot: String,
        /// Include memories that were later superseded
        #[arg(long)]
        history: bool,
    },
    /// Search a wot's memories and past conversations
    Search {
        #[arg(required = true)]
        query: Vec<String>,
        #[arg(short, long, default_value = "default")]
        bot: String,
        #[arg(long)]
        history: bool,
    },
    /// Forget a memory by its id (it stops being recalled; the record is kept)
    Forget {
        id: i64,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Share a memory with every wot
    Share {
        id: i64,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Make a shared memory private to one wot again
    Unshare {
        id: i64,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Consolidate what the wot has not digested yet into long-term memory
    Dream {
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
}

fn dots(importance: u8) -> String {
    let n = usize::from(importance.clamp(1, 5));
    format!("{}{}", "●".repeat(n), "○".repeat(5 - n))
}

fn print_fact(f: &MemoryFact) {
    let id = ui::dim(&format!("#{:<4}", f.id));
    let meta = ui::dim(&format!(
        "{}{} · {} · {}{}",
        if f.shared { "shared · " } else { "" },
        f.kind,
        dots(f.importance),
        fmt_date(f.updated_at_ms),
        if f.use_count > 0 {
            format!(" · used {}×", f.use_count)
        } else {
            String::new()
        }
    ));
    match f.superseded_by {
        Some(by) => outln!(
            "{id} {}  {}",
            ui::dim(&format!("{} (replaced by #{by})", f.text)),
            meta
        ),
        None => outln!("{id} {}  {}", f.text, meta),
    }
}

pub async fn memory(args: MemoryArgs) -> Result<()> {
    let mut client = daemon_ctl::connect_or_start().await?;
    match args.cmd {
        MemoryCmd::Show { bot, history } => show(&mut client, &bot, None, history).await,
        MemoryCmd::Search {
            query,
            bot,
            history,
        } => show(&mut client, &bot, Some(query.join(" ")), history).await,
        MemoryCmd::Forget { id, bot } => {
            client
                .request(Op::ForgetMemory {
                    bot: BotId(bot),
                    id,
                })
                .await?;
            outln!("Forgot #{id}.");
            Ok(())
        }
        MemoryCmd::Share { id, bot } => {
            move_memory(&mut client, bot, id, true).await?;
            outln!("#{id} is now shared with every wot.");
            Ok(())
        }
        MemoryCmd::Unshare { id, bot } => {
            move_memory(&mut client, bot, id, false).await?;
            outln!("#{id} is now private.");
            Ok(())
        }
        MemoryCmd::Dream { bot } => {
            outln!("{}", ui::dim("reading what it has not digested yet…"));
            let ServerMessage::Dreamed { report, .. } =
                client.request(Op::Dream { bot: BotId(bot) }).await?
            else {
                bail!("unexpected reply from the daemon");
            };
            if report.digested == 0 && report.rejected == 0 {
                outln!("Nothing new to learn.");
            } else {
                outln!(
                    "+{} memories, {} superseded, {} forgotten · read {} messages{}{}",
                    report.added,
                    report.superseded,
                    report.forgotten,
                    report.digested,
                    if report.skills_changed > 0 {
                        format!(" · {} skills learned (`wot skills`)", report.skills_changed)
                    } else {
                        String::new()
                    },
                    if report.rejected > 0 {
                        format!(" · {} proposals rejected", report.rejected)
                    } else {
                        String::new()
                    }
                );
            }
            Ok(())
        }
    }
}

async fn move_memory(
    client: &mut wot_client::Client,
    bot: String,
    id: i64,
    shared: bool,
) -> Result<()> {
    client
        .request(Op::MoveMemory {
            bot: BotId(bot),
            id,
            shared,
        })
        .await?;
    Ok(())
}

async fn show(
    client: &mut wot_client::Client,
    bot: &str,
    query: Option<String>,
    history: bool,
) -> Result<()> {
    let ServerMessage::Memory {
        blocks,
        facts,
        history: past,
        stats,
        ..
    } = client
        .request(Op::ListMemory {
            bot: BotId(bot.to_owned()),
            query: query.clone(),
        })
        .await?
    else {
        bail!("unexpected reply from the daemon");
    };

    outln!(
        "{}  {}",
        ui::bold(&format!("@{bot}")),
        ui::dim(&format!(
            "{} memories · {} superseded · {} messages indexed · {} not yet digested",
            stats.active, stats.superseded, stats.messages, stats.undigested
        ))
    );

    if query.is_none() {
        for b in &blocks {
            let used = b.text.trim().len();
            outln!(
                "\n{}  {}",
                ui::bold(&format!("{}.md", b.name.to_uppercase())),
                ui::dim(&format!(
                    "{used}/{} bytes{}",
                    b.cap_bytes,
                    if b.shared {
                        " · shared with every wot"
                    } else {
                        ""
                    }
                ))
            );
            if b.text.trim().is_empty() {
                outln!("{}", ui::dim("(empty)"));
            } else {
                outln!("{}", b.text.trim());
            }
        }
    }

    let shown: Vec<&MemoryFact> = facts
        .iter()
        .filter(|f| history || f.superseded_by.is_none())
        .collect();
    outln!(
        "\n{}",
        ui::bold(if query.is_some() {
            "Matching memories"
        } else {
            "Memories"
        })
    );
    if shown.is_empty() {
        outln!("{}", ui::dim("(none)"));
    }
    for f in shown {
        print_fact(f);
    }

    if query.is_some() {
        outln!("\n{}", ui::bold("Past conversations"));
        if past.is_empty() {
            outln!("{}", ui::dim("(none)"));
        }
        for h in &past {
            outln!(
                "{} {}",
                ui::dim(&format!("[{} · {}]", fmt_date(h.ts_ms), h.role)),
                h.text.replace('\n', " ")
            );
        }
    }
    Ok(())
}
