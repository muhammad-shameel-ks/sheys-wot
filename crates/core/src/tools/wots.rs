//! The `wots` tool: live state about the wots sharing this daemon, and — in
//! attended runs only — creating a new wot at the user's request.
//!
//! Memory and transcripts can be stale (a wot may have been deleted since),
//! so this reads the daemon's current roster and session list. The caller's
//! own identity comes from the context, never from the model: a wot sees its
//! own session titles, but only metadata (never titles) for other wots.

use std::path::Path;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Risk, Tool, ToolCtx, ToolResult, bound};
use crate::llm::ToolSpec;
use wot_protocol::BotAppearance;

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
    /// Create a new persisted wot called `name` with persona `agents_md`.
    /// Never overwrites: an existing name is an error, as is an invalid one
    /// (with the naming rule spelled out so the model can retry).
    fn create(&self, caller: &str, name: &str, agents_md: &str) -> Result<(), String>;
    /// Delete the wot `name` and everything it owns. The provider re-checks
    /// that `caller` is the default wot and that `name` is not (nor busy).
    fn delete(&self, caller: &str, name: &str) -> Result<(), String>;
    /// The current persona (`AGENTS.md`) of the existing wot `name`.
    fn persona(&self, caller: &str, name: &str) -> Result<String, String>;
    /// Replace the persona of the existing wot `name`. The provider re-checks
    /// that `caller` is the default wot. It applies from that wot's next turn.
    fn edit(&self, caller: &str, name: &str, agents_md: &str) -> Result<(), String>;
    /// The wot's saved avatar face (`None` = the app's default face for it).
    fn appearance(&self, _bot: &str) -> Option<BotAppearance> {
        None
    }
    /// Replace `bot`'s face (`None` resets it). The provider re-checks that
    /// `caller` is `bot` itself or the default wot.
    fn set_appearance(
        &self,
        _caller: &str,
        _bot: &str,
        _appearance: Option<BotAppearance>,
    ) -> Result<(), String> {
        Err("changing faces is not available here".into())
    }
}

/// A `face` patch as the model writes it: shape by name or number, the rest as
/// in [`BotAppearance`] (unknown keys ignored, values clamped later).
fn parse_face(v: &Value) -> Result<BotAppearance, String> {
    let mut v = v.clone();
    let Some(obj) = v.as_object_mut() else {
        return Err("`face` must be an object, e.g. {\"mood\": \"happy\"}".into());
    };
    if let Some(name) = obj.get("shape").and_then(Value::as_str) {
        let name = name.trim().to_ascii_lowercase();
        let Some(i) = BotAppearance::SHAPES.iter().position(|s| *s == name) else {
            return Err(format!(
                "unknown shape `{name}` — one of {}",
                BotAppearance::SHAPES.join(", ")
            ));
        };
        obj.insert("shape".into(), json!(i));
    }
    for (key, names) in [
        ("mood", &BotAppearance::MOODS[..]),
        ("accessory", &BotAppearance::ACCESSORIES[..]),
    ] {
        if let Some(raw) = obj.get(key).and_then(Value::as_str) {
            let norm = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
            if !names.contains(&norm.as_str()) {
                return Err(format!(
                    "unknown {key} `{raw}` — one of {}",
                    names.join(", ")
                ));
            }
        }
    }
    for key in ["light", "base"] {
        if let Some(raw) = obj.get(key).and_then(Value::as_str) {
            let ok = raw.len() == 7
                && raw.starts_with('#')
                && raw[1..].chars().all(|c| c.is_ascii_hexdigit());
            if !ok {
                return Err(format!("`{key}` must be a #rrggbb colour, got `{raw}`"));
            }
        }
    }
    serde_json::from_value::<BotAppearance>(v)
        .map(BotAppearance::sanitized)
        .map_err(|e| format!("bad `face`: {e}"))
}

/// One line per set field, for showing a face back to the model.
fn describe_face(a: &BotAppearance) -> String {
    if a.is_empty() {
        return "the app's default face (nothing customised)".into();
    }
    let mut parts = Vec::new();
    if let Some(s) = a.shape {
        parts.push(format!(
            "shape {}",
            BotAppearance::SHAPES.get(s as usize).unwrap_or(&"?")
        ));
    }
    if let Some(v) = &a.light {
        parts.push(format!("light {v}"));
    }
    if let Some(v) = &a.base {
        parts.push(format!("base {v}"));
    }
    if let Some(v) = &a.mood {
        parts.push(format!("mood {v}"));
    }
    if let Some(v) = &a.accessory {
        parts.push(format!("accessory {v}"));
    }
    for (k, v) in [
        ("rotation", a.rotation),
        ("scale", a.scale),
        ("eye_width", a.eye_width),
        ("eye_height", a.eye_height),
        ("eye_spacing", a.eye_spacing),
        ("eye_y", a.eye_y),
        ("eye_round", a.eye_round),
    ] {
        if let Some(v) = v {
            parts.push(format!("{k} {v:.2}"));
        }
    }
    if let Some(cs) = a.corners {
        parts.push(format!(
            "corners [{:.2}, {:.2}, {:.2}, {:.2}]",
            cs[0], cs[1], cs[2], cs[3]
        ));
    }
    parts.join(", ")
}

#[derive(Clone)]
pub struct WotsCtx {
    pub provider: Arc<dyn WotsProvider>,
    /// The calling wot itself; decides whose titles may be shown.
    pub bot: String,
    /// The caller is the default wot: the only one that manages wots.
    pub is_default: bool,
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

/// The naming rule for a new wot, spelled out anywhere the model needs it
/// to retry after an invalid name.
const NAME_RULE: &str = "1-32 characters: a-z, 0-9, '-' or '_', starting with a letter or digit";

fn action_of(args: &Value) -> &str {
    args.get("action").and_then(Value::as_str).unwrap_or("")
}

/// A `face` call that changes something (not just a look).
fn face_writes(args: &Value) -> bool {
    action_of(args) == "face"
        && (args.get("face").is_some_and(|f| !f.is_null())
            || args.get("reset").and_then(Value::as_bool).unwrap_or(false))
}

/// A wot name as the model may type it: `@`-prefixed and mixed-case input is
/// normalised the same way `status`/`sessions` targets are.
fn normalize_name(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('@')
        .trim()
        .to_ascii_lowercase()
}

/// The `AGENTS.md` for a wot created through this tool: the caller's persona
/// verbatim when given, else the standard template built from `description`
/// (or `a helper wot` when none is given).
fn compose_agents_md(caller: &str, name: &str, description: &str, persona: &str) -> String {
    if !persona.trim().is_empty() {
        return persona.to_owned();
    }
    let description = {
        let d = description.trim();
        if d.is_empty() { "a helper wot" } else { d }
    };
    format!(
        "# @{name}\n\nYou are @{name}, a wot created by @{caller} at the user's request.\n\n\
         ## Purpose\n{description}\n\n\
         ## Working notes\n\
         - You share memory with other wots only when you choose to save a memory as shared \
         (plus the shared USER.md note); keep facts about your own tasks private.\n\
         - To reach another wot, start your reply with @name on its own line, e.g. \
         `@name Can you check X?` — only a reply that *starts* with a mention is delivered, \
         and the whole reply goes to that wot.\n\
         - Check live state with `wots list|status|sessions` before saying who exists.\n"
    )
}

pub struct WotsTool {
    /// Creation is an attended-only act: nobody is watching an unattended
    /// run to approve it, so it is withheld there (a tool error, not a card).
    pub allow_create: bool,
    /// Deleting another wot: same conditions as creation (attended, default wot).
    pub allow_delete: bool,
    /// Reading and rewriting a wot's persona: same conditions as creation.
    pub allow_edit: bool,
}

impl Tool for WotsTool {
    fn name(&self) -> &str {
        "wots"
    }

    fn spec(&self) -> ToolSpec {
        let mut create_desc = String::new();
        let mut actions = vec!["list", "status", "sessions", "face"];
        if self.allow_create {
            actions.push("create");
            create_desc.push_str(
                "`create` makes a new persisted wot when the user asks for one: give a \
                 lowercase-hyphenated `name` and optionally a one-line `description` or a \
                 full `persona` (its AGENTS.md). The user approves it with a card first \
                 (in yolo mode it runs without asking), and an existing name is never overwritten. ",
            );
        }
        if self.allow_delete {
            actions.push("delete");
            create_desc.push_str(
                "`delete` permanently removes another wot (persona, workspace, sessions, jobs, \
                 memory) only when the user asked for it: give its `name`. The user approves \
                 every delete with a card naming the wot, even in yolo mode; you cannot delete \
                 the default wot (yourself) or a wot that is running. ",
            );
        }
        if self.allow_edit {
            actions.push("persona");
            actions.push("edit");
            create_desc.push_str(
                "`persona` shows a wot's current persona (its AGENTS.md): read it before an edit. \
                 `edit` replaces a wot's whole persona when the user asks to change it: give its \
                 `name` and the complete new `persona` (not a diff). The user approves every edit \
                 with a card showing the new persona (in yolo mode it runs without asking). \
                 It takes effect from that wot's next turn. ",
            );
        }
        let no_delete = match (self.allow_delete, self.allow_edit) {
            (true, true) => {
                "There is no action to rename a wot: if asked, say you can't do that from here (don't look for another way)."
            }
            (true, false) => {
                "There is no action to rename or edit a wot: if asked, say you can't do that from here (don't look for another way)."
            }
            _ => {
                "There is no action to delete, rename or edit a wot: if asked, say only the default wot can, in a chat the user is watching (don't look for another way)."
            }
        };
        let face_who = if self.allow_delete {
            "your own face or, as the default wot, any wot's (`bot`)"
        } else {
            "your own face only (ask the default wot to change another wot's)"
        };
        ToolSpec {
            name: "wots".into(),
            description: format!(
                "Check the live state of the wots on this daemon. Use this before \
                 answering about another wot or its sessions — memory may be stale (a wot may \
                 have been deleted since). `list` shows every wot and whether it exists; \
                 `status` shows one wot (exists or not, running sessions, latest session); \
                 `sessions` shows recent sessions (titles only for your own sessions). \
                 Sessions for another wot show status and times only — no titles or content; \
                 to reach that wot, start your reply with its @name. \"Not found\" means it never \
                 existed or was deleted and you cannot tell which — say exactly that. \
                 `face` shows or changes the avatar face the user sees for a wot — {face_who} — \
                 when the user asks: pass `face` with only the fields to change (shape: circle| \
                 squircle|blob|sparkle|capsule|diamond|egg|pebble|heart|ghost|cloud|hexagon|clover|burst; light/base: #rrggbb gradient top/bottom; \
                 mood: neutral|happy|sad|angry|surprised|sleepy|wink|love|smug; accessory: \
                 none|crown|halo|glasses|bow|party_hat|antenna|flower; rotation −45..45; \
                 scale 0.55..1; eye_width/eye_height/eye_spacing 0.4..2; eye_y −0.2..0.2; \
                 eye_round 0..1; corners [4× 0..0.65]), or `reset: true`; no `face` just shows it. \
                 {create_desc}{no_delete} `bot` defaults to yourself."
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": actions},
                    "bot": {"type": "string", "description": "status / sessions: which wot (default: you)"},
                    "limit": {"type": "integer", "description": "sessions: how many to show (default 10, max 50)"},
                    "name": {"type": "string", "description": "create: the new wot's name (lowercase-hyphenated, e.g. `nova`); delete / persona / edit: the existing wot — required"},
                    "description": {"type": "string", "description": "create: one line on what the new wot is for"},
                    "persona": {"type": "string", "description": "create: full AGENTS.md persona, used verbatim instead of the description template; edit: the complete new AGENTS.md, replacing the old one"},
                    "face": {"type": "object", "description": "face: only the fields to change, e.g. {\"mood\": \"happy\", \"light\": \"#ffd166\"}"},
                    "reset": {"type": "boolean", "description": "face: back to the app's default face"}
                },
                "required": ["action"]
            }),
        }
    }

    fn risk(&self, args: &Value, _: &Path) -> Risk {
        match action_of(args) {
            "create" | "delete" | "edit" => Risk::Other,
            // Cosmetic and reversible: a workspace-level edit, not a read.
            "face" if face_writes(args) => Risk::WorkspaceWrite,
            _ => Risk::ReadOnly,
        }
    }

    fn is_parallel_safe(&self, args: &Value, _: &Path) -> bool {
        !matches!(action_of(args), "create" | "delete" | "edit") && !face_writes(args)
    }

    /// Every creation is its own decision: the card shows the new wot's name
    /// and persona/description, and "approve for session" never covers it.
    fn session_approvable(&self, args: &Value) -> bool {
        !matches!(action_of(args), "create" | "delete" | "edit")
    }

    fn approval_summary(&self, args: &Value) -> Option<String> {
        if self.allow_delete && action_of(args) == "delete" {
            let name = normalize_name(args.get("name").and_then(Value::as_str).unwrap_or(""));
            let display = if name.is_empty() {
                "?".to_owned()
            } else {
                format!("@{name}")
            };
            return Some(format!(
                "PERMANENTLY DELETE the wot {display}: its persona, workspace, sessions, jobs and private memory. This cannot be undone."
            ));
        }
        if self.allow_edit && action_of(args) == "edit" {
            let name = normalize_name(args.get("name").and_then(Value::as_str).unwrap_or(""));
            let display = if name.is_empty() {
                "?".to_owned()
            } else {
                format!("@{name}")
            };
            let persona = args.get("persona").and_then(Value::as_str).unwrap_or("");
            return Some(bound(
                &format!(
                    "Replace the persona (AGENTS.md) of the wot {display} with:\n{}",
                    persona.trim()
                ),
                6000,
            ));
        }
        if !self.allow_create || action_of(args) != "create" {
            return None;
        }
        let name = normalize_name(args.get("name").and_then(Value::as_str).unwrap_or(""));
        let display = if name.is_empty() {
            "?".to_owned()
        } else {
            format!("@{name}")
        };
        let persona = args.get("persona").and_then(Value::as_str).unwrap_or("");
        let description = args
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        let detail = if !persona.trim().is_empty() {
            format!(
                "Create a new wot {display} with this persona (its AGENTS.md):\n{}",
                persona.trim()
            )
        } else if !description.trim().is_empty() {
            format!(
                "Create a new wot {display} — purpose: {} (a standard helper persona \
                 will be generated from it)",
                description.trim()
            )
        } else {
            format!("Create a new wot {display} (a helper wot)")
        };
        Some(bound(&detail, 1500))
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
                "create" => {
                    if !self.allow_create {
                        return ToolResult::err(
                            "creating wots is not available in unattended runs — a user must \
                             ask for it in a chat they are watching, and approves it there",
                        );
                    }
                    let name =
                        normalize_name(args.get("name").and_then(Value::as_str).unwrap_or(""));
                    if name.is_empty() {
                        return ToolResult::err(format!(
                            "create: `name` is required — give the new wot a name \
                             ({NAME_RULE}); suggest a lowercase-hyphenated name such as \
                             `my-helper`"
                        ));
                    }
                    let description = args
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let persona = args.get("persona").and_then(Value::as_str).unwrap_or("");
                    let agents_md = compose_agents_md(&caller, &name, description, persona);
                    match c.provider.create(&caller, &name, &agents_md) {
                        Ok(()) => ToolResult::ok(format!(
                            "created @{name}. It appears in `wots list` and in the sidebar. \
                             To reach it, start a reply with @{name} (e.g. `@{name} hello`); \
                             the user can also open it directly."
                        )),
                        Err(e) => ToolResult::err(e),
                    }
                }
                "delete" => {
                    if !self.allow_delete {
                        return ToolResult::err(
                            "deleting wots is only available to the default wot, in a chat the \
                             user is watching — ask the user to request it from the default wot",
                        );
                    }
                    let name =
                        normalize_name(args.get("name").and_then(Value::as_str).unwrap_or(""));
                    if name.is_empty() {
                        return ToolResult::err("delete: `name` is required — which wot to delete");
                    }
                    match c.provider.delete(&caller, &name) {
                        Ok(()) => ToolResult::ok(format!("deleted @{name} and all its data.")),
                        Err(e) => ToolResult::err(e),
                    }
                }
                "persona" | "edit" => {
                    if !self.allow_edit {
                        return ToolResult::err(
                            "reading or editing a wot's persona is only available to the default \
                             wot, in a chat the user is watching — ask the user to request it \
                             from the default wot",
                        );
                    }
                    let name =
                        normalize_name(args.get("name").and_then(Value::as_str).unwrap_or(""));
                    if name.is_empty() {
                        return ToolResult::err("`name` is required — which wot");
                    }
                    if action_of(&args) == "persona" {
                        return match c.provider.persona(&caller, &name) {
                            Ok(p) if p.trim().is_empty() => {
                                ToolResult::ok(format!("@{name} has an empty persona"))
                            }
                            Ok(p) => ToolResult::ok(format!("@{name}'s AGENTS.md:\n{p}")),
                            Err(e) => ToolResult::err(e),
                        };
                    }
                    let persona = args.get("persona").and_then(Value::as_str).unwrap_or("");
                    if persona.trim().is_empty() {
                        return ToolResult::err(
                            "edit: `persona` is required — the complete new AGENTS.md (read the \
                             current one with `persona` first and send the whole revised text)",
                        );
                    }
                    match c.provider.edit(&caller, &name, persona) {
                        Ok(()) => ToolResult::ok(format!(
                            "updated @{name}'s persona. It applies from @{name}'s next turn, \
                             in every session."
                        )),
                        Err(e) => ToolResult::err(e),
                    }
                }
                "face" => {
                    let bot = target(&args);
                    if bot != caller && !c.is_default {
                        return ToolResult::err(format!(
                            "you can only change your own face — only the default wot can \
                             change @{bot}'s; ask it with a reply starting `@` + its name"
                        ));
                    }
                    let reset = args.get("reset").and_then(Value::as_bool).unwrap_or(false);
                    let patch = match args.get("face").filter(|f| !f.is_null()) {
                        Some(f) => match parse_face(f) {
                            Ok(p) => Some(p),
                            Err(e) => return ToolResult::err(e),
                        },
                        None => None,
                    };
                    if !reset && patch.is_none() {
                        let now = c.provider.appearance(&bot).unwrap_or_default();
                        return ToolResult::ok(format!("@{bot}'s face: {}", describe_face(&now)));
                    }
                    let next = if reset {
                        None
                    } else {
                        let base = c.provider.appearance(&bot).unwrap_or_default();
                        Some(base.merged(patch.unwrap_or_default()))
                    };
                    match c.provider.set_appearance(&caller, &bot, next.clone()) {
                        Ok(()) => ToolResult::ok(format!(
                            "@{bot}'s face is now: {}. The user sees it in the app within a few \
                             seconds.",
                            describe_face(&next.unwrap_or_default())
                        )),
                        Err(e) => ToolResult::err(e),
                    }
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
        /// (caller, name, agents_md) for every successful create.
        created: Mutex<Vec<(String, String, String)>>,
        /// (caller, name) for every delete that reached the provider.
        deleted: Mutex<Vec<(String, String)>>,
        /// (caller, name, agents_md) for every edit that reached the provider.
        edited: Mutex<Vec<(String, String, String)>>,
        /// Saved faces by wot.
        faces: Mutex<std::collections::HashMap<String, BotAppearance>>,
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

        fn appearance(&self, bot: &str) -> Option<BotAppearance> {
            self.faces.lock().unwrap().get(bot).cloned()
        }

        fn set_appearance(
            &self,
            _caller: &str,
            bot: &str,
            appearance: Option<BotAppearance>,
        ) -> Result<(), String> {
            let mut faces = self.faces.lock().unwrap();
            match appearance {
                Some(a) => faces.insert(bot.into(), a),
                None => faces.remove(bot),
            };
            Ok(())
        }

        fn delete(&self, caller: &str, name: &str) -> Result<(), String> {
            self.deleted
                .lock()
                .unwrap()
                .push((caller.into(), name.into()));
            Ok(())
        }

        fn persona(&self, _caller: &str, name: &str) -> Result<String, String> {
            match name {
                "bob" => Ok("# @bob\nold persona".into()),
                _ => Err(format!("no such wot: @{name}")),
            }
        }

        fn edit(&self, caller: &str, name: &str, agents_md: &str) -> Result<(), String> {
            if name != "bob" && name != "ada" {
                return Err(format!("no such wot: @{name}"));
            }
            self.edited
                .lock()
                .unwrap()
                .push((caller.into(), name.into(), agents_md.into()));
            Ok(())
        }

        fn create(&self, caller: &str, name: &str, agents_md: &str) -> Result<(), String> {
            // Mirror the daemon's naming rule and never-overwrite behaviour.
            let valid = {
                let mut chars = name.chars();
                chars
                    .next()
                    .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                    && name.len() <= 32
                    && chars.all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'
                    })
            };
            if !valid {
                return Err(format!(
                    "invalid wot name `{name}`: a wot name is {NAME_RULE} — suggest a \
                     lowercase-hyphenated name such as `my-helper` and retry"
                ));
            }
            let taken = matches!(name, "ada" | "bob")
                || self
                    .created
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(_, n, _)| n == name);
            if taken {
                return Err(format!(
                    "a wot named @{name} already exists — pick another name"
                ));
            }
            self.created
                .lock()
                .unwrap()
                .push((caller.into(), name.into(), agents_md.into()));
            Ok(())
        }
    }

    fn ctx(d: &TempDir) -> (ToolCtx, Arc<Fake>) {
        let fake = Arc::new(Fake {
            calls: Mutex::new(Vec::new()),
            created: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
            edited: Mutex::new(Vec::new()),
            faces: Mutex::new(std::collections::HashMap::new()),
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
                remote: None,
                wots: Some(WotsCtx {
                    provider: fake.clone(),
                    bot: "ada".into(),
                    is_default: true,
                }),
            },
            fake,
        )
    }

    async fn run(c: &ToolCtx, args: Value) -> ToolResult {
        WotsTool {
            allow_create: true,
            allow_delete: true,
            allow_edit: true,
        }
        .call(c, args)
        .await
    }

    #[tokio::test]
    async fn face_patches_merge_validate_reset_and_respect_who_may_edit() {
        let d = TempDir::new();
        let (mut c, fake) = ctx(&d);
        let r = run(&c, json!({"action": "face"})).await;
        assert!(r.output.contains("default face"), "{}", r.output);

        let r = run(
            &c,
            json!({"action": "face", "face": {"shape": "Capsule", "mood": "happy"}}),
        )
        .await;
        assert!(r.ok, "{}", r.output);
        let r = run(
            &c,
            json!({"action": "face", "face": {"light": "#FFD166", "accessory": "party-hat"}}),
        )
        .await;
        assert!(r.ok, "{}", r.output);
        let saved = fake.faces.lock().unwrap().get("ada").cloned().unwrap();
        assert_eq!(saved.shape, Some(4), "earlier fields kept");
        assert_eq!(saved.mood.as_deref(), Some("happy"));
        assert_eq!(saved.light.as_deref(), Some("#ffd166"));
        assert_eq!(saved.accessory.as_deref(), Some("party_hat"));

        for bad in [
            json!({"shape": "triangle"}),
            json!({"mood": "ecstatic"}),
            json!({"base": "red"}),
            json!("happy"),
        ] {
            let r = run(&c, json!({"action": "face", "face": bad})).await;
            assert!(!r.ok, "{bad} should be refused");
        }

        // The default wot may change another wot's face...
        let r = run(
            &c,
            json!({"action": "face", "bot": "@Bob", "face": {"mood": "sad"}}),
        )
        .await;
        assert!(r.ok, "{}", r.output);
        assert!(fake.faces.lock().unwrap().contains_key("bob"));
        // ...a non-default wot only its own.
        if let Some(w) = c.wots.as_mut() {
            w.is_default = false;
        }
        let r = run(
            &c,
            json!({"action": "face", "bot": "bob", "face": {"mood": "angry"}}),
        )
        .await;
        assert!(!r.ok && r.output.contains("only change your own"));
        assert_eq!(
            fake.faces.lock().unwrap()["bob"].mood.as_deref(),
            Some("sad")
        );

        let r = run(&c, json!({"action": "face", "reset": true})).await;
        assert!(r.ok, "{}", r.output);
        assert!(!fake.faces.lock().unwrap().contains_key("ada"));

        let t = WotsTool {
            allow_create: false,
            allow_delete: false,
            allow_edit: false,
        };
        let look = json!({"action": "face"});
        assert_eq!(t.risk(&look, Path::new("/")), Risk::ReadOnly);
        let edit = json!({"action": "face", "face": {"mood": "wink"}});
        assert_eq!(t.risk(&edit, Path::new("/")), Risk::WorkspaceWrite);
        assert!(t.session_approvable(&edit));
        assert!(!t.is_parallel_safe(&edit, Path::new("/")));
    }

    #[test]
    fn risk_parallel_and_session_approval_by_action() {
        let t = WotsTool {
            allow_create: true,
            allow_delete: true,
            allow_edit: true,
        };
        for action in ["list", "status", "sessions"] {
            let a = json!({"action": action});
            assert_eq!(t.risk(&a, Path::new("/")), Risk::ReadOnly, "{action}");
            assert!(t.is_parallel_safe(&a, Path::new("/")), "{action}");
            assert!(t.session_approvable(&a), "{action}");
            assert_eq!(t.approval_summary(&a), None, "{action}");
        }
        let create =
            json!({"action": "create", "name": "nova", "description": "researches compilers"});
        assert_eq!(t.risk(&create, Path::new("/")), Risk::Other);
        assert!(!t.is_parallel_safe(&create, Path::new("/")));
        assert!(
            !t.session_approvable(&create),
            "every creation gets its own card"
        );
        let summary = t.approval_summary(&create).expect("a card summary");
        assert!(summary.contains("@nova"), "{summary}");
        assert!(
            summary.contains("researches compilers"),
            "the card shows the description: {summary}"
        );
        let persona =
            json!({"action": "create", "name": "@Nova", "persona": "# Nova\nWrites verse."});
        let summary = t.approval_summary(&persona).expect("a card summary");
        assert!(summary.contains("@nova"), "name normalised: {summary}");
        assert!(summary.contains("Writes verse"), "{summary}");
        // Withheld creation shows no card at all, so the gate never asks —
        // the call itself returns the unattended error.
        let unattended = WotsTool {
            allow_create: false,
            allow_delete: false,
            allow_edit: false,
        };
        assert_eq!(unattended.approval_summary(&create), None);
        assert_eq!(unattended.risk(&create, Path::new("/")), Risk::Other);
        // Spec wording: yolo caveat, other-wot sessions are metadata-only,
        // and "not found" must be reported without guessing which case.
        let desc = t.spec().description;
        assert!(
            desc.contains("(in yolo mode it runs without asking)"),
            "{desc}"
        );
        assert!(
            desc.contains("no titles or content")
                && desc.contains("start your reply with its @name")
                && desc.contains("you cannot tell which — say exactly that"),
            "{desc}"
        );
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
    async fn create_from_a_description_composes_the_template_persona() {
        let d = TempDir::new();
        let (c, fake) = ctx(&d);
        let r = run(
            &c,
            json!({"action": "create", "name": "nova", "description": "researches compilers"}),
        )
        .await;
        assert!(r.ok, "{}", r.output);
        assert!(r.output.contains("created @nova"), "{}", r.output);
        assert!(r.output.contains("@nova"), "{}", r.output);
        let created = fake.created.lock().unwrap().clone();
        assert_eq!(created.len(), 1);
        let (caller, name, md) = &created[0];
        assert_eq!((caller.as_str(), name.as_str()), ("ada", "nova"));
        assert!(md.starts_with("# @nova"), "{md}");
        assert!(md.contains("created by @ada"), "{md}");
        assert!(md.contains("## Purpose\nresearches compilers"), "{md}");
        assert!(md.contains("## Working notes"), "{md}");
        assert!(
            md.contains("Check live state with `wots list|status|sessions`"),
            "{md}"
        );

        // No description: the helper default fills the Purpose section.
        let r = run(&c, json!({"action": "create", "name": "helper"})).await;
        assert!(r.ok, "{}", r.output);
        let created = fake.created.lock().unwrap().clone();
        assert!(created[1].2.contains("a helper wot"), "{}", created[1].2);
    }

    #[tokio::test]
    async fn create_with_a_persona_uses_it_verbatim() {
        let d = TempDir::new();
        let (c, fake) = ctx(&d);
        let persona = "# Poet\n\nWrites verse, always in rhyme.\n";
        let r = run(
            &c,
            json!({"action": "create", "name": "poet", "persona": persona, "description": "ignored"}),
        )
        .await;
        assert!(r.ok, "{}", r.output);
        let created = fake.created.lock().unwrap().clone();
        assert_eq!(created[0].2, persona, "the persona is used verbatim");
    }

    #[tokio::test]
    async fn create_rejects_invalid_and_duplicate_names() {
        let d = TempDir::new();
        let (c, fake) = ctx(&d);

        let r = run(&c, json!({"action": "create", "name": "Bad Name!"})).await;
        assert!(!r.ok, "{}", r.output);
        assert!(r.output.contains("1-32 characters"), "{}", r.output);
        assert!(
            r.output.contains("lowercase-hyphenated"),
            "actionable retry hint: {}",
            r.output
        );

        let r = run(&c, json!({"action": "create"})).await;
        assert!(
            !r.ok && r.output.contains("`name` is required"),
            "{}",
            r.output
        );

        let r = run(&c, json!({"action": "create", "name": "ada"})).await;
        assert!(!r.ok, "{}", r.output);
        assert!(r.output.contains("already exists"), "{}", r.output);
        assert!(fake.created.lock().unwrap().is_empty());
    }

    #[test]
    fn delete_is_a_per_call_card_naming_the_wot() {
        let t = WotsTool {
            allow_create: true,
            allow_delete: true,
            allow_edit: true,
        };
        let del = json!({"action": "delete", "name": "@Bob"});
        assert_eq!(t.risk(&del, Path::new("/")), Risk::Other);
        assert!(!t.is_parallel_safe(&del, Path::new("/")));
        assert!(
            !t.session_approvable(&del),
            "never covered by session approval"
        );
        let summary = t.approval_summary(&del).expect("card");
        assert!(
            summary.contains("@bob") && summary.contains("DELETE"),
            "{summary}"
        );
        assert!(t.spec().description.contains("even in yolo mode"));
        // A non-default or unattended wot is not offered the action at all.
        let plain = WotsTool {
            allow_create: false,
            allow_delete: false,
            allow_edit: false,
        };
        let spec = plain.spec();
        assert!(!spec.parameters.to_string().contains("\"delete\""));
        assert_eq!(plain.approval_summary(&del), None);
    }

    #[tokio::test]
    async fn delete_reaches_the_provider_only_when_allowed() {
        let d = TempDir::new();
        let (c, fake) = ctx(&d);
        let ok = run(&c, json!({"action": "delete", "name": "@Bob"})).await;
        assert!(ok.ok, "{}", ok.output);
        assert_eq!(
            fake.deleted.lock().unwrap().clone(),
            [("ada".to_owned(), "bob".to_owned())]
        );
        let none = run(&c, json!({"action": "delete"})).await;
        assert!(!none.ok);
        let withheld = WotsTool {
            allow_create: false,
            allow_delete: false,
            allow_edit: false,
        }
        .call(&c, json!({"action": "delete", "name": "bob"}))
        .await;
        assert!(!withheld.ok && withheld.output.contains("default wot"));
        assert_eq!(fake.deleted.lock().unwrap().len(), 1, "provider not called");
    }

    #[tokio::test]
    async fn create_is_refused_when_withheld_for_unattended_runs() {
        let d = TempDir::new();
        let (c, fake) = ctx(&d);
        let tool = WotsTool {
            allow_create: false,
            allow_delete: false,
            allow_edit: false,
        };
        let r = tool
            .call(
                &c,
                json!({"action": "create", "name": "nova", "description": "x"}),
            )
            .await;
        assert!(!r.ok, "{}", r.output);
        assert!(r.output.contains("unattended"), "{}", r.output);
        assert!(
            fake.created.lock().unwrap().is_empty(),
            "the provider is never called"
        );
        // Reads still work in the same configuration.
        let r = tool.call(&c, json!({"action": "list"})).await;
        assert!(r.ok && r.output.contains("@ada"), "{}", r.output);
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

    #[test]
    fn edit_is_a_per_call_card_showing_the_new_persona() {
        let tool = WotsTool {
            allow_create: true,
            allow_delete: true,
            allow_edit: true,
        };
        let edit = json!({"action": "edit", "name": "@Bob", "persona": "# @bob\nsharper"});
        assert_eq!(tool.risk(&edit, Path::new("/")), Risk::Other);
        assert!(!tool.session_approvable(&edit));
        assert!(!tool.is_parallel_safe(&edit, Path::new("/")));
        let card = tool.approval_summary(&edit).unwrap();
        assert!(card.contains("@bob") && card.contains("sharper"), "{card}");
        let read = json!({"action": "persona", "name": "bob"});
        assert_eq!(tool.risk(&read, Path::new("/")), Risk::ReadOnly);
        let spec = tool.spec();
        assert!(spec.parameters.to_string().contains("\"edit\""));
        let withheld = WotsTool {
            allow_create: false,
            allow_delete: false,
            allow_edit: false,
        };
        assert!(!withheld.spec().parameters.to_string().contains("\"edit\""));
    }

    #[tokio::test]
    async fn persona_and_edit_reach_the_provider_only_when_allowed() {
        let d = TempDir::new();
        let (c, fake) = ctx(&d);
        let read = run(&c, json!({"action": "persona", "name": "@Bob"})).await;
        assert!(
            read.ok && read.output.contains("old persona"),
            "{}",
            read.output
        );
        let empty = run(&c, json!({"action": "edit", "name": "bob"})).await;
        assert!(!empty.ok);
        let ok = run(
            &c,
            json!({"action": "edit", "name": "bob", "persona": "new"}),
        )
        .await;
        assert!(ok.ok, "{}", ok.output);
        assert_eq!(
            fake.edited.lock().unwrap().clone(),
            vec![("ada".into(), "bob".into(), "new".into())]
        );
        let refused = WotsTool {
            allow_create: false,
            allow_delete: false,
            allow_edit: false,
        }
        .call(&c, json!({"action": "edit", "name": "bob", "persona": "x"}))
        .await;
        assert!(!refused.ok);
        assert_eq!(fake.edited.lock().unwrap().len(), 1, "provider not called");
    }
}
