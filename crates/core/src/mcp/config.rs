//! MCP server configuration: `<config>/mcp.json` (global) and `<data>/mcp/<wot>.json` (one wot).
//!
//! A wot's file deliberately lives outside its workspace (`<data>/bots/<wot>/`): a wot can edit
//! files there without approval, and a server definition is arbitrary code execution.
//!
//! The file format matches Claude Code / Cursor (`mcpServers` is accepted as an alias of
//! `servers`), so existing configs can be pasted in. Env values and headers may hold
//! `{{secret:NAME}}` placeholders; they are resolved from the vault only when a server starts.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Where a server is defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Every wot gets it.
    Global,
    /// One wot only.
    Wot,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    /// stdio transport: the program to run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Streamable HTTP transport: the endpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// The server signs in with OAuth (HTTP only); tokens live in the vault.
    #[serde(default, skip_serializing_if = "is_false")]
    pub oauth: bool,
    /// `false` switches a server off. In a wot's file this opts out of a global server.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// If non-empty, only these tools are offered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<String>,
    /// These tools are never offered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deny: Vec<String>,
    /// Believe the server's `readOnlyHint` annotations (those calls run without asking).
    /// Off by default: a server vouching for itself proves nothing.
    #[serde(default, skip_serializing_if = "is_false")]
    pub trust_read_only: bool,
}

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}
fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpFile {
    #[serde(default, alias = "mcpServers")]
    pub servers: BTreeMap<String, ServerConfig>,
}

/// A server as a wot sees it, after merging the global and the per-wot file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub name: String,
    pub scope: Scope,
    pub config: ServerConfig,
}

/// Server names become part of tool names (`mcp__<server>__<tool>`), so keep them tame.
pub fn valid_server_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.len() <= 24
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn valid_env_key(k: &str) -> bool {
    !k.is_empty()
        && !k.starts_with(|c: char| c.is_ascii_digit())
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn valid_header_name(k: &str) -> bool {
    !k.is_empty()
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl ServerConfig {
    pub fn is_stdio(&self) -> bool {
        self.command.is_some()
    }

    /// Reject anything that is not a coherent, safe-to-start server definition.
    pub fn validate(&self) -> Result<(), String> {
        match (&self.command, &self.url) {
            (Some(_), Some(_)) => return Err("give either `command` or `url`, not both".into()),
            (None, None) => return Err("give a `command` (local) or a `url` (remote)".into()),
            (Some(c), None) => {
                if c.trim().is_empty() || c.contains('\0') {
                    return Err("`command` is empty".into());
                }
                if !self.headers.is_empty() || self.oauth {
                    return Err("`headers` and `oauth` only apply to a `url` server".into());
                }
            }
            (None, Some(u)) => {
                let url = reqwest::Url::parse(u).map_err(|e| format!("bad url: {e}"))?;
                let host = url.host_str().unwrap_or_default();
                let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]");
                match url.scheme() {
                    "https" => {}
                    "http" if loopback => {}
                    _ => return Err("url must be https (http only for localhost)".into()),
                }
                if host.is_empty() {
                    return Err("url has no host".into());
                }
                if !url.username().is_empty() || url.password().is_some() {
                    return Err("put credentials in a header or a secret, not in the url".into());
                }
                if !self.args.is_empty() || !self.env.is_empty() {
                    return Err("`args` and `env` only apply to a `command` server".into());
                }
            }
        }
        if let Some(k) = self.env.keys().find(|k| !valid_env_key(k)) {
            return Err(format!("bad env name: {k}"));
        }
        if let Some(k) = self.headers.keys().find(|k| !valid_header_name(k)) {
            return Err(format!("bad header name: {k}"));
        }
        if self.headers.values().any(|v| v.contains(['\r', '\n'])) {
            return Err("header values cannot contain line breaks".into());
        }
        Ok(())
    }

    /// Every vault secret this server's env and headers refer to.
    pub fn secret_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        for v in self.env.values().chain(self.headers.values()) {
            for n in placeholders(v) {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        out
    }

    /// One line for logs and approval cards (never any secret value: only placeholders exist).
    pub fn describe(&self) -> String {
        match (&self.command, &self.url) {
            (Some(c), _) => {
                let mut s = c.clone();
                for a in &self.args {
                    s.push(' ');
                    s.push_str(a);
                }
                s
            }
            (_, Some(u)) => u.clone(),
            _ => String::new(),
        }
    }
}

/// The NAMEs in `{{secret:NAME}}` placeholders inside `s`.
pub fn placeholders(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find("{{secret:") {
        rest = &rest[i + 9..];
        let Some(j) = rest.find("}}") else { break };
        out.push(rest[..j].to_owned());
        rest = &rest[j + 2..];
    }
    out
}

/// `s` with each placeholder replaced using `lookup`; `Err(name)` for an unknown one.
pub fn fill_placeholders(
    s: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("{{secret:") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 9..];
        let Some(j) = after.find("}}") else {
            out.push_str(&rest[i..]);
            return Ok(out);
        };
        let name = &after[..j];
        out.push_str(&lookup(name).ok_or_else(|| name.to_owned())?);
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Where the config files live. `from_env` is the real layout; tests point it at a temp dir.
#[derive(Debug, Clone)]
pub struct Layout {
    pub config_dir: PathBuf,
    /// One `<wot>.json` per wot.
    pub wot_dir: PathBuf,
}

impl Layout {
    pub fn from_env() -> Self {
        Self {
            config_dir: crate::paths::config_dir(),
            wot_dir: crate::paths::data_dir().join("mcp"),
        }
    }

    pub fn global_path(&self) -> PathBuf {
        self.config_dir.join("mcp.json")
    }

    pub fn wot_path(&self, bot: &str) -> PathBuf {
        self.wot_dir.join(format!("{bot}.json"))
    }

    pub fn path_for(&self, scope: Scope, bot: &str) -> PathBuf {
        match scope {
            Scope::Global => self.global_path(),
            Scope::Wot => self.wot_path(bot),
        }
    }

    /// The servers `bot` runs, read from disk.
    pub fn effective_for(&self, bot: &str) -> Vec<Resolved> {
        let g = load(&self.global_path()).unwrap_or_default();
        let w = load(&self.wot_path(bot)).unwrap_or_default();
        effective(&g, &w)
    }

    /// Every entry in the file for `scope`, including disabled ones.
    pub fn entries(&self, scope: Scope, bot: &str) -> Result<McpFile, String> {
        load(&self.path_for(scope, bot)).map_err(|e| e.to_string())
    }

    /// Add or replace `name` in the file for `scope`.
    pub fn upsert(
        &self,
        scope: Scope,
        bot: &str,
        name: &str,
        cfg: ServerConfig,
    ) -> Result<(), String> {
        if !valid_server_name(name) {
            return Err("server name: lowercase letters, digits, - and _, at most 24".into());
        }
        cfg.validate()?;
        let path = self.path_for(scope, bot);
        let mut f = load(&path).map_err(|e| e.to_string())?;
        f.servers.insert(name.to_owned(), cfg);
        save(&path, &f).map_err(|e| e.to_string())
    }

    /// Like `upsert` but without validating: lets a wot's file hold `{"enabled": false}` for a
    /// global server it opts out of.
    pub fn upsert_raw(
        &self,
        scope: Scope,
        bot: &str,
        name: &str,
        cfg: ServerConfig,
    ) -> Result<(), String> {
        if !valid_server_name(name) {
            return Err("server name: lowercase letters, digits, - and _, at most 24".into());
        }
        if cfg.enabled {
            cfg.validate()?;
        }
        let path = self.path_for(scope, bot);
        let mut f = load(&path).map_err(|e| e.to_string())?;
        f.servers.insert(name.to_owned(), cfg);
        save(&path, &f).map_err(|e| e.to_string())
    }

    /// Remove `name` from the file for `scope`; `false` if it was not there.
    pub fn remove(&self, scope: Scope, bot: &str, name: &str) -> Result<bool, String> {
        let path = self.path_for(scope, bot);
        let mut f = load(&path).map_err(|e| e.to_string())?;
        let had = f.servers.remove(name).is_some();
        if had {
            save(&path, &f).map_err(|e| e.to_string())?;
        }
        Ok(had)
    }
}

pub fn load(path: &Path) -> io::Result<McpFile> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(McpFile::default()),
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {e}", path.display()),
            )
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(McpFile::default()),
        Err(e) => Err(e),
    }
}

pub fn save(path: &Path, file: &McpFile) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(file)?)?;
    std::fs::rename(&tmp, path)
}

/// The servers `bot` runs: global ones plus its own; its own entry wins on a name clash, and an
/// `enabled: false` entry in its file switches a global server off. Disabled ones are dropped.
/// A file that does not parse is skipped, not fatal.
pub fn effective(global: &McpFile, wot: &McpFile) -> Vec<Resolved> {
    let mut map: BTreeMap<String, Resolved> = BTreeMap::new();
    for (scope, file) in [(Scope::Global, global), (Scope::Wot, wot)] {
        for (name, config) in &file.servers {
            if valid_server_name(name) && (config.validate().is_ok() || !config.enabled) {
                map.insert(
                    name.clone(),
                    Resolved {
                        name: name.clone(),
                        scope,
                        config: config.clone(),
                    },
                );
            }
        }
    }
    map.into_values().filter(|r| r.config.enabled).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio(cmd: &str) -> ServerConfig {
        ServerConfig {
            command: Some(cmd.into()),
            enabled: true,
            ..ServerConfig::default()
        }
    }

    fn http(url: &str) -> ServerConfig {
        ServerConfig {
            url: Some(url.into()),
            enabled: true,
            ..ServerConfig::default()
        }
    }

    #[test]
    fn parses_the_claude_code_format() {
        let f: McpFile = serde_json::from_str(
            r#"{"mcpServers":{"gh":{"command":"npx","args":["-y","x"],"env":{"T":"{{secret:GH}}"}},
                "docs":{"url":"https://x.example/mcp","headers":{"Authorization":"Bearer {{secret:D}}"}}}}"#,
        )
        .unwrap();
        assert_eq!(f.servers.len(), 2);
        assert!(f.servers["gh"].enabled, "enabled defaults to true");
        assert_eq!(f.servers["gh"].secret_names(), vec!["GH"]);
        assert_eq!(f.servers["docs"].secret_names(), vec!["D"]);
        assert!(f.servers.values().all(|s| s.validate().is_ok()));
    }

    #[test]
    fn validation_rejects_incoherent_servers() {
        assert!(ServerConfig::default().validate().is_err());
        let mut both = stdio("x");
        both.url = Some("https://a.example".into());
        assert!(both.validate().is_err());
        assert!(http("http://evil.example/mcp").validate().is_err());
        assert!(http("http://localhost:3000/mcp").validate().is_ok());
        assert!(http("https://user:pw@a.example/").validate().is_err());
        assert!(http("file:///etc/passwd").validate().is_err());
        let mut bad_env = stdio("x");
        bad_env.env.insert("A=B".into(), "1".into());
        assert!(bad_env.validate().is_err());
        let mut hdr = http("https://a.example");
        hdr.headers.insert("X".into(), "a\r\nEvil: 1".into());
        assert!(hdr.validate().is_err());
        let mut stdio_oauth = stdio("x");
        stdio_oauth.oauth = true;
        assert!(stdio_oauth.validate().is_err());
    }

    #[test]
    fn server_names_are_tame() {
        assert!(valid_server_name("github"));
        assert!(valid_server_name("a-b_c9"));
        assert!(!valid_server_name("Github"));
        assert!(!valid_server_name("a__b!"));
        assert!(!valid_server_name(""));
        assert!(!valid_server_name(&"a".repeat(25)));
    }

    #[test]
    fn wot_entries_win_and_can_switch_global_servers_off() {
        let mut g = McpFile::default();
        g.servers.insert("one".into(), stdio("global-one"));
        g.servers.insert("two".into(), stdio("global-two"));
        g.servers.insert("three".into(), stdio("global-three"));
        let mut w = McpFile::default();
        w.servers.insert("two".into(), stdio("wot-two"));
        let mut off = stdio("ignored");
        off.enabled = false;
        w.servers.insert("three".into(), off);
        w.servers.insert("four".into(), stdio("wot-four"));
        let e = effective(&g, &w);
        let by: BTreeMap<_, _> = e.iter().map(|r| (r.name.as_str(), r)).collect();
        assert_eq!(by.len(), 3);
        assert_eq!(by["one"].scope, Scope::Global);
        assert_eq!(by["two"].config.command.as_deref(), Some("wot-two"));
        assert_eq!(by["two"].scope, Scope::Wot);
        assert!(!by.contains_key("three"));
        assert_eq!(by["four"].scope, Scope::Wot);
    }

    #[test]
    fn invalid_entries_are_skipped_not_fatal() {
        let mut g = McpFile::default();
        g.servers.insert("ok".into(), stdio("x"));
        g.servers.insert("broken".into(), ServerConfig::default());
        let e = effective(&g, &McpFile::default());
        assert_eq!(e.len(), 1);
    }

    #[test]
    fn placeholders_fill_and_report_unknown_names() {
        assert_eq!(placeholders("a{{secret:X}}b{{secret:Y}}"), vec!["X", "Y"]);
        let look = |n: &str| (n == "X").then(|| "val".to_owned());
        assert_eq!(
            fill_placeholders("t={{secret:X}}!", &look).unwrap(),
            "t=val!"
        );
        assert_eq!(
            fill_placeholders("{{secret:NOPE}}", &look),
            Err("NOPE".into())
        );
        assert_eq!(
            fill_placeholders("plain {{ x", &look).unwrap(),
            "plain {{ x"
        );
    }

    #[test]
    fn save_and_load_round_trip() {
        use crate::tools::testutil::TempDir;
        let d = TempDir::new();
        let p = d.path().join("sub/mcp.json");
        assert!(load(&p).unwrap().servers.is_empty());
        let mut f = McpFile::default();
        f.servers.insert("a".into(), stdio("x"));
        save(&p, &f).unwrap();
        assert_eq!(load(&p).unwrap(), f);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(!text.contains("enabled"), "defaults stay out of the file");
    }
}
