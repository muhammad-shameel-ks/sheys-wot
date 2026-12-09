//! `wot compaction` (settings) and `wot compact` (compact one session now).

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use wot_core::compact::{Method, context_window, supports_images};
use wot_core::settings::SettingsStore;
use wot_protocol::{Op, SessionId};

use crate::{daemon_ctl, ui};

#[derive(Args)]
pub struct CompactionArgs {
    #[command(subcommand)]
    cmd: Option<CompactionCmd>,
}

#[derive(Subcommand)]
enum CompactionCmd {
    /// Turn automatic compaction on
    On,
    /// Turn automatic compaction off
    Off,
    /// How old history is replaced: auto (provider-native → snap on vision models → summary),
    /// summary, or snap (rendered pages, no model call)
    Method {
        #[arg(value_parser = ["auto", "summary", "snap"])]
        method: String,
    },
    /// Context window in tokens (for models whose size is unknown), or `auto`
    Window { tokens: String },
    /// The cheap model that writes summaries and saves memories before compacting (or `auto` = the default model)
    SummaryModel { model: String },
    /// Snap page glyph size: 2 (default, reads reliably) or 1 (denser, small digits get misread)
    SnapScale {
        #[arg(value_parser = ["1", "2"])]
        scale: String,
    },
    /// Say whether the main model accepts images (snap needs it), or `auto`
    Vision {
        #[arg(value_parser = ["on", "off", "auto"])]
        state: String,
    },
}

pub fn compaction(args: CompactionArgs) -> Result<()> {
    let store = SettingsStore::default_location();
    match args.cmd {
        None => {}
        Some(CompactionCmd::On) => store.update_compaction(|c| c.enabled = Some(true))?,
        Some(CompactionCmd::Off) => store.update_compaction(|c| c.enabled = Some(false))?,
        Some(CompactionCmd::Method { method }) => {
            store.update_compaction(|c| c.method = Some(method))?
        }
        Some(CompactionCmd::Window { tokens }) => {
            let n = if tokens == "auto" {
                None
            } else {
                match tokens.parse::<u64>() {
                    Ok(n) if n >= 4_000 => Some(n),
                    _ => bail!("window must be a number of tokens (4000 or more), or `auto`"),
                }
            };
            store.update_compaction(|c| c.window = n)?
        }
        Some(CompactionCmd::SummaryModel { model }) => store.update_compaction(|c| {
            c.summary_model = (model != "auto").then_some(model);
        })?,
        Some(CompactionCmd::SnapScale { scale }) => {
            store.update_compaction(|c| c.snap_scale = scale.parse().ok())?
        }
        Some(CompactionCmd::Vision { state }) => store.update_compaction(|c| {
            c.vision = match state.as_str() {
                "on" => Some(true),
                "off" => Some(false),
                _ => None,
            }
        })?,
    }
    let s = store.load()?;
    let model = s.model_or_fallback();
    let cfg = s.compaction_for(&model);
    outln!("Compaction is {}.", if cfg.enabled { "on" } else { "off" });
    outln!(
        "  method         {} {}",
        cfg.method.as_str(),
        ui::dim(match cfg.method {
            Method::Auto =>
                "(provider-native → snap on vision models → summary; old tool outputs are stubbed first)",
            Method::Summary => "(model-written summary)",
            Method::Snap => "(rendered pages, falls back to summary)",
        })
    );
    outln!(
        "  window         {} tokens for {model}{}",
        cfg.window,
        if s.compaction.as_ref().and_then(|c| c.window).is_some() {
            String::new()
        } else {
            ui::dim(&format!(" (built-in guess {})", context_window(&model)))
        }
    );
    outln!(
        "  triggers at    {} tokens, keeping about {} verbatim",
        cfg.threshold(),
        cfg.keep_recent
    );
    outln!("  summary model  {}", cfg.summary_model);
    outln!("  snap scale     {}x", cfg.snap_scale);
    outln!(
        "  vision         {} {}",
        if cfg.vision { "yes" } else { "no" },
        ui::dim(&format!("(built-in guess: {})", supports_images(&model)))
    );
    Ok(())
}

#[derive(Args)]
pub struct CompactArgs {
    /// Session id (see `wot sessions`)
    session: String,
    /// What the summary should pay particular attention to
    focus: Vec<String>,
}

pub async fn compact(args: CompactArgs) -> Result<()> {
    let mut client = daemon_ctl::connect_or_start().await?;
    let focus = args.focus.join(" ");
    outln!("{}", ui::dim("compacting…"));
    client
        .request(Op::Compact {
            session: SessionId(args.session),
            focus: (!focus.trim().is_empty()).then_some(focus),
        })
        .await?;
    outln!("Done. The session continues from the compacted history.");
    Ok(())
}
