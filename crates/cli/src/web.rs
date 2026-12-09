//! `wot web`: make sure the daemon is up and open its web UI.

use anyhow::Result;
use clap::Args;

use crate::{daemon_ctl, ui};

#[derive(Args)]
pub struct WebArgs {
    /// Only print the address; don't open a browser
    #[arg(long)]
    no_open: bool,
}

/// Where `wotd` serves the web UI (`WOT_WEB` overrides the default).
fn url() -> String {
    let addr = std::env::var("WOT_WEB")
        .ok()
        .filter(|a| !a.is_empty() && a != "off")
        .unwrap_or_else(|| "127.0.0.1:7777".to_owned());
    format!("http://{addr}")
}

pub async fn web(args: WebArgs) -> Result<()> {
    drop(daemon_ctl::connect_or_start().await?);
    let url = url();
    outln!("{}", ui::bold(&url));
    if !args.no_open {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if std::process::Command::new(opener)
            .arg(&url)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_err()
        {
            outln!(
                "{}",
                ui::dim("(could not open a browser; open the address yourself)")
            );
        }
    }
    Ok(())
}
