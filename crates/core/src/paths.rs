//! Where sheys-wot keeps things on disk. Every location can be overridden with an
//! environment variable, which the tests and offline demos rely on.

use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn dir_from(override_var: &str, xdg_var: &str, home_rel: &str) -> PathBuf {
    if let Some(p) = std::env::var_os(override_var).filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = std::env::var_os(xdg_var).filter(|v| !v.is_empty()) {
        return PathBuf::from(p).join("sheys-wot");
    }
    home().join(home_rel).join("sheys-wot")
}

/// `$WOT_CONFIG_DIR`, else `$XDG_CONFIG_HOME/sheys-wot`, else `~/.config/sheys-wot`.
pub fn config_dir() -> PathBuf {
    dir_from("WOT_CONFIG_DIR", "XDG_CONFIG_HOME", ".config")
}

/// `$WOT_DATA_DIR`, else `$XDG_DATA_HOME/sheys-wot`, else `~/.local/share/sheys-wot`.
pub fn data_dir() -> PathBuf {
    dir_from("WOT_DATA_DIR", "XDG_DATA_HOME", ".local/share")
}

/// `$WOT_SOCKET`, else `$XDG_RUNTIME_DIR/sheys-wot/wotd.sock` (Linux), else
/// `<data dir>/wotd.sock`. Unix socket paths are limited to ~100 bytes, so keep it short.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("WOT_SOCKET").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(p).join("sheys-wot").join("wotd.sock");
    }
    data_dir().join("wotd.sock")
}

/// Daemon pid file, next to the socket.
pub fn pid_path() -> PathBuf {
    socket_path().with_extension("pid")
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
