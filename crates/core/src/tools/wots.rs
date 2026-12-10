//! The `wots` tool: live state about the wots sharing this daemon.
//!
//! Memory and transcripts can be stale (a wot may have been deleted since),
//! so this reads the daemon's current roster and session list. The caller's
//! own identity comes from the context, never from the model: a wot sees its
//! own session titles, but only metadata (never titles) for other wots.

use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Risk, Tool, ToolCtx, ToolResult};
use crate::llm::ToolSpec;

/// One wot in the roster.
#[derive(Debug, Clone, PartialEq)]
pub struct WotInfo {
    pub name: String,
    pub is_default: bool,
    /// False for a name only still present in old sessions (its directory is gone).
    pub exists: bool,
    pub workspace: Option<String>,
}

/// One session's metadata. `title` is the opening message's first line and is
/// private to its owner: providers must only supply it for the caller's own
/// sessions (the tool strips it cross-wot regardless).
#[derive(Debug, Clone, PartialEq)]
pub struct SessionMeta {
    pub id: String,
    pub bot: String,
    /// `chat` | `sub` | `job`, or `None` for an ordinary session.
    pub kind: Option<String>,
    /// `idle` | `running` | `awaiting_approval` | `paused`.
    pub status: String,
    pub updated_at_ms: i64,
    pub title: Option<String>,
}

/// Live status of one wot.
#[derive(Debug, Clone, PartialEq)]
pub struct WotStatus {
    pub name: String,
    pub exists: bool,
    pub is_default: bool,
    pub workspace: Option<String>,
    pub running_sessions: usize,
    pub total_sessions: usize,
    pub latest: Option<SessionMeta>,
}

/// What the daemon provides: the live roster and session metadata.
/// `caller` is the calling wot's own name (from its config, not the model).
pub trait WotsProvider: Send + Sync {
    fn list(&self) -> Vec<WotInfo>;
    fn status(&self, caller: &str, bot: &str) -> WotStatus;
    fn sessions(&self, caller: &str, bot: &str, limit: usize) -> Vec<SessionMeta>;
}

#[derive(Clone)]
pub struct WotsCtx {
    pub provider: Arc<dyn WotsProvider>,
    /// The calling wot itself; decides whose titles may be shown.
    pub bot: String,
}

impl std::fmt::Debug for WotsCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WotsCtx({})", self.bot)
    }
}

const NOT_FOUND: &str = "not found — never existed or was deleted; I can't confirm which";

fn fmt_time(ms: i64) -> String {
    if ms > 0 {
        crate::jobs::fmt_local(ms)
    } else {
        "?".into()
    }
}

/// One line per session; the title only ever appears for the caller's own.
fn render_session(s: &SessionMeta, show_title: bool) -> String {
    let kind = s.kind.as_deref().unwrap_or("session");
    let title = match (show_title, &s.title) {
        (true, Some(t)) if !t.is_empty() => format!(" — \"{t}\""),
        _ => String::new(),
    };
    format!(
        "[{}] {} — {}, updated {}{}",
        s.id,
        kind,
        s.status,
        fmt_time(s.updated_at_ms),
        title
    )
}

pub struct WotsTool;

impl Tool for WotsTool {
    fn name(&self) -> &str {
        "wots"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "wots".into(),
            description: "Check the live state of the wots on this daemon. Use this before \
                answering about another wot or its sessions — memory may be stale (a wot may \
                have been deleted since). `list` shows every wot and whether it exists; \
                `status` shows one wot (exists or not, running sessions, latest session); \
                `sessions` shows recent sessions (titles only for your own sessions). \
                `bot` defaults to yourself."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "status", "sessions"]},
                    "bot": {"type": "string", "description": "status / sessions: which wot (default: you)"},
                    "limit": {"type": "integer", "description": "sessions: how many to show (default 10, max 50)"}
                },
                "required": ["action"]
            }),
        }
    }

    fn risk(&self, _: &Value, _: &Path) -> Risk {
        Risk::ReadOnly
    }

    fn is_parallel_safe(&self, _: &Value, _: &Path) -> bool {
        true
    }

    fn approval_summary(&self, _: &Value) -> Option<String> {
        None
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Some(c) = &ctx.wots else {
                return ToolResult::err("wot status is not available here");
            };
            // The caller's identity is ours (from its config), never the model's.
            let caller = c.bot.clone();
            let target = |args: &Value| {
                let raw = args.get("bot").and_then(Value::as_str).unwrap_or("");
                let name = raw
                    .trim()
                    .trim_start_matches('@')
                    .trim()
                    .to_ascii_lowercase();
                if name.is_empty() {
                    caller.clone()
                } else {
                    name
                }
            };
            match args.get("action").and_then(Value::as_str).unwrap_or("") {
                "list" => {
                    let all = c.provider.list();
                    if all.is_empty() {
                        return ToolResult::ok("no wots");
                    }
                    ToolResult::ok(
                        all.iter()
                            .map(|w| {
                                let default = if w.is_default { " (default)" } else { "" };
                                if w.exists {
                                    match &w.workspace {
                                        Some(ws) => format!(
                                            "@{}{} — exists, workspace {ws}",
                                            w.name, default
                                        ),
                                        None => format!("@{}{} — exists", w.name, default),
                                    }
                                } else {
                                    format!("@{}{} — {NOT_FOUND}", w.name, default)
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                }
                "status" => {
                    let bot = target(&args);
                    let st = c.provider.status(&caller, &bot);
                    if !st.exists {
                        let orphan = if st.total_sessions > 0 {
                            format!(
                                " {} orphaned session(s) remain in the log.",
                                st.total_sessions
                            )
                        } else {
                            String::new()
                        };
                        return ToolResult::ok(format!("@{bot}: {NOT_FOUND}.{orphan}"));
                    }
                    let default = if st.is_default {
                        ", the default wot"
                    } else {
                        ""
                    };
                    let ws = match &st.workspace {
                        Some(ws) => format!(", workspace {ws}"),
                        None => String::new(),
                    };
                    let latest = match &st.latest {
                        Some(s) => {
                            format!(" Latest session: {}.", render_session(s, caller == bot))
                        }
                        None => " No sessions yet.".to_owned(),
                    };
                    ToolResult::ok(format!(
                        "@{bot} — exists{default}{ws}. {} running session(s), {} session(s) total.{latest}",
                        st.running_sessions, st.total_sessions
                    ))
                }
                "sessions" => {
                    let bot = target(&args);
                    let limit = args
                        .get("limit")
                        .and_then(Value::as_u64)
                        .unwrap_or(10)
                        .clamp(1, 50) as usize;
                    let st = c.provider.status(&caller, &bot);
                    if !st.exists && st.total_sessions == 0 {
                        return ToolResult::ok(format!("@{bot}: {NOT_FOUND}. No sessions."));
                    }
                    let sessions = c.provider.sessions(&caller, &bot, limit);
                    if sessions.is_empty() {
                        return ToolResult::ok(format!("@{bot} has no sessions"));
                    }
                    let own = caller == bot;
                    let body = sessions
                        .iter()
                        .map(|s| render_session(s, own))
                        .collect::<Vec<_>>()
                        .join("\n");
                    ToolResult::ok(if st.exists {
                        body
                    } else {
                        format!("@{bot}: {NOT_FOUND}. Orphaned sessions:\n{body}")
                    })
                }
                other => ToolResult::err(format!("unknown action `{other}`")),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::tools::testutil::TempDir;

    /// Records who asked about whom; deliberately returns titles for everyone
    /// so the tests prove the tool (not just the provider) strips them.
    struct Fake {
        calls: Mutex<Vec<(String, String, usize)>>,
    }

    fn sess(id: &str, bot: &str, kind: Option<&str>, title: Option<&str>) -> SessionMeta {
        SessionMeta {
            id: id.into(),
            bot: bot.into(),
            kind: kind.map(str::to_owned),
            status: "idle".into(),
            updated_at_ms: 1_700_000_000_000,
            title: title.map(str::to_owned),
        }
    }

    impl WotsProvider for Fake {
        fn list(&self) -> Vec<WotInfo> {
            vec![
                WotInfo {
                    name: "ada".into(),
                    is_default: true,
                    exists: true,
                    workspace: Some("/bots/ada".into()),
                },
                WotInfo {
                    name: "bob".into(),
                    is_default: false,
                    exists: true,
                    workspace: Some("/bots/bob".into()),
                },
                WotInfo {
                    name: "gone".into(),
                    is_default: false,
                    exists: false,
                    workspace: None,
                },
            ]
        }

        fn status(&self, caller: &str, bot: &str) -> WotStatus {
            self.calls
                .lock()
                .unwrap()
                .push((caller.into(), bot.into(), 0));
            let latest = match bot {
                "ada" => Some(sess("s-ada", "ada", Some("chat"), Some("ada secret plan"))),
                "bob" => Some(sess("s-bob", "bob", Some("chat"), Some("bob secret plan"))),
                _ => None,
            };
            WotStatus {
                name: bot.into(),
                exists: bot == "ada" || bot == "bob",
                is_default: bot == "ada",
                workspace: (bot == "ada" || bot == "bob").then(|| format!("/bots/{bot}")),
                running_sessions: usize::from(bot == "bob"),
                total_sessions: usize::from(latest.is_some()),
                latest,
            }
        }

        fn sessions(&self, caller: &str, bot: &str, limit: usize) -> Vec<SessionMeta> {
            self.calls
                .lock()
                .unwrap()
                .push((caller.into(), bot.into(), limit));
            match bot {
                "ada" => vec![sess("s-ada", "ada", Some("chat"), Some("ada secret plan"))],
                "bob" => vec![sess("s-bob", "bob", Some("chat"), Some("bob secret plan"))],
                _ => Vec::new(),
            }
        }
    }

    fn ctx(d: &TempDir) -> (ToolCtx, Arc<Fake>) {
        let fake = Arc::new(Fake {
            calls: Mutex::new(Vec::new()),
        });
        (
            ToolCtx {
                workspace: d.path().to_path_buf(),
                global_access: false,
                memory: None,
                vault: None,
                jobs: None,
                delegator: None,
                background: None,
                sessions: None,
                wots: Some(WotsCtx {
                    provider: fake.clone(),
                    bot: "ada".into(),
                }),
            },
            fake,
        )
    }

    async fn run(c: &ToolCtx, args: Value) -> ToolResult {
        WotsTool.call(c, args).await
    }

    #[test]
    fn it_is_read_only_and_parallel_safe() {
        assert_eq!(WotsTool.risk(&json!({}), Path::new("/")), Risk::ReadOnly);
        assert!(WotsTool.is_parallel_safe(&json!({}), Path::new("/")));
        assert_eq!(WotsTool.approval_summary(&json!({})), None);
    }

    #[tokio::test]
    async fn list_shows_default_exists_and_gone() {
        let d = TempDir::new();
        let (c, _) = ctx(&d);
        let r = run(&c, json!({"action": "list"})).await;
        assert!(r.ok, "{}", r.output);
        assert!(r.output.contains("@ada (default) — exists"), "{}", r.output);
        assert!(r.output.contains("@bob — exists"), "{}", r.output);
        assert!(
            r.output.contains(
                "@gone — not found — never existed or was deleted; I can't confirm which"
            ),
            "{}",
            r.output
        );
    }

    #[tokio::test]
    async fn status_unknown_bot_says_it_cannot_confirm() {
        let d = TempDir::new();
        let (c, _) = ctx(&d);
        let r = run(&c, json!({"action": "status", "bot": "@zed"})).await;
        assert!(r.ok, "{}", r.output);
        assert!(
            r.output
                .contains("@zed: not found — never existed or was deleted; I can't confirm which"),
            "{}",
            r.output
        );
    }

    #[tokio::test]
    async fn status_shows_own_title_but_never_another_wots() {
        let d = TempDir::new();
        let (c, fake) = ctx(&d);

        let own = run(&c, json!({"action": "status"})).await;
        assert!(own.output.contains("ada secret plan"), "{}", own.output);
        assert!(own.output.contains("the default wot"), "{}", own.output);

        let other = run(&c, json!({"action": "status", "bot": "bob"})).await;
        assert!(other.output.contains("@bob — exists"), "{}", other.output);
        assert!(
            other.output.contains("1 running session(s)"),
            "{}",
            other.output
        );
        assert!(
            !other.output.contains("bob secret plan"),
            "leaked: {}",
            other.output
        );

        // The caller identity is the context's bot, even when the model names another wot.
        let calls = fake.calls.lock().unwrap().clone();
        assert_eq!(calls[1].0, "ada");
        assert_eq!(calls[1].1, "bob");
    }

    #[tokio::test]
    async fn sessions_default_to_self_and_hide_other_titles() {
        let d = TempDir::new();
        let (c, fake) = ctx(&d);

        let own = run(&c, json!({"action": "sessions"})).await;
        assert!(own.output.contains("ada secret plan"), "{}", own.output);

        let other = run(
            &c,
            json!({"action": "sessions", "bot": "bob", "limit": 999}),
        )
        .await;
        assert!(other.output.contains("s-bob"), "{}", other.output);
        assert!(
            !other.output.contains("bob secret plan"),
            "leaked: {}",
            other.output
        );

        let calls = fake.calls.lock().unwrap().clone();
        // sessions() runs status() first (existence check), then sessions() clamped.
        assert!(
            calls
                .iter()
                .any(|(caller, bot, _)| caller == "ada" && bot == "ada")
        );
        assert!(
            calls
                .iter()
                .any(|(caller, bot, n)| caller == "ada" && bot == "bob" && *n == 50)
        );
    }

    #[tokio::test]
    async fn sessions_for_an_unknown_bot_use_the_not_found_wording() {
        let d = TempDir::new();
        let (c, _) = ctx(&d);
        let r = run(&c, json!({"action": "sessions", "bot": "zed"})).await;
        assert!(r.ok, "{}", r.output);
        assert!(
            r.output
                .contains("never existed or was deleted; I can't confirm which"),
            "{}",
            r.output
        );
    }
}
