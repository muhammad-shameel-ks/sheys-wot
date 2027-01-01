//! Where sheys-wot keeps things on disk. Every location can be overridden with an
//! environment variable, which the tests and offline demos rely on.

use std::path::PathBuf;

/// The user's home directory (`$HOME`, or `%USERPROFILE%` on Windows).
pub fn home_dir() -> PathBuf {
    #[cfg(windows)]
    let var = "USERPROFILE";
    #[cfg(not(windows))]
    let var = "HOME";
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Windows has no XDG: config lives in `%APPDATA%`, data in `%LOCALAPPDATA%`.
#[cfg(windows)]
fn windows_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(|p| PathBuf::from(p).join("sheys-wot"))
}

fn dir_from(override_var: &str, xdg_var: &str, home_rel: &str) -> PathBuf {
    if let Some(p) = std::env::var_os(override_var).filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = std::env::var_os(xdg_var).filter(|v| !v.is_empty()) {
        return PathBuf::from(p).join("sheys-wot");
    }
    home_dir().join(home_rel).join("sheys-wot")
}

/// `$WOT_CONFIG_DIR`, else `$XDG_CONFIG_HOME/sheys-wot`, else `~/.config/sheys-wot`.
pub fn config_dir() -> PathBuf {
    #[cfg(windows)]
    if std::env::var_os("WOT_CONFIG_DIR").is_none_or(|v| v.is_empty())
        && let Some(d) = windows_dir("APPDATA")
    {
        return d;
    }
    dir_from("WOT_CONFIG_DIR", "XDG_CONFIG_HOME", ".config")
}

/// `$WOT_DATA_DIR`, else `$XDG_DATA_HOME/sheys-wot`, else `~/.local/share/sheys-wot`.
pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    if std::env::var_os("WOT_DATA_DIR").is_none_or(|v| v.is_empty())
        && let Some(d) = windows_dir("LOCALAPPDATA")
    {
        return d;
    }
    dir_from("WOT_DATA_DIR", "XDG_DATA_HOME", ".local/share")
}

/// `$WOT_SOCKET`, else `$XDG_RUNTIME_DIR/sheys-wot/wotd.sock` (Linux), else
/// `<data dir>/wotd.sock`. Unix socket paths are limited to ~100 bytes, so keep it short.
///
/// On Windows the endpoint is a small JSON file instead, `<data dir>\ipc.json`
/// (`{"port": .., "token": ..}`): the daemon listens on a loopback TCP port it picks and the
/// token proves the client can read the user's profile. `$WOT_SOCKET` overrides the file path.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("WOT_SOCKET").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    #[cfg(windows)]
    {
        data_dir().join("ipc.json")
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
            return PathBuf::from(p).join("sheys-wot").join("wotd.sock");
        }
        data_dir().join("wotd.sock")
    }
}

/// The pid file that goes with the endpoint at `socket` (the daemon and the CLI must agree).
pub fn pid_for(socket: &std::path::Path) -> PathBuf {
    socket.with_extension("pid")
}

/// Daemon pid file, next to the socket.
pub fn pid_path() -> PathBuf {
    pid_for(&socket_path())
}

/// `p` canonicalized, even when its tail does not exist yet: the nearest existing ancestor is
/// canonicalized and the rest re-joined. Needed to compare a path that may not exist (the vault
/// directory) with a canonicalized one; on Windows `canonicalize` adds a `\\?\` prefix that a
/// plain path would never match.
pub fn canonical_lenient(p: &std::path::Path) -> PathBuf {
    let mut existing = p.to_path_buf();
    let mut rest = Vec::new();
    while !existing.exists() {
        match existing.file_name() {
            Some(n) => {
                rest.push(n.to_owned());
                existing.pop();
            }
            None => return p.to_path_buf(),
        }
    }
    let mut real = existing.canonicalize().unwrap_or(existing);
    real.extend(rest.iter().rev());
    real
}

/// A canonical path without the `\\?\` prefix Windows' `canonicalize` puts before a drive
/// letter, which `git` does not understand. Unchanged elsewhere.
pub fn plain(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if cfg!(windows) && rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p,
    }
}

/// Daemon log file (stdout/stderr of an auto-started daemon).
pub fn log_path() -> PathBuf {
    data_dir().join("wotd.log")
}

/// Long-term memory database (per-wot namespaces live inside it).
pub fn memory_db_path() -> PathBuf {
    data_dir().join("memory.db")
}

/// The default event-log database.
pub fn db_path() -> PathBuf {
    data_dir().join("wot.db")
}

/// Where every wot lives: `<bots dir>/<name>/AGENTS.md` (also its default workspace).
pub fn bots_dir() -> PathBuf {
    data_dir().join("bots")
}

/// Scratch directories of quick chats: `<chats dir>/<session id>/`.
pub fn chats_dir() -> PathBuf {
    data_dir().join("chats")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_paths_sit_where_expected() {
        assert_eq!(pid_path().extension().and_then(|e| e.to_str()), Some("pid"));
        assert!(log_path().ends_with("wotd.log"));
        assert!(db_path().ends_with("wot.db"));
        assert!(
            bots_dir().ends_with("sheys-wot/bots") || std::env::var_os("WOT_DATA_DIR").is_some()
        );
    }
}
