//! The wot system's own internals are off limits to every wot, in every approval mode: the
//! daemon's data folder (event log, memory db, vault, logs, other wots' folders), its config
//! folder, its socket, its local web API and the `wot`/`wotd` command line. A wot changes
//! wots, sessions, settings and memory only through the tools it is given; when no tool offers
//! something, the answer is "I can't do that from here", not a hunt for a back door.
//!
//! The file tools enforce this exactly (resolved paths). For `bash` it is a tripwire over the
//! command text, not a sandbox: it catches the obvious routes (paths into those folders, `..`
//! out of the workspace into them, `wot`/`wotd` in command position, the daemon's web port) and
//! turns them into one clear refusal before any approval card or guardian review, so the model
//! learns early and the stuck guard can count it.

use std::path::{Component, Path, PathBuf};

/// Every refusal starts with this, so the stuck guard can recognize it.
pub const OFF_LIMITS: &str = "off limits:";

/// The refusal text the model sees.
pub fn refusal(what: &str) -> String {
    format!(
        "{OFF_LIMITS} {what}. That is the wot system's own internals (its data, settings and \
         controls), which no wot may read or change directly, even to do what the user asked. \
         Do not look for another way in. Tell the user plainly that you can't do this from here."
    )
}

pub struct Internals {
    /// Off-limits folders, each raw and canonical.
    roots: Vec<PathBuf>,
    home: PathBuf,
    socket: String,
    web_port: String,
}

fn lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn forms(p: &Path) -> Vec<PathBuf> {
    let raw = lexical(p);
    let mut v = vec![raw.clone()];
    if let Ok(c) = raw.canonicalize()
        && c != raw
    {
        v.push(c);
    }
    v
}

impl Internals {
    /// The live locations (honours `WOT_DATA_DIR`, `WOT_CONFIG_DIR`, `WOT_SOCKET`, `WOT_WEB`).
    pub fn current() -> Self {
        let socket = crate::paths::socket_path();
        // `$XDG_RUNTIME_DIR/sheys-wot/` is ours; a custom `WOT_SOCKET` file is just the file.
        let sock_root = match socket.parent() {
            Some(d) if d.file_name().is_some_and(|n| n == "sheys-wot") => d.to_path_buf(),
            _ => socket.clone(),
        };
        let web_port = std::env::var("WOT_WEB")
            .ok()
            .and_then(|w| w.rsplit_once(':').map(|(_, p)| p.to_owned()))
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "7777".into());
        Self::new(
            &[
                crate::paths::data_dir(),
                crate::paths::config_dir(),
                sock_root,
            ],
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default(),
            socket.to_string_lossy().into_owned(),
            web_port,
        )
    }

    fn new(roots: &[PathBuf], home: PathBuf, socket: String, web_port: String) -> Self {
        let mut all: Vec<PathBuf> = Vec::new();
        for r in roots {
            for f in forms(r) {
                if !all.contains(&f) {
                    all.push(f);
                }
            }
        }
        Self {
            roots: all,
            home,
            socket,
            web_port,
        }
    }

    fn under_root(&self, p: &Path) -> bool {
        self.roots.iter().any(|r| p.starts_with(r))
    }

    /// Is `path` (absolute) internal for a wot working in `workspace`? A workspace that itself
    /// lives in the data folder (`bots/<name>`, `chats/<id>`) stays the wot's own.
    pub fn path_blocked(&self, path: &Path, workspace: &Path) -> bool {
        let p = forms(path);
        if !p.iter().any(|f| self.under_root(f)) {
            return false;
        }
        let ws = forms(workspace);
        let own = ws.iter().any(|w| self.under_root(w))
            && p.iter().any(|f| ws.iter().any(|w| f.starts_with(w)));
        !own
    }

    fn expand(&self, piece: &str) -> Option<PathBuf> {
        for pre in ["~", "$HOME", "${HOME}"] {
            if piece == pre {
                return Some(self.home.clone());
            }
            if let Some(rest) = piece.strip_prefix(pre).and_then(|r| r.strip_prefix('/')) {
                return Some(self.home.join(rest));
            }
        }
        piece.starts_with('/').then(|| PathBuf::from(piece))
    }

    fn piece_blocked(&self, piece: &str, workspace: &Path) -> bool {
        if piece.is_empty() {
            return false;
        }
        if let Some(abs) = self.expand(piece) {
            return self.path_blocked(&abs, workspace);
        }
        // Relative: from the workspace (catches `../..`), and from home (after a `cd ~`).
        self.path_blocked(&workspace.join(piece), workspace)
            || self.path_blocked(&self.home.join(piece), workspace)
    }

    /// Why this `bash` command reaches into the internals, if it does.
    pub fn bash_blocked(&self, command: &str, workspace: &Path) -> Option<String> {
        let segs = segments(command);
        let test_daemon = segs.iter().flatten().any(|w| {
            w.strip_prefix("WOT_SOCKET=")
                .is_some_and(|v| !v.is_empty() && v != self.socket)
        });
        let hosts = ["127.0.0.1:", "localhost:", "[::1]:", "0.0.0.0:"];
        for seg in &segs {
            if !test_daemon
                && let Some(cmd) = command_word(seg)
                && matches!(base_name(cmd), "wot" | "wotd")
            {
                return Some(format!("running the `{}` command line", base_name(cmd)));
            }
            for w in seg {
                if hosts
                    .iter()
                    .any(|h| w.contains(&format!("{h}{}", self.web_port)))
                {
                    return Some("calling the daemon's local API".into());
                }
                if w.split(['=', ':', ','])
                    .any(|piece| self.piece_blocked(piece, workspace))
                {
                    return Some(format!("`{w}` is inside the wot system's own folders"));
                }
            }
        }
        None
    }
}

fn base_name(cmd: &str) -> &str {
    cmd.rsplit('/').next().unwrap_or(cmd)
}

/// Lenient word split: quotes and escapes dropped, any shell operator, grouping or
/// substitution starts a new segment. Over-splitting only makes the tripwire stricter.
fn segments(command: &str) -> Vec<Vec<String>> {
    let mut segs = Vec::new();
    let mut words = Vec::new();
    let mut w = String::new();
    let flush = |w: &mut String, words: &mut Vec<String>| {
        if !w.is_empty() {
            words.push(std::mem::take(w));
        }
    };
    for c in command.chars() {
        match c {
            '\'' | '"' | '\\' => {}
            ';' | '&' | '|' | '\n' | '(' | ')' | '`' => {
                flush(&mut w, &mut words);
                if !words.is_empty() {
                    segs.push(std::mem::take(&mut words));
                }
            }
            '<' | '>' => flush(&mut w, &mut words),
            c if c.is_whitespace() => flush(&mut w, &mut words),
            c => w.push(c),
        }
    }
    flush(&mut w, &mut words);
    if !words.is_empty() {
        segs.push(words);
    }
    segs
}

/// The command a segment runs, past assignments, wrappers (`sudo`, `env`, `timeout 5`,
/// `sh -c`, ...) and their flags.
fn command_word(seg: &[String]) -> Option<&str> {
    const WRAPPERS: &[&str] = &[
        "sudo", "doas", "env", "timeout", "nice", "nohup", "command", "exec", "time", "stdbuf",
        "xargs", "sh", "bash", "zsh", "eval", "$",
    ];
    seg.iter().map(String::as_str).find(|w| {
        let is_assign = w.split_once('=').is_some_and(|(n, _)| {
            !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        let is_num = w.chars().next().is_some_and(|c| c.is_ascii_digit());
        !(is_assign || is_num || w.starts_with('-') || WRAPPERS.contains(&base_name(w)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Internals, PathBuf) {
        let home = PathBuf::from("/h/u");
        let data = home.join(".local/share/sheys-wot");
        let i = Internals::new(
            &[data.clone(), home.join(".config/sheys-wot")],
            home,
            data.join("wotd.sock").to_string_lossy().into_owned(),
            "7777".into(),
        );
        (i, data)
    }

    #[test]
    fn blocks_the_routes_seen_in_the_wild() {
        let (i, data) = fixture();
        let ws = data.join("chats/abc");
        for cmd in [
            "cd /h/u/.local/share/sheys-wot && sqlite3 wot.db .tables",
            "ls ~/.local/share/sheys-wot/bots",
            "tail -30 $HOME/.local/share/sheys-wot/wotd.log",
            "cat ${HOME}/.config/sheys-wot/settings.json",
            "sqlite3 ../../wot.db .schema",
            "rm -rf ../../bots/idk",
            "cd ~ && cat .local/share/sheys-wot/memory.db",
            "wot --help | head -50",
            "/usr/local/bin/wot mode yolo",
            "timeout 5 wot daemon status",
            "sh -c 'wot secret list'",
            "echo $(wot list)",
            "FOO=1 wotd",
            "curl -s http://127.0.0.1:7777/api/bots",
            "curl localhost:7777",
            "sqlite3 file:/h/u/.local/share/sheys-wot/wot.db",
            "cat < /h/u/.local/share/sheys-wot/wot.db",
        ] {
            assert!(i.bash_blocked(cmd, &ws).is_some(), "{cmd}");
        }
    }

    #[test]
    fn ordinary_work_is_untouched() {
        let (i, data) = fixture();
        let ws = data.join("bots/default");
        for cmd in [
            "ls",
            "cargo test -p wot-cli",
            "grep -rn wot src | head",
            "ls /h/u/.local/share/sheys-wot/bots/default/notes",
            "cat notes/plan.md",
            "echo wot",
            "curl -s https://example.com:7777x",
            "WOT_SOCKET=/tmp/t.sock wot daemon status",
            "export WOT_SOCKET=/tmp/t.sock; WOT_DATA_DIR=/tmp/d wot chat hi",
            "ls ~/projects",
        ] {
            assert_eq!(i.bash_blocked(cmd, &ws), None, "{cmd}");
        }
        // Pointing the "test daemon" at the real socket does not count.
        assert!(
            i.bash_blocked(
                "WOT_SOCKET=/h/u/.local/share/sheys-wot/wotd.sock wot mode yolo",
                &ws
            )
            .is_some()
        );
    }

    #[test]
    fn workspace_inside_the_data_dir_stays_its_own() {
        let (i, data) = fixture();
        let ws = data.join("bots/default");
        assert!(!i.path_blocked(&ws.join("a.txt"), &ws));
        assert!(i.path_blocked(&data.join("bots/idk/AGENTS.md"), &ws));
        assert!(i.path_blocked(&ws.join("../idk/AGENTS.md"), &ws));
        assert!(i.path_blocked(&data.join("wot.db"), &ws));
        // A workspace elsewhere never owns internals, even if it contains them.
        let home_ws = PathBuf::from("/h/u");
        assert!(i.path_blocked(&data.join("wot.db"), &home_ws));
        assert!(!i.path_blocked(&home_ws.join("code/x.rs"), &home_ws));
    }
}
