//! The connection pool: which MCP servers each wot runs, their tools, and instant refresh.
//!
//! One `Hub` lives in the daemon and is shared by every session. Reads (`snapshot`) are
//! synchronous and cheap, so the agent can check for changes before every model step; the slow
//! work (spawning, handshakes) happens in `refresh`, which never blocks a turn for long.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::join_all;
use serde_json::Value;

use super::client::{self, CallOutcome, ConnectError, Connection, Launch, RemoteTool};
use super::config::{self, Layout, Resolved, Scope, ServerConfig};
use super::oauth;
use crate::vault::{Vault, host_allowed};

/// A tool as offered to the model.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDef {
    pub server: String,
    /// The server's own name for the tool.
    pub remote: String,
    /// What the model calls it: `mcp__<server>__<tool>`.
    pub name: String,
    pub description: String,
    pub schema: Value,
    /// Treat as read-only: the server says so *and* the owner trusts that server.
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Connected,
    Failed(String),
    /// Needs OAuth sign-in; the string is the server's `WWW-Authenticate` challenge.
    NeedsAuth(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStatus {
    pub name: String,
    pub scope: Scope,
    /// What it runs (command line or URL).
    pub target: String,
    pub health: Health,
    pub tools: usize,
}

enum State {
    Connected {
        conn: Arc<Connection>,
        tools: Vec<RemoteTool>,
    },
    Failed(String),
    NeedsAuth(String),
}

struct Server {
    resolved: Resolved,
    fingerprint: String,
    state: State,
}

#[derive(Default)]
struct BotState {
    servers: BTreeMap<String, Server>,
    /// Stamp of the config files at the last refresh, to notice edits.
    stamp: Option<String>,
    /// Bumped whenever the offered tool list may have changed; the cached
    /// defs below are only served while `cached_gen == generation`.
    generation: u64,
    /// Last built tool defs, shared so an unchanged snapshot is an `Arc`
    /// clone instead of a deep clone of every schema.
    cached_defs: Option<Arc<Vec<ToolDef>>>,
    cached_gen: u64,
    /// `hash_defs` of `cached_defs`, computed once when the cache is built.
    cached_hash: String,
}

/// A sign-in the user has been sent a link for and has not finished yet.
struct PendingAuth {
    session: rmcp::transport::auth::AuthorizationSession,
    bot: String,
    server: String,
    workspace: PathBuf,
    started: std::time::Instant,
}

/// How long a sign-in link stays valid on our side.
const AUTH_TTL: Duration = Duration::from_secs(15 * 60);
const MAX_PENDING_AUTH: usize = 16;

pub struct Hub {
    vault: Arc<Vault>,
    layout: Layout,
    /// Where the provider sends the browser back (the web server's `/oauth/callback`).
    redirect_uri: Mutex<String>,
    pending: Mutex<HashMap<String, PendingAuth>>,
    bots: Mutex<HashMap<String, BotState>>,
    /// One refresh at a time: they spawn processes.
    gate: tokio::sync::Mutex<()>,
}

impl Hub {
    pub fn new(vault: Arc<Vault>, layout: Layout) -> Arc<Self> {
        Arc::new(Self {
            vault,
            layout,
            redirect_uri: Mutex::new("http://127.0.0.1:7777/oauth/callback".into()),
            pending: Mutex::new(HashMap::new()),
            bots: Mutex::new(HashMap::new()),
            gate: tokio::sync::Mutex::new(()),
        })
    }

    /// The tools `bot` has right now, in a stable order (so the prompt prefix stays stable).
    pub fn snapshot(&self, bot: &str) -> Vec<ToolDef> {
        (*self.snapshot_arc(bot)).clone()
    }

    /// The cached tool defs for `bot`: the same `Arc` (and the same schemas)
    /// is returned until the generation changes (a refresh, a reconnect, or
    /// a server's `tools/list_changed`), so per-step syncs are pointer-cheap.
    pub fn snapshot_arc(&self, bot: &str) -> Arc<Vec<ToolDef>> {
        let mut bots = self.bots.lock().expect("mcp hub poisoned");
        let Some(state) = bots.get_mut(bot) else {
            return Arc::new(Vec::new());
        };
        if state.cached_defs.is_none() || state.cached_gen != state.generation {
            let defs = build_defs(state);
            state.cached_hash = super::hash_defs(&defs);
            state.cached_defs = Some(Arc::new(defs));
            state.cached_gen = state.generation;
        }
        state
            .cached_defs
            .clone()
            .expect("cache just built or already present")
    }

    /// `hash_defs` of the current defs, cached with the defs themselves:
    /// asking costs no schema serialization when nothing changed.
    pub fn snapshot_hash(&self, bot: &str) -> String {
        let _ = self.snapshot_arc(bot);
        let bots = self.bots.lock().expect("mcp hub poisoned");
        bots.get(bot)
            .map_or_else(String::new, |s| s.cached_hash.clone())
    }

    /// The bot's current tool-list generation (see `BotState::generation`).
    pub fn generation(&self, bot: &str) -> u64 {
        let bots = self.bots.lock().expect("mcp hub poisoned");
        bots.get(bot).map_or(0, |s| s.generation)
    }

    pub fn status(&self, bot: &str) -> Vec<ServerStatus> {
        let bots = self.bots.lock().expect("mcp hub poisoned");
        let Some(state) = bots.get(bot) else {
            return Vec::new();
        };
        state
            .servers
            .iter()
            .map(|(name, s)| {
                let (health, tools) = match &s.state {
                    State::Connected { tools, .. } => (
                        Health::Connected,
                        tools
                            .iter()
                            .filter(|t| offered(&s.resolved.config, &t.name))
                            .count(),
                    ),
                    State::Failed(e) => (Health::Failed(e.clone()), 0),
                    State::NeedsAuth(c) => (Health::NeedsAuth(c.clone()), 0),
                };
                ServerStatus {
                    name: name.clone(),
                    scope: s.resolved.scope,
                    target: s.resolved.config.describe(),
                    health,
                    tools,
                }
            })
            .collect()
    }

    /// Cheap check before a model step: pick up edits to the config files, notifications from
    /// servers that changed their tool list, and dead connections. Waits at most `wait` for a
    /// refresh to finish; it keeps running in the background if it takes longer.
    pub async fn ensure(self: &Arc<Self>, bot: &str, workspace: &Path, wait: Duration) {
        let stamp = files_stamp(&self.layout, bot);
        let (stale, relist) = {
            let mut bots = self.bots.lock().expect("mcp hub poisoned");
            let known = bots.contains_key(bot);
            let state = bots.entry(bot.to_owned()).or_default();
            let stale = !known
                || state.stamp.as_deref() != Some(stamp.as_str())
                || state
                    .servers
                    .values()
                    .any(|s| matches!(&s.state, State::Connected { conn, .. } if conn.is_closed()));
            if stale {
                state.stamp = Some(stamp);
            }
            let relist: Vec<(String, Arc<Connection>)> = state
                .servers
                .iter()
                .filter_map(|(n, s)| match &s.state {
                    State::Connected { conn, .. } if conn.take_changed() => {
                        Some((n.clone(), conn.clone()))
                    }
                    _ => None,
                })
                .collect();
            (stale, relist)
        };
        for (name, conn) in relist {
            match conn.list_tools().await {
                Ok(tools) => {
                    let mut bots = self.bots.lock().expect("mcp hub poisoned");
                    let replaced =
                        bots.get_mut(bot)
                            .is_some_and(|b| match b.servers.get_mut(&name) {
                                Some(s) => {
                                    if let State::Connected { tools: slot, .. } = &mut s.state {
                                        *slot = tools;
                                        true
                                    } else {
                                        false
                                    }
                                }
                                None => false,
                            });
                    if replaced && let Some(b) = bots.get_mut(bot) {
                        b.generation += 1;
                        b.cached_defs = None;
                    }
                }
                Err(e) => tracing::warn!(server = name, error = e, "mcp re-list failed"),
            }
        }
        if stale {
            let me = self.clone();
            let (bot, ws) = (bot.to_owned(), workspace.to_path_buf());
            let task = tokio::spawn(async move { me.refresh(&bot, &ws, false).await });
            let _ = tokio::time::timeout(wait, task).await;
        }
    }

    /// Bring the connections in line with the config files. With `force`, reconnect everything
    /// (e.g. after a secret changed). Returns the new status of every server.
    pub async fn refresh(&self, bot: &str, workspace: &Path, force: bool) -> Vec<ServerStatus> {
        let _g = self.gate.lock().await;
        let wanted = self.layout.effective_for(bot);
        let stamp = files_stamp(&self.layout, bot);
        let mut old = {
            let mut bots = self.bots.lock().expect("mcp hub poisoned");
            let state = bots.entry(bot.to_owned()).or_default();
            // The offered list is in flux until the new servers are installed.
            state.generation += 1;
            state.cached_defs = None;
            std::mem::take(&mut state.servers)
        };
        let mut next: BTreeMap<String, Server> = BTreeMap::new();
        let mut todo: Vec<(Resolved, String)> = Vec::new();
        for r in wanted {
            let fp = fingerprint(&r);
            match old.remove(&r.name) {
                Some(mut s)
                    if !force
                        && s.fingerprint == fp
                        && matches!(&s.state, State::Connected { conn, .. } if !conn.is_closed()) =>
                {
                    if let State::Connected { conn, tools } = &mut s.state
                        && conn.take_changed()
                        && let Ok(t) = conn.list_tools().await
                    {
                        *tools = t;
                    }
                    s.resolved = r.clone();
                    next.insert(r.name.clone(), s);
                }
                _ => todo.push((r, fp)),
            }
        }
        drop(old); // dropping a connection ends its server process
        let vault = self.vault.clone();
        let results = join_all(todo.into_iter().map(|(r, fp)| {
            let vault = vault.clone();
            let bot = bot.to_owned();
            let ws = workspace.to_path_buf();
            async move {
                let state = connect_server(&vault, &bot, &ws, &r).await;
                Server {
                    resolved: r,
                    fingerprint: fp,
                    state,
                }
            }
        }))
        .await;
        for s in results {
            next.insert(s.resolved.name.clone(), s);
        }
        {
            let mut bots = self.bots.lock().expect("mcp hub poisoned");
            let st = bots.entry(bot.to_owned()).or_default();
            st.servers = next;
            st.stamp = Some(stamp);
            st.generation += 1;
            st.cached_defs = None;
        }
        self.status(bot)
    }

    /// Call one tool. A lost connection is reported and a reconnect is started.
    pub async fn call(
        self: &Arc<Self>,
        bot: &str,
        workspace: &Path,
        server: &str,
        tool: &str,
        args: Value,
    ) -> Result<CallOutcome, String> {
        let conn = {
            let bots = self.bots.lock().expect("mcp hub poisoned");
            match bots
                .get(bot)
                .and_then(|b| b.servers.get(server))
                .map(|s| &s.state)
            {
                Some(State::Connected { conn, .. }) => conn.clone(),
                Some(State::Failed(e)) => return Err(format!("MCP server {server} is down: {e}")),
                Some(State::NeedsAuth(_)) => {
                    return Err(format!("MCP server {server} needs sign-in first"));
                }
                None => return Err(format!("MCP server {server} is not configured")),
            }
        };
        match conn.call(tool, args, client::CALL_TIMEOUT).await {
            Ok(o) => Ok(o),
            Err(e) => {
                if conn.is_closed() {
                    let me = self.clone();
                    let (bot, ws) = (bot.to_owned(), workspace.to_path_buf());
                    tokio::spawn(async move { me.refresh(&bot, &ws, false).await });
                    return Err(format!(
                        "{e}; the connection to {server} was lost, reconnecting - try again in a moment"
                    ));
                }
                Err(e)
            }
        }
    }

    pub fn set_redirect_uri(&self, uri: String) {
        *self.redirect_uri.lock().expect("redirect poisoned") = uri;
    }

    /// Start a sign-in for `server` (an OAuth MCP server of `bot`). Returns the link the user
    /// must open in their browser. Finish with `finish_auth` (the web server's callback does).
    pub async fn begin_auth(
        &self,
        bot: &str,
        workspace: &Path,
        server: &str,
    ) -> Result<String, String> {
        let resolved = self
            .layout
            .effective_for(bot)
            .into_iter()
            .find(|r| r.name == server)
            .ok_or_else(|| format!("no MCP server named {server}"))?;
        let Some(url) = resolved.config.url.clone() else {
            return Err("only remote (url) servers sign in with OAuth".into());
        };
        let challenge = {
            let bots = self.bots.lock().expect("mcp hub poisoned");
            match bots
                .get(bot)
                .and_then(|b| b.servers.get(server))
                .map(|s| &s.state)
            {
                Some(State::NeedsAuth(c)) => Some(c.clone()),
                _ => None,
            }
        };
        let redirect = self.redirect_uri.lock().expect("redirect poisoned").clone();
        let scope = oauth::cred_scope(resolved.scope == Scope::Global, bot);
        let session = oauth::begin(
            self.vault.clone(),
            scope,
            server,
            &url,
            challenge.as_deref(),
            &redirect,
        )
        .await?;
        let link = session.auth_url.clone();
        let state = oauth::state_of(&link).ok_or("the sign-in link has no state")?;
        let mut pending = self.pending.lock().expect("pending poisoned");
        pending.retain(|_, p| p.started.elapsed() < AUTH_TTL);
        if pending.len() >= MAX_PENDING_AUTH {
            return Err(
                "too many sign-ins waiting; finish or wait for the old ones to expire".into(),
            );
        }
        pending.insert(
            state,
            PendingAuth {
                session,
                bot: bot.to_owned(),
                server: server.to_owned(),
                workspace: workspace.to_path_buf(),
                started: std::time::Instant::now(),
            },
        );
        Ok(link)
    }

    /// Complete a sign-in from the URL the provider redirected the browser to. Reconnects the
    /// server at once; its tools reach the wot on its next step. Returns `(wot, server)`.
    pub async fn finish_auth(&self, callback_url: &str) -> Result<(String, String), String> {
        let url = reqwest::Url::parse(callback_url.trim()).map_err(|_| "that is not a URL")?;
        let get = |k: &str| {
            url.query_pairs()
                .find(|(name, _)| name == k)
                .map(|(_, v)| v.into_owned())
        };
        let state = get("state").ok_or("the link has no `state`; paste the whole address")?;
        let pending = self
            .pending
            .lock()
            .expect("pending poisoned")
            .remove(&state)
            .ok_or("this sign-in is unknown or has expired; start it again")?;
        if pending.started.elapsed() > AUTH_TTL {
            return Err("this sign-in expired; start it again".into());
        }
        if let Some(e) = get("error") {
            return Err(format!("the provider refused the sign-in ({e})"));
        }
        let code = get("code").ok_or("the link has no `code`")?;
        pending
            .session
            .handle_callback_with_issuer(&code, &state, get("iss").as_deref())
            .await
            .map_err(|e| format!("the sign-in could not be completed: {e}"))?;
        self.refresh(&pending.bot, &pending.workspace, false).await;
        Ok((pending.bot, pending.server))
    }

    /// Forget a server's stored sign-in (it must sign in again).
    pub fn sign_out(&self, bot: &str, server: &str) -> Result<bool, String> {
        let global = self
            .layout
            .effective_for(bot)
            .into_iter()
            .find(|r| r.name == server)
            .map(|r| r.scope == Scope::Global)
            .ok_or_else(|| format!("no MCP server named {server}"))?;
        self.vault
            .delete(&oauth::cred_scope(global, bot), &oauth::cred_name(server))
            .map_err(|e| e.to_string())
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Forget everything about `bot` (its processes end).
    pub fn forget(&self, bot: &str) {
        self.bots.lock().expect("mcp hub poisoned").remove(bot);
    }

    /// Debug reset: drop every connection and pending sign-in. Dropping a
    /// connection ends its server process; the next `ensure` reconnects
    /// whatever the (kept) global config still declares.
    pub fn wipe(&self) {
        self.bots.lock().expect("mcp hub poisoned").clear();
        self.pending.lock().expect("pending poisoned").clear();
    }

    /// Drop every connection (daemon shutdown).
    pub fn shutdown(&self) {
        self.bots.lock().expect("mcp hub poisoned").clear();
    }
}

/// Build the offered defs for one bot from its connected servers, in
/// `BTreeMap` server order with tools sorted by name: the stable order the
/// prompt prefix relies on.
fn build_defs(state: &BotState) -> Vec<ToolDef> {
    let mut out: Vec<ToolDef> = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    for (sname, s) in &state.servers {
        let State::Connected { tools, .. } = &s.state else {
            continue;
        };
        let cfg = &s.resolved.config;
        let mut sorted: Vec<&RemoteTool> = tools.iter().filter(|t| offered(cfg, &t.name)).collect();
        sorted.sort_by(|a, b| a.name.cmp(&b.name));
        for t in sorted {
            let name = unique_name(&mut taken, sname, &t.name);
            out.push(ToolDef {
                server: sname.clone(),
                remote: t.name.clone(),
                name,
                description: t.description.clone(),
                schema: t.schema.clone(),
                read_only: t.read_only_hint && cfg.trust_read_only,
            });
        }
    }
    out
}

fn offered(cfg: &ServerConfig, tool: &str) -> bool {
    (cfg.allow.is_empty() || cfg.allow.iter().any(|a| a == tool))
        && !cfg.deny.iter().any(|d| d == tool)
}

fn fingerprint(r: &Resolved) -> String {
    serde_json::to_string(&(r.scope, &r.config)).unwrap_or_default()
}

/// mtime + size of the two config files: any edit changes it.
fn files_stamp(layout: &Layout, bot: &str) -> String {
    let one = |p: PathBuf| match std::fs::metadata(&p) {
        Ok(m) => format!(
            "{}:{}",
            m.len(),
            m.modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos())
        ),
        Err(_) => "-".into(),
    };
    format!(
        "{}|{}",
        one(layout.global_path()),
        one(layout.wot_path(bot))
    )
}

/// `mcp__<server>__<tool>`, characters the model APIs accept, at most 64, unique within `taken`.
fn unique_name(taken: &mut Vec<String>, server: &str, tool: &str) -> String {
    let clean: String = tool
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let prefix = format!("mcp__{server}__");
    let room = 64usize.saturating_sub(prefix.len());
    let mut name = if clean.len() <= room {
        format!("{prefix}{clean}")
    } else {
        let h = xxhash_rust::xxh32::xxh32(tool.as_bytes(), 0);
        let keep = room.saturating_sub(9);
        format!("{prefix}{}_{h:08x}", &clean[..keep])
    };
    let mut n = 2;
    while taken.contains(&name) {
        let suffix = format!("_{n}");
        let cut = name.len().min(64 - suffix.len());
        name = format!("{}{suffix}", &name[..cut]);
        n += 1;
    }
    taken.push(name.clone());
    name
}

/// Fill in secrets and connect. Failures become a state, never an error: a broken server must
/// not stop the wot.
async fn connect_server(vault: &Arc<Vault>, bot: &str, workspace: &Path, r: &Resolved) -> State {
    let cfg = &r.config;
    let names = cfg.secret_names();
    let mut values: HashMap<String, String> = HashMap::new();
    if !names.is_empty() {
        if let Some(url) = &cfg.url {
            // Same rule as the `http` tool: a secret may only go where its owner allowed.
            let host = reqwest::Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default();
            for n in &names {
                match vault.policy(bot, n) {
                    Some(p) if host_allowed(&p.hosts, &host) => {}
                    Some(_) => {
                        return State::Failed(format!(
                            "secret {n} is not allowed to be sent to {host}; add the host to its allowed hosts"
                        ));
                    }
                    None => {
                        return State::Failed(format!(
                            "secret {n} does not exist; request it from the user with the secret tool"
                        ));
                    }
                }
            }
        }
        match vault.resolve(bot, &names, crate::memory::now_ms()) {
            Ok(list) => values.extend(list),
            Err(e) => {
                return State::Failed(format!("cannot use the secrets this server needs: {e}"));
            }
        }
    }
    let lookup = |n: &str| values.get(n).cloned();
    let fill = |m: &BTreeMap<String, String>| -> Result<BTreeMap<String, String>, String> {
        m.iter()
            .map(|(k, v)| {
                config::fill_placeholders(v, &lookup)
                    .map(|v| (k.clone(), v))
                    .map_err(|n| format!("secret {n} is missing"))
            })
            .collect()
    };
    let launch = if let Some(command) = &cfg.command {
        match fill(&cfg.env) {
            Ok(env) => Launch::Stdio {
                command: command.clone(),
                args: cfg.args.clone(),
                env,
                cwd: Some(workspace.to_path_buf()),
            },
            Err(e) => return State::Failed(e),
        }
    } else {
        let url = cfg.url.clone().unwrap_or_default();
        let headers = match fill(&cfg.headers) {
            Ok(h) => h,
            Err(e) => return State::Failed(e),
        };
        // Signed in before (or declared as OAuth): use the stored sign-in, which refreshes itself.
        let key = oauth::cred_scope(r.scope == Scope::Global, bot);
        let auth = if cfg.oauth || oauth::has_credentials(vault, &key, &r.name) {
            match oauth::signed_in_manager(vault.clone(), key, &r.name, &url).await {
                Ok(Some(m)) => Some(Box::new(m)),
                Ok(None) => return State::NeedsAuth(String::new()),
                Err(e) => return State::Failed(e),
            }
        } else {
            None
        };
        Launch::Http { url, headers, auth }
    };
    match Connection::connect(launch).await {
        Ok(conn) => match conn.list_tools().await {
            Ok(tools) => State::Connected {
                conn: Arc::new(conn),
                tools,
            },
            Err(e) => State::Failed(e),
        },
        Err(ConnectError::AuthRequired { challenge }) => State::NeedsAuth(challenge),
        Err(ConnectError::Failed(e)) => State::Failed(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_clean_short_and_unique() {
        let mut taken = Vec::new();
        assert_eq!(
            unique_name(&mut taken, "gh", "list issues!"),
            "mcp__gh__list_issues_"
        );
        // a different tool that cleans to the same name gets a suffix
        assert_eq!(
            unique_name(&mut taken, "gh", "list.issues!"),
            "mcp__gh__list_issues__2"
        );
        let long = unique_name(&mut taken, "gh", &"x".repeat(100));
        assert!(long.len() <= 64 && long.starts_with("mcp__gh__x"));
        let long2 = unique_name(&mut taken, "gh", &format!("{}y", "x".repeat(100)));
        assert_ne!(long, long2);
    }

    #[test]
    fn allow_and_deny_lists() {
        let mut c = ServerConfig {
            enabled: true,
            ..ServerConfig::default()
        };
        assert!(offered(&c, "a"));
        c.deny = vec!["a".into()];
        assert!(!offered(&c, "a") && offered(&c, "b"));
        c.allow = vec!["b".into()];
        assert!(!offered(&c, "c") && offered(&c, "b"));
    }
}
