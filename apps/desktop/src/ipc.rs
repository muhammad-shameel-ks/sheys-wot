//! How the desktop reaches `wotd`: the local transport, the directories it shares with the daemon,
//! and, when the daemon is not there yet, installing and starting it.
//!
//! Mirrors `wot-core::paths` and `wot-client` on purpose: the UI process links none of the wot
//! crates (and no async runtime), so the few lines that matter are repeated here.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
pub use std::net::TcpStream as Stream;
/// Unix: the daemon's Unix socket. Windows: a loopback TCP connection to the port named in the
/// daemon's endpoint file.
#[cfg(unix)]
pub use std::os::unix::net::UnixStream as Stream;

/// Two connected ends, so tests can stand in for the daemon on every platform.
#[cfg(test)]
pub fn stream_pair() -> (Stream, Stream) {
    #[cfg(unix)]
    return Stream::pair().unwrap();
    #[cfg(windows)]
    {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mine = Stream::connect(listener.local_addr().unwrap()).unwrap();
        (mine, listener.accept().unwrap().0)
    }
}

const INSTALL_BASE: &str = "https://raw.githubusercontent.com/muhammad-shameel-ks/sheys-wot/main";

pub fn home_dir() -> PathBuf {
    #[cfg(windows)]
    let var = "USERPROFILE";
    #[cfg(not(windows))]
    let var = "HOME";
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn non_empty(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `$WOT_CONFIG_DIR`, else `%APPDATA%\sheys-wot` (Windows) / `$XDG_CONFIG_HOME/sheys-wot` /
/// `~/.config/sheys-wot`.
pub fn config_dir() -> PathBuf {
    if let Some(p) = non_empty("WOT_CONFIG_DIR") {
        return p;
    }
    #[cfg(windows)]
    if let Some(p) = non_empty("APPDATA") {
        return p.join("sheys-wot");
    }
    if let Some(p) = non_empty("XDG_CONFIG_HOME") {
        return p.join("sheys-wot");
    }
    home_dir().join(".config").join("sheys-wot")
}

/// `$WOT_DATA_DIR`, else `%LOCALAPPDATA%\sheys-wot` (Windows) / `$XDG_DATA_HOME/sheys-wot` /
/// `~/.local/share/sheys-wot`.
pub fn data_dir() -> PathBuf {
    if let Some(p) = non_empty("WOT_DATA_DIR") {
        return p;
    }
    #[cfg(windows)]
    if let Some(p) = non_empty("LOCALAPPDATA") {
        return p.join("sheys-wot");
    }
    if let Some(p) = non_empty("XDG_DATA_HOME") {
        return p.join("sheys-wot");
    }
    home_dir().join(".local/share").join("sheys-wot")
}

/// The daemon's endpoint: `$WOT_SOCKET`, else (Unix) `$XDG_RUNTIME_DIR/sheys-wot/wotd.sock` or
/// `<data>/wotd.sock`, else (Windows) the endpoint file `<data>\ipc.json`.
pub fn socket_path() -> PathBuf {
    if let Some(p) = non_empty("WOT_SOCKET") {
        return p;
    }
    #[cfg(windows)]
    {
        data_dir().join("ipc.json")
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = non_empty("XDG_RUNTIME_DIR") {
            return p.join("sheys-wot").join("wotd.sock");
        }
        data_dir().join("wotd.sock")
    }
}

/// Connect to the daemon at `path`. Returns the stream and the token its `Hello` must carry
/// (Windows only).
#[cfg(unix)]
pub fn connect(path: &Path) -> io::Result<(Stream, Option<String>)> {
    Ok((Stream::connect(path)?, None))
}

#[cfg(windows)]
pub fn connect(path: &Path) -> io::Result<(Stream, Option<String>)> {
    let raw = std::fs::read(path)?;
    let v: serde_json::Value = serde_json::from_slice(&raw).map_err(io::Error::other)?;
    let port = v
        .get("port")
        .and_then(serde_json::Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .ok_or_else(|| io::Error::other("endpoint file has no port"))?;
    let token = v
        .get("token")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let stream = Stream::connect(("127.0.0.1", port))?;
    let _ = stream.set_nodelay(true);
    Ok((stream, token))
}

// ------------------------------------------------------------------ finding / starting wotd

/// Where the installers put `wot` and `wotd`.
pub fn bin_dir() -> PathBuf {
    #[cfg(windows)]
    {
        non_empty("LOCALAPPDATA")
            .unwrap_or_else(|| home_dir().join("AppData").join("Local"))
            .join("wot")
            .join("bin")
    }
    #[cfg(not(windows))]
    {
        home_dir().join(".local").join("bin")
    }
}

const WOTD: &str = if cfg!(windows) { "wotd.exe" } else { "wotd" };

/// `wotd` next to this executable, in the installer's directory, or on `PATH`.
pub fn find_wotd() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        dirs.push(dir);
    }
    dirs.push(bin_dir());
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join(WOTD)).find(|p| p.is_file())
}

/// Start `wotd` detached, logging to `<data>/wotd.log`.
pub fn spawn_wotd(wotd: &Path) -> io::Result<()> {
    spawn_in(wotd, &data_dir())
}

fn spawn_in(wotd: &Path, dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("wotd.log"))?;
    let mut cmd = Command::new(wotd);
    cmd.stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0); // outlive this window
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW. Not DETACHED_PROCESS: with no console at all,
        // every command the daemon runs (bash, git, agent CLIs) would open a window of its own.
        cmd.creation_flags(0x0000_0200 | 0x0800_0000);
    }
    cmd.spawn().map(|_| ())
}

/// Install `wot` + `wotd` with the same script users run by hand (checksum-verified, no admin
/// rights), pinned to this app's version so the daemon speaks the app's protocol.
pub fn install_wot() -> Result<(), String> {
    let version = env!("CARGO_PKG_VERSION");
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("powershell.exe");
        c.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &format!("irm {INSTALL_BASE}/install.ps1 | iex"),
        ]);
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("sh");
        // Download first, run second: `curl | sh` would report success when curl is missing.
        c.arg("-c").arg(format!(
            "set -e; t=$(mktemp); curl -fsSL -o \"$t\" {INSTALL_BASE}/install.sh; sh \"$t\"; rm -f \"$t\""
        ));
        c
    };
    let out = cmd
        .env("WOT_VERSION", version)
        .env("NO_COLOR", "1")
        .env("WOT_NO_SETUP_HINT", "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run the installer: {e}"))?;
    if out.status.success() && find_wotd().is_some() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(if out.stderr.is_empty() {
        &out.stdout
    } else {
        &out.stderr
    });
    let tail: Vec<&str> = text.lines().rev().take(4).collect();
    Err(tail
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn spawn_in_starts_the_binary_detached_and_logs_its_output() {
        let d = std::env::temp_dir().join(format!("wot-ipc-spawn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let fake = d.join("wotd");
        std::fs::write(&fake, "#!/bin/sh\necho started-$$\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let data = d.join("data");
        spawn_in(&fake, &data).unwrap();

        let log = data.join("wotd.log");
        let mut text = String::new();
        for _ in 0..50 {
            text = std::fs::read_to_string(&log).unwrap_or_default();
            if !text.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(text.starts_with("started-"), "log was {text:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn spawn_in_reports_a_missing_binary() {
        let d = std::env::temp_dir().join(format!("wot-ipc-missing-{}", std::process::id()));
        assert!(spawn_in(&d.join("nope"), &d.join("data")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
