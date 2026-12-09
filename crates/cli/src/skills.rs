//! `wot skills`: see what a wot has taught itself, undo a change, share a skill with every wot.

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use wot_core::memory::fmt_date;
use wot_protocol::{BotId, Op, ServerMessage, SkillChange, SkillInfo};

use crate::{daemon_ctl, ui};

#[derive(Args)]
pub struct SkillsArgs {
    #[command(subcommand)]
    cmd: Option<SkillsCmd>,
}

#[derive(Subcommand)]
enum SkillsCmd {
    /// List the wot's skills and its recent changes (the default)
    List {
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Print a skill, or a change with its diff (`#3`)
    Show {
        /// A skill name, or `#<id>` for a change
        target: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Undo a change: restores what it replaced, or removes a skill it created
    Revert {
        id: i64,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Share a private skill with every wot
    Share {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Make a shared skill private to one wot again
    Unshare {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Lock a skill so wots and background passes cannot change or archive it
    Pin {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Let wots change a pinned skill again
    Unpin {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Run housekeeping now: archive long-unused skills, undo background edits that hurt
    Tidy {
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
    /// Remove a skill (kept on disk under skills/.removed/)
    Delete {
        name: String,
        #[arg(short, long, default_value = "default")]
        bot: String,
    },
}

async fn pin(
    client: &mut wot_client::Client,
    bot: String,
    name: String,
    pinned: bool,
) -> Result<()> {
    client
        .request(Op::PinSkill {
            bot: BotId(bot),
            name,
            pinned,
        })
        .await?;
    Ok(())
}

async fn fetch(
    client: &mut wot_client::Client,
    bot: &str,
) -> Result<(Vec<SkillInfo>, Vec<SkillChange>)> {
    let ServerMessage::Skills {
        skills, changes, ..
    } = client
        .request(Op::ListSkills {
            bot: BotId(bot.to_owned()),
        })
        .await?
    else {
        bail!("unexpected reply from the daemon");
    };
    Ok((skills, changes))
}

fn print_diff(diff: &str) {
    for line in diff.lines() {
        match line.chars().next() {
            Some('+') => outln!("{}", ui::green(line)),
            Some('-') => outln!("{}", ui::red(line)),
            _ => outln!("{}", ui::dim(line)),
        }
    }
}

fn who(c: &SkillChange) -> String {
    let by = match c.source.as_deref() {
        Some("dream") => "dream".to_owned(),
        _ => format!("@{}", c.bot),
    };
    format!(
        "{by}{}",
        if c.scope == "shared" {
            " · shared"
        } else {
            ""
        }
    )
}

pub async fn skills(args: SkillsArgs) -> Result<()> {
    let mut client = daemon_ctl::connect_or_start().await?;
    let cmd = args.cmd.unwrap_or(SkillsCmd::List {
        bot: "default".into(),
    });
    match cmd {
        SkillsCmd::List { bot } => {
            let (skills, changes) = fetch(&mut client, &bot).await?;
            outln!("{}", ui::bold(&format!("@{bot} skills")));
            if skills.is_empty() {
                outln!(
                    "{}",
                    ui::dim("(none yet; the wot writes them as it learns)")
                );
            }
            for s in &skills {
                let rated = s.wins + s.fails;
                outln!(
                    "{}{} — {}  {}",
                    ui::bold(&s.name),
                    if s.scope == "shared" {
                        ui::dim(" (shared)")
                    } else {
                        String::new()
                    },
                    s.description,
                    ui::dim(&if s.loads == 0 {
                        "unused".to_owned()
                    } else if rated == 0 {
                        format!("used {}×", s.loads)
                    } else {
                        format!("used {}× · {}/{} good", s.loads, s.wins, rated)
                    })
                );
            }
            if !changes.is_empty() {
                outln!("\n{}", ui::bold("Recent changes"));
                for c in changes.iter().take(12) {
                    outln!(
                        "{} {} {}  {}{}",
                        ui::dim(&format!("#{:<3}", c.id)),
                        c.kind,
                        ui::bold(&c.name),
                        ui::dim(&format!("{} · {}", who(c), fmt_date(c.created_at_ms))),
                        if c.reverted {
                            ui::dim("  (reverted)")
                        } else {
                            String::new()
                        }
                    );
                }
                outln!(
                    "{}",
                    ui::dim(
                        "`wot skills show #<id>` shows the diff; `wot skills revert <id>` undoes it"
                    )
                );
            }
            Ok(())
        }
        SkillsCmd::Show { target, bot } => {
            let (skills, changes) = fetch(&mut client, &bot).await?;
            if let Some(id) = target.strip_prefix('#') {
                let id: i64 = id.parse()?;
                let Some(c) = changes.iter().find(|c| c.id == id) else {
                    bail!("no change #{id}");
                };
                outln!(
                    "{}  {}{}",
                    ui::bold(&format!("#{} {} {}", c.id, c.kind, c.name)),
                    ui::dim(&format!("{} · {}", who(c), fmt_date(c.created_at_ms))),
                    if c.reverted {
                        ui::dim("  (reverted)")
                    } else {
                        String::new()
                    }
                );
                outln!("{}", c.description);
                outln!("{} {}", ui::dim("why:"), c.reason);
                if c.diff.is_empty() {
                    outln!("\n{}", c.body);
                } else {
                    outln!();
                    print_diff(&c.diff);
                }
                return Ok(());
            }
            let Some(s) = skills.iter().find(|s| s.name == target) else {
                bail!("no skill named '{target}'");
            };
            outln!("{}\n{}\n\n{}", ui::bold(&s.name), s.description, s.body);
            if let Some(n) = &s.last_note {
                outln!("\n{} {n}", ui::dim("last note:"));
            }
            Ok(())
        }
        SkillsCmd::Revert { id, bot } => {
            client
                .request(Op::RevertSkillChange {
                    bot: BotId(bot),
                    id,
                })
                .await?;
            outln!("Reverted #{id}.");
            Ok(())
        }
        SkillsCmd::Share { name, bot } => {
            client
                .request(Op::MoveSkill {
                    bot: BotId(bot),
                    name: name.clone(),
                    shared: true,
                })
                .await?;
            outln!("'{name}' is now shared with every wot.");
            Ok(())
        }
        SkillsCmd::Unshare { name, bot } => {
            client
                .request(Op::MoveSkill {
                    bot: BotId(bot.clone()),
                    name: name.clone(),
                    shared: false,
                })
                .await?;
            outln!("'{name}' is now private to @{bot}.");
            Ok(())
        }
        SkillsCmd::Pin { name, bot } => {
            pin(&mut client, bot, name.clone(), true).await?;
            outln!("'{name}' is pinned: nobody changes it but you.");
            Ok(())
        }
        SkillsCmd::Unpin { name, bot } => {
            pin(&mut client, bot, name.clone(), false).await?;
            outln!("'{name}' is unpinned.");
            Ok(())
        }
        SkillsCmd::Tidy { bot } => {
            let ServerMessage::Tidied {
                stale,
                archived,
                reverted,
                ..
            } = client.request(Op::TidySkills { bot: BotId(bot) }).await?
            else {
                bail!("unexpected reply from the daemon");
            };
            outln!(
                "{stale} stale (hidden from the prompt), {} archived{}, {} background edits undone{}",
                archived.len(),
                if archived.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", archived.join(", "))
                },
                reverted.len(),
                if reverted.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", reverted.join(", "))
                },
            );
            Ok(())
        }
        SkillsCmd::Delete { name, bot } => {
            client
                .request(Op::DeleteSkill {
                    bot: BotId(bot),
                    name: name.clone(),
                })
                .await?;
            outln!("Removed '{name}'.");
            Ok(())
        }
    }
}
