//! `wot remote`, `wot pair`, `wot devices`: access from paired phones through the user's own tunnel.

use anyhow::{Result, anyhow, bail};
use clap::{Args, Subcommand};
use qrcodegen::{QrCode, QrCodeEcc};
use wot_protocol::{DeviceInfo, Op, RemoteInfo, ServerMessage};

use crate::{daemon_ctl, ui};

#[derive(Args)]
pub struct RemoteArgs {
    #[command(subcommand)]
    cmd: Option<RemoteCmd>,
}

#[derive(Subcommand)]
enum RemoteCmd {
    /// Show whether it is on and which phones are paired (the default)
    Status,
    /// Turn it on. Your tunnel must forward the address to the local port this prints
    On {
        /// Public address of your tunnel, e.g. wss://wot.example.com (kept for next time)
        url: Option<String>,
        /// Local port for the tunnel to forward to (default 6769)
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
    },
    /// Check that the public address reaches this computer
    Check,
    /// Turn it off and disconnect every phone (they stay paired)
    Off,
}

#[derive(Args)]
pub struct DevicesArgs {
    #[command(subcommand)]
    cmd: Option<DevicesCmd>,
}

#[derive(Subcommand)]
enum DevicesCmd {
    /// List paired phones (the default)
    List,
    /// Unpair a phone, by id or name, and disconnect it now
    #[command(visible_alias = "rm")]
    Revoke { phone: String },
}

async fn ask(op: Op) -> Result<RemoteInfo> {
    let mut client = daemon_ctl::connect_or_start().await?;
    match client.request(op).await? {
        ServerMessage::Remote { remote, .. } => Ok(remote),
        _ => bail!("unexpected reply from the daemon"),
    }
}

pub async fn remote(args: RemoteArgs) -> Result<()> {
    let info = match args.cmd.unwrap_or(RemoteCmd::Status) {
        RemoteCmd::Status => ask(Op::GetRemote).await?,
        RemoteCmd::On { url, port } => {
            let enabled = true;
            ask(Op::SetRemote { enabled, url, port }).await?
        }
        RemoteCmd::Check => {
            let mut client = daemon_ctl::connect_or_start().await?;
            return match client.request(Op::CheckRemote).await? {
                ServerMessage::RemoteCheck {
                    ok: true, message, ..
                } => {
                    outln!("{}", ui::green(&message));
                    Ok(())
                }
                ServerMessage::RemoteCheck { message, .. } => bail!("{message}"),
                _ => bail!("unexpected reply from the daemon"),
            };
        }
        RemoteCmd::Off => {
            ask(Op::SetRemote {
                enabled: false,
                url: None,
                port: None,
            })
            .await?
        }
    };
    if !info.enabled {
        outln!("remote access is off");
        return Ok(());
    }
    if !info.listening {
        outln!(
            "{}",
            ui::red(&format!(
                "remote access is on, but port {} could not be opened; try `wot remote on --port <other>`",
                info.port
            ))
        );
        return Ok(());
    }
    let url = info.url.as_deref().unwrap_or("?");
    outln!("remote access is {} at {}", ui::green("on"), ui::bold(url));
    outln!(
        "your tunnel must forward it to {}",
        ui::bold(&format!("http://localhost:{}", info.port))
    );
    if info.devices.is_empty() {
        outln!("{}", ui::dim("no phones yet: run `wot pair`"));
    } else {
        list(&info.devices);
    }
    Ok(())
}

pub async fn pair() -> Result<()> {
    show_code(None).await
}

/// Print a new pairing code, or the one a wot asked for (`request`).
pub async fn show_code(request: Option<String>) -> Result<()> {
    let mut client = daemon_ctl::connect_or_start().await?;
    let link = match client.request(Op::PairDevice { request }).await {
        Ok(ServerMessage::Pairing { link, .. }) => link,
        Ok(_) => bail!("unexpected reply from the daemon"),
        Err(e) => bail!("{e} (`wot remote on <address>`)"),
    };
    outln!("{}", qr(&link)?);
    outln!("{link}");
    outln!(
        "{}",
        ui::dim("Works once, for 10 minutes. Anyone who has it can pair, so don't share it.")
    );
    Ok(())
}

pub async fn devices(args: DevicesArgs) -> Result<()> {
    let devices = ask(Op::GetRemote).await?.devices;
    match args.cmd.unwrap_or(DevicesCmd::List) {
        DevicesCmd::List if devices.is_empty() => outln!("no paired phones"),
        DevicesCmd::List => list(&devices),
        DevicesCmd::Revoke { phone } => {
            let d = find(&devices, &phone)?;
            ask(Op::RevokeDevice { id: d.id.clone() }).await?;
            outln!("unpaired {} ({})", d.name, d.id);
        }
    }
    Ok(())
}

fn find<'a>(devices: &'a [DeviceInfo], phone: &str) -> Result<&'a DeviceInfo> {
    if let Some(d) = devices.iter().find(|d| d.id == phone) {
        return Ok(d);
    }
    let mut named = devices
        .iter()
        .filter(|d| d.name.eq_ignore_ascii_case(phone));
    let first = named
        .next()
        .ok_or_else(|| anyhow!("no paired phone {phone:?}"))?;
    if named.next().is_some() {
        bail!("more than one phone is called {phone:?}; use its id");
    }
    Ok(first)
}

fn list(devices: &[DeviceInfo]) {
    for d in devices {
        let seen = if d.connected {
            ui::green("connected")
        } else {
            ui::dim(&d.last_seen_ms.map_or("never connected".into(), ago))
        };
        outln!("{}  {}  {seen}", d.id, d.name);
    }
}

fn ago(ms: i64) -> String {
    let minutes = (wot_core::memory::now_ms() - ms).max(0) / 60_000;
    match minutes {
        0 => "last seen just now".into(),
        1..=59 => format!("last seen {minutes} min ago"),
        60..=1439 => format!("last seen {} h ago", minutes / 60),
        _ => format!("last seen {} days ago", minutes / 1440),
    }
}

/// Two rows per line of text, always dark on light so it scans in any terminal theme.
fn qr(text: &str) -> Result<String> {
    const QUIET: i32 = 2;
    let code = QrCode::encode_text(text, QrCodeEcc::Low)
        .map_err(|_| anyhow!("the address is too long for a QR code"))?;
    let edge = code.size() + QUIET;
    let mut out = String::new();
    for y in (-QUIET..edge).step_by(2) {
        out.push_str("\x1b[30;107m");
        for x in -QUIET..edge {
            out.push(match (code.get_module(x, y), code.get_module(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push_str("\x1b[0m\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str) -> DeviceInfo {
        DeviceInfo {
            id: id.into(),
            name: name.into(),
            paired_at_ms: 0,
            last_seen_ms: None,
            connected: false,
        }
    }

    #[test]
    fn phones_are_found_by_id_or_unambiguous_name() {
        let all = [
            device("a1", "Pixel"),
            device("b2", "iPhone"),
            device("c3", "Pixel"),
        ];
        assert_eq!(find(&all, "c3").unwrap().id, "c3");
        assert_eq!(find(&all, "iphone").unwrap().id, "b2");
        assert!(find(&all, "pixel").is_err());
        assert!(find(&all, "x").is_err());
    }

    #[test]
    fn qr_is_square() {
        let text = qr("wot://pair?k=abc&c=def&u=wss://wot.example.com/remote").unwrap();
        let rows: Vec<_> = text.lines().collect();
        let width = rows[0].chars().filter(|c| "█▀▄ ".contains(*c)).count();
        assert_eq!(rows.len(), width.div_ceil(2));
    }
}
