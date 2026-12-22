//! The `PATH` the user has in their terminal.
//!
//! A daemon started by a desktop app (or launchd/systemd) inherits only the system directories,
//! so `claude`, `opencode`, `node`, ... look "not installed" although they work in every
//! terminal. When the inherited `PATH` is that bare one, the user's login shell is asked once for
//! the real one; well-known per-user install directories are added either way.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

const START: &str = "__WOT_PATH_START__";
const END: &str = "__WOT_PATH_END__";
#[cfg(unix)]
const SHELL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Directories a bare (non-terminal) environment has. Nothing here was put there by the user.
const SYSTEM_DIRS: &[&str] = &[
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/usr/games",
    "/usr/local/games",
    "/snap/bin",
];

/// Where agent CLIs and their runtimes usually land, relative to home.
const HOME_DIRS: &[&str] = &[
    ".local/bin",
    ".opencode/bin",
    ".claude/local",
    ".bun/bin",
    ".cargo/bin",
    ".npm-global/bin",
    ".volta/bin",
    ".local/share/mise/shims",
    ".asdf/shims",
];

const GLOBAL_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];

static CACHED: Mutex<Option<OsString>> = Mutex::new(None);

/// The user's `PATH`, resolved on first use and cached. The first call may block for a login
/// shell start; the daemon warms it at startup.
pub fn user_path() -> OsString {
    let mut cached = CACHED.lock().unwrap_or_else(PoisonError::into_inner);
    cached.get_or_insert_with(|| resolve(false)).clone()
}

/// Resolve again, always asking the login shell (an explicit "Rescan" after installing a CLI).
pub fn refresh() {
    let fresh = resolve(true);
    *CACHED.lock().unwrap_or_else(PoisonError::into_inner) = Some(fresh);
}

/// The executable `name` on the user's `PATH`.
pub fn find(name: &str) -> Option<PathBuf> {
    find_in(name, &user_path())
}

fn find_in(name: &str, path: &OsStr) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|ext| format!("{name}.{ext}"))
            .collect()
    } else {
        vec![name.to_owned()]
    };
    std::env::split_paths(path)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| is_executable(p))
}

/// A file this user may be able to run.
pub fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

fn resolve(ask_shell: bool) -> OsString {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let shell = if ask_shell || is_bare(&inherited) {
        login_shell_path()
    } else {
        None
    };
    merge(
        shell.as_deref(),
        &inherited,
        Some(&crate::paths::home_dir()),
    )
}

fn is_bare(path: &OsStr) -> bool {
    std::env::split_paths(path)
        .all(|d| d.as_os_str().is_empty() || SYSTEM_DIRS.iter().any(|s| d == Path::new(s)))
}

/// Shell directories first (the user's own order), then the inherited ones, then well-known
/// install directories that exist.
fn merge(shell: Option<&str>, inherited: &OsStr, home: Option<&Path>) -> OsString {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |dir: PathBuf| {
        if dir.is_absolute() && !out.contains(&dir) {
            out.push(dir);
        }
    };
    if let Some(shell) = shell {
        std::env::split_paths(shell).for_each(&mut push);
    }
    std::env::split_paths(inherited).for_each(&mut push);
    if cfg!(unix) {
        let home_dirs = home
            .into_iter()
            .flat_map(|h| HOME_DIRS.iter().map(move |d| h.join(d)));
        home_dirs
            .chain(GLOBAL_DIRS.iter().map(PathBuf::from))
            .filter(|d| d.is_dir())
            .for_each(&mut push);
    }
    std::env::join_paths(out).unwrap_or_else(|_| inherited.to_owned())
}

fn between_markers(out: &str) -> Option<&str> {
    let (_, rest) = out.rsplit_once(START)?;
    let (path, _) = rest.split_once(END)?;
    (!path.trim().is_empty()).then(|| path.trim())
}

#[cfg(not(unix))]
fn login_shell_path() -> Option<String> {
    None
}

/// Ask `$SHELL` as an interactive login shell, so both profile and rc files count. Markers
/// separate the answer from whatever those files print.
#[cfg(unix)]
fn login_shell_path() -> Option<String> {
    let default = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/bash"
    };
    let shell = std::env::var_os("SHELL")
        .filter(|s| is_executable(Path::new(s)))
        .unwrap_or_else(|| default.into());
    shell_path(&shell)
}

#[cfg(unix)]
fn shell_path(shell: &OsStr) -> Option<String> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let mut child = Command::new(shell)
        .arg("-ilc")
        .arg(format!("printf '{START}%s{END}' \"$PATH\""))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    // Read until the end marker, not EOF: an rc file may leave a daemon holding the pipe.
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
            if let Some(path) = between_markers(&String::from_utf8_lossy(&out)) {
                let _ = tx.send(path.to_owned());
                break;
            }
        }
    });
    let found = rx.recv_timeout(SHELL_TIMEOUT).ok();
    let _ = child.kill();
    let _ = child.wait();
    found
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn only_a_bare_path_needs_the_shell() {
        assert!(is_bare(OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin")));
        assert!(is_bare(OsStr::new("")));
        assert!(!is_bare(OsStr::new("/usr/bin:/opt/homebrew/bin")));
    }

    #[test]
    fn shell_order_wins_and_known_dirs_are_added_when_present() {
        let home = TempDir::new();
        std::fs::create_dir_all(home.path().join(".opencode/bin")).unwrap();
        let out = merge(
            Some("/u/tools:/usr/bin"),
            OsStr::new("/usr/bin:/bin"),
            Some(home.path()),
        );
        let dirs: Vec<PathBuf> = std::env::split_paths(&out).collect();
        assert_eq!(
            dirs[..3],
            ["/u/tools", "/usr/bin", "/bin"].map(PathBuf::from)
        );
        assert!(dirs.contains(&home.path().join(".opencode/bin")));
        assert!(!dirs.contains(&home.path().join(".bun/bin")));
    }

    #[test]
    fn shell_answer_survives_noisy_rc_files_and_failures() {
        let d = TempDir::new();
        // Runs the real `-ilc` command string with its own PATH, after printing a banner.
        let noisy = script(
            d.path(),
            "noisy",
            "echo 'Welcome!'\nPATH=/from/rc:/bin; export PATH\neval \"$2\"\necho bye",
        );
        assert_eq!(
            shell_path(noisy.as_os_str()).as_deref(),
            Some("/from/rc:/bin")
        );
        let broken = script(d.path(), "broken", "exit 3");
        assert_eq!(shell_path(broken.as_os_str()), None);
        assert_eq!(shell_path(OsStr::new("/nope/sh")), None);
    }

    #[test]
    fn find_skips_files_that_are_not_executable() {
        let (a, b) = (TempDir::new(), TempDir::new());
        std::fs::write(a.path().join("tool"), "x").unwrap();
        let good = script(b.path(), "tool", "true");
        let path = std::env::join_paths([a.path(), b.path()]).unwrap();
        assert_eq!(find_in("tool", &path), Some(good));
        assert_eq!(find_in("missing", &path), None);
    }
}
