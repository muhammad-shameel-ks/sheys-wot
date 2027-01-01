use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    ApprovalId, BotId, JobInfo, McpServerInfo, ReqId, RunInfo, SecretInfo, SecretRequest,
    SessionId, ToolCallId, TurnId,
};

/// Everything the daemon sends to a client.
///
/// Handshake: `Hello` -> (client sends `Op::Hello`) -> `Snapshot` -> `Delta`...
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
// Snapshots are rare and short-lived, so boxing them would only cost an allocation.
#[allow(clippy::large_enum_variant)]
pub enum ServerMessage {
    Hello {
        protocol_version: u32,
        server_version: String,
    },
    /// Full state of one session at `seq`. Sent on subscribe / reconnect.
    Snapshot {
        session: SessionSnapshot,
        seq: u64,
    },
    /// One appended event from the durable event log. `seq` is per-session,
    /// gap-free and monotonic, so clients can resume with `since_seq`.
    Delta {
        seq: u64,
        session: SessionId,
        event: SessionEvent,
    },
    Bots {
        req_id: ReqId,
        bots: Vec<BotInfo>,
    },
    /// Reply to `Op::ListModels`: every model the provider advertises, with
    /// its reasoning-effort ladder. Empty when the daemon has no key or the
    /// fetch failed (clients fall back to their built-in knowledge).
    Models {
        req_id: ReqId,
        #[serde(default)]
        models: Vec<ModelInfo>,
    },
    /// Reply to `Op::ListProviders`: every discovered provider row, API first
    /// then installed agents. Models are pulled automatically per provider.
    Providers {
        req_id: ReqId,
        #[serde(default)]
        providers: Vec<ProviderInfo>,
    },
    /// Reply to `Op::GetGoUsage`: the account's OpenCode Go rate-limit
    /// windows (only the ones the provider reported), when they were
    /// fetched, and — when they could not be — the error kind
    /// (`invalid_key` | `no_subscription` | `unavailable`) with a
    /// human-readable message. Windows may accompany an error when a
    /// refetch fails after an earlier success (stale value).
    GoUsage {
        req_id: ReqId,
        #[serde(default)]
        windows: Vec<GoWindow>,
        #[ts(type = "number")]
        fetched_at_ms: i64,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        message: Option<String>,
    },
    /// Reply to `Op::GetGreetings`. `name` is the user's first name as memory has it (never the
    /// account name), absent when unknown. `{name}` in a line stands for it.
    Greetings {
        req_id: ReqId,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        lines: Vec<String>,
    },
    /// Reply to `Op::CheckApiKey`. `status` is `"valid" | "invalid" | "no_subscription" | "network"`.
    ApiKeyCheck {
        req_id: ReqId,
        ok: bool,
        status: String,
        #[serde(default)]
        message: String,
        #[serde(default)]
        models: Vec<ModelInfo>,
    },
    /// Reply to `Op::GetRemote`, `Op::SetRemote` and `Op::RevokeDevice`.
    Remote {
        req_id: ReqId,
        remote: crate::RemoteInfo,
    },
    /// Reply to `Op::CheckRemote`: whether the tunnel works, and what to do if not.
    RemoteCheck {
        req_id: ReqId,
        ok: bool,
        message: String,
    },
    /// Reply to `Op::PairDevice`: a secret, single-use link to show as a QR code.
    Pairing {
        req_id: ReqId,
        link: String,
        #[ts(type = "number")]
        expires_at_ms: i64,
    },
    /// Reply to `Op::GetGlobalPrompt` (the user-defined global system prompt; empty when unset).
    GlobalPrompt {
        req_id: ReqId,
        #[serde(default)]
        prompt: String,
    },
    Sessions {
        req_id: ReqId,
        sessions: Vec<SessionSummary>,
    },
    Ack {
        req_id: ReqId,
    },
    /// Reply to the job ops: every job that matched, after the change.
    Jobs {
        req_id: ReqId,
        jobs: Vec<JobInfo>,
    },
    /// Reply to `Op::ListRuns`, newest first.
    Runs {
        req_id: ReqId,
        runs: Vec<RunInfo>,
    },
    /// Reply to every MCP op: the servers `bot` runs, after the change.
    Mcp {
        req_id: ReqId,
        servers: Vec<McpServerInfo>,
    },
    /// Reply to `Op::McpAuth`: open this link in a browser to sign in.
    McpAuth {
        req_id: ReqId,
        url: String,
    },
    /// Reply to `Op::ListSecrets` (names and descriptions only).
    Secrets {
        req_id: ReqId,
        secrets: Vec<SecretInfo>,
    },
    /// Reply to `Op::ListMemory`.
    Memory {
        req_id: ReqId,
        blocks: Vec<MemoryBlockInfo>,
        facts: Vec<MemoryFact>,
        /// Matching past conversation snippets (only when a query was given).
        history: Vec<MemoryMessage>,
        stats: MemoryStats,
    },
    /// Reply to `Op::ListSkills`.
    Skills {
        req_id: ReqId,
        skills: Vec<SkillInfo>,
        changes: Vec<SkillChange>,
    },
    /// Reply to `Op::TidySkills`.
    Tidied {
        req_id: ReqId,
        stale: u32,
        archived: Vec<String>,
        reverted: Vec<String>,
    },
    /// Reply to `Op::Dream`.
    Dreamed {
        req_id: ReqId,
        report: DreamSummary,
    },
    /// Reply to `Op::CreateSession`.
    SessionCreated {
        req_id: ReqId,
        session: SessionId,
    },
    /// A quick chat's title changed (generated in the background or renamed). Unsolicited:
    /// sent only to connections that advertised [`crate::CAP_SESSION_TITLE`] in `Op::Hello`;
    /// old clients never receive it and keep polling `Op::ListSessions`. Clients advertising
    /// [`crate::CAP_CHAT_META`] receive `SessionMeta` instead.
    SessionTitle {
        session: SessionId,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        title_source: Option<String>,
    },
    /// A quick chat's metadata changed live: its title (`title_changed` in the store), pin or
    /// read state. Unsolicited: sent only to connections that advertised
    /// [`crate::CAP_CHAT_META`] in `Op::Hello`, so old clients never receive a message they
    /// cannot parse.
    SessionMeta {
        session: SessionId,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        title_source: Option<String>,
        #[serde(default)]
        pinned: bool,
        #[serde(default)]
        unread: bool,
    },
    /// Reply to `Op::ListWork` and the project ops.
    Work {
        req_id: ReqId,
        projects: Vec<crate::ProjectInfo>,
        workspaces: Vec<crate::WorkspaceInfo>,
        agents: Vec<crate::WorkAgentInfo>,
        terminals: Vec<crate::TerminalInfo>,
    },
    /// Something `Op::ListWork` lists changed. Unsolicited: only with [`crate::CAP_WORK`].
    WorkChanged,
    Branches {
        req_id: ReqId,
        branches: Vec<String>,
    },
    WorkStarted {
        req_id: ReqId,
        workspace: crate::WorkspaceInfo,
        /// The coding agent, when one was asked for.
        #[serde(default)]
        agent: Option<crate::WorkAgentInfo>,
    },
    /// Reply to `Op::ArchiveWorkspace`. Not archived: `warnings` says what would be lost.
    WorkArchive {
        req_id: ReqId,
        archived: bool,
        #[serde(default)]
        warnings: Vec<String>,
    },
    WorkChanges {
        req_id: ReqId,
        changes: crate::WorkChanges,
    },
    WorkFiles {
        req_id: ReqId,
        files: Vec<String>,
        #[serde(default)]
        truncated: bool,
    },
    WorkFile {
        req_id: ReqId,
        path: String,
        /// Absent for binary files.
        #[serde(default)]
        text: Option<String>,
        #[ts(type = "number")]
        size: u64,
        /// Only the start of a large file.
        #[serde(default)]
        truncated: bool,
    },
    Media {
        req_id: ReqId,
        media: Vec<Attachment>,
    },
    ContextUsage {
        req_id: ReqId,
        usage: crate::ContextUsage,
    },
    Terminal {
        req_id: ReqId,
        terminal: crate::TerminalInfo,
    },
    /// New content of a watched terminal. Unsolicited.
    TerminalOutput {
        terminal: String,
        frame: crate::TerminalFrame,
    },
    /// Reply to `Op::WorkTool`.
    WorkTool {
        req_id: ReqId,
        ok: bool,
        output: String,
    },
    Error {
        req_id: Option<ReqId>,
        code: ErrorCode,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum ErrorCode {
    Unauthorized,
    ProtocolMismatch,
    NotFound,
    BadRequest,
    Busy,
    Internal,
}

/// One model the provider advertises, with the effort levels it accepts
/// (wire strings, e.g. `["low", "high", "max"]`). Mirrors core
/// `llm::opencode::ModelInfo`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct ModelInfo {
    pub id: String,
    /// Friendly label from the provider (e.g. `Opus 5.5`), when advertised.
    #[serde(default)]
    pub display_name: Option<String>,
    /// Advertised reasoning efforts, in the provider's order. Empty for
    /// toggle-only reasoning models and non-reasoning models.
    #[serde(default)]
    pub efforts: Vec<String>,
    /// Whether the model reasons at all.
    #[serde(default)]
    pub reasoning: bool,
    /// Context window, when the provider reports one.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub context: Option<u64>,
    /// Backend provider serving this model (`"api"`, `"claude-code"`, `"opencode"`).
    /// `None` from older daemons means the daemon's active configured provider.
    #[serde(default)]
    pub provider: Option<String>,
    /// Input types the model accepts (`text`, `image/png`, `video/mp4`, `application/pdf`, ...),
    /// as the provider lists them. Empty when the provider lists none (the client should then
    /// not assume anything beyond text).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input_types: Vec<String>,
}

fn yes() -> bool {
    true
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// One provider row in the Providers panel: the API flow or an installed
/// agent CLI. `status` is machine-readable so clients can label it; `detail`
/// carries the human bit after ` · ` (plan/subscription, sign-in hint).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct ProviderInfo {
    pub id: String,
    pub name: String,
    /// `api` or `agent` (future ACP providers use the same row shape).
    pub kind: String,
    pub installed: bool,
    /// Can be selected as the active model backend right now.
    pub ready: bool,
    pub selected: bool,
    /// Agents only: offered in the model picker. The user can turn a detected agent off.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Agents only: the executable that was found.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    /// `authenticated` | `available` | `signed_out` | `not_installed` |
    /// `missing_key` | `unsupported` | `disabled` | `error`.
    pub status: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub models: Vec<ModelInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct BotInfo {
    pub id: BotId,
    pub model_role_default: String,
    /// The wot's persona (stored in `AGENTS.md`).
    #[serde(default)]
    pub agents_md: String,
    /// Skills this wot can use (its own plus the shared ones).
    #[serde(default)]
    pub skill_count: u32,
    /// The wot quick chats open with (see `Op::SetDefaultBot`).
    #[serde(default)]
    pub is_default: bool,
    /// The wot's face as the user drew it (`Op::SetBotAppearance`). `None` = the
    /// client's own default face for this name.
    #[serde(default)]
    pub appearance: Option<BotAppearance>,
    /// Free-form name the user gave the wot (`Op::SetBotName`); `id` stays the
    /// handle for @mentions, directories and memory. `None` = show the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

/// How a wot's avatar face ("blob") looks. Purely presentational: the daemon only
/// stores it. Every field is optional: an absent field keeps the client's own default
/// for that wot (derived from its name), so a wot can change just its mood or colour.
/// [`BotAppearance::sanitized`] clamps numbers and drops unknown names/bad colours.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct BotAppearance {
    /// Index into [`BotAppearance::SHAPES`] (0 circle … 13 burst).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<u8>,
    /// Gradient top colour, `#rrggbb`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<String>,
    /// Gradient bottom colour, `#rrggbb`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Corner radii as fractions of the face size (top-left, top-right,
    /// bottom-right, bottom-left), 0.0–0.65. Used by the blob shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corners: Option<[f32; 4]>,
    /// Extra tilt in degrees, −45–45.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f32>,
    /// Body size as a fraction of the avatar box, 0.55–1.0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    /// Eye width / height / spacing multipliers, 0.4–2.0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye_height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye_spacing: Option<f32>,
    /// Eye vertical offset as a fraction of the face size, −0.2–0.2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye_y: Option<f32>,
    /// Eye corner roundness, 0 (square) – 1 (pill).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye_round: Option<f32>,
    /// Resting expression while idle: one of [`BotAppearance::MOODS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood: Option<String>,
    /// Something the face wears: one of [`BotAppearance::ACCESSORIES`]. The
    /// default wot also always wears a crown (drawn by clients, not stored).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accessory: Option<String>,
}

impl BotAppearance {
    pub const SHAPES: [&'static str; 14] = [
        "circle", "squircle", "blob", "sparkle", "capsule", "diamond", "egg", "pebble", "heart",
        "ghost", "cloud", "hexagon", "clover", "burst",
    ];
    pub const MOODS: [&'static str; 9] = [
        "neutral",
        "happy",
        "sad",
        "angry",
        "surprised",
        "sleepy",
        "wink",
        "love",
        "smug",
    ];
    pub const ACCESSORIES: [&'static str; 8] = [
        "none",
        "crown",
        "halo",
        "glasses",
        "bow",
        "party_hat",
        "antenna",
        "flower",
    ];

    /// The same look with every value in range: numbers clamped, non-finite
    /// numbers, bad colours and unknown mood/accessory names dropped.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        fn clamp(v: Option<f32>, lo: f32, hi: f32) -> Option<f32> {
            v.filter(|v| v.is_finite()).map(|v| v.clamp(lo, hi))
        }
        fn hex(v: Option<String>) -> Option<String> {
            let v = v?;
            let v = v.trim();
            (v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit()))
                .then(|| v.to_ascii_lowercase())
        }
        fn named(v: Option<String>, names: &[&str]) -> Option<String> {
            let v = v?.trim().to_ascii_lowercase().replace([' ', '-'], "_");
            names.contains(&v.as_str()).then_some(v)
        }
        self.shape = self.shape.map(|s| s.min(Self::SHAPES.len() as u8 - 1));
        self.light = hex(self.light);
        self.base = hex(self.base);
        self.corners = self.corners.and_then(|cs| {
            cs.iter()
                .all(|c| c.is_finite())
                .then(|| cs.map(|c| c.clamp(0.0, 0.65)))
        });
        self.rotation = clamp(self.rotation, -45.0, 45.0);
        self.scale = clamp(self.scale, 0.55, 1.0);
        self.eye_width = clamp(self.eye_width, 0.4, 2.0);
        self.eye_height = clamp(self.eye_height, 0.4, 2.0);
        self.eye_spacing = clamp(self.eye_spacing, 0.4, 2.0);
        self.eye_y = clamp(self.eye_y, -0.2, 0.2);
        self.eye_round = clamp(self.eye_round, 0.0, 1.0);
        self.mood = named(self.mood, &Self::MOODS);
        self.accessory = named(self.accessory, &Self::ACCESSORIES);
        self
    }

    /// `self` with every field `patch` sets replaced (a partial edit).
    #[must_use]
    pub fn merged(self, patch: Self) -> Self {
        Self {
            shape: patch.shape.or(self.shape),
            light: patch.light.or(self.light),
            base: patch.base.or(self.base),
            corners: patch.corners.or(self.corners),
            rotation: patch.rotation.or(self.rotation),
            scale: patch.scale.or(self.scale),
            eye_width: patch.eye_width.or(self.eye_width),
            eye_height: patch.eye_height.or(self.eye_height),
            eye_spacing: patch.eye_spacing.or(self.eye_spacing),
            eye_y: patch.eye_y.or(self.eye_y),
            eye_round: patch.eye_round.or(self.eye_round),
            mood: patch.mood.or(self.mood),
            accessory: patch.accessory.or(self.accessory),
        }
    }

    /// Nothing set: the client default face.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// An active skill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    /// The instructions (without frontmatter).
    pub body: String,
    /// `wot` (private to this wot) or `shared` (every wot has it).
    pub scope: String,
    #[ts(type = "number")]
    pub updated_at_ms: i64,
    pub loads: u32,
    /// Ratings the wot gave after using it.
    pub wins: u32,
    pub fails: u32,
    /// The latest note about what went wrong or right.
    pub last_note: Option<String>,
    /// Locked by the user: wots cannot change it.
    #[serde(default)]
    pub pinned: bool,
    /// Unused for a month: left out of the wot's prompt index (still loadable).
    #[serde(default)]
    pub stale: bool,
}

/// One change a wot made to a skill. It is already live; it can be reverted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct SkillChange {
    #[ts(type = "number")]
    pub id: i64,
    /// The wot that made the change.
    pub bot: String,
    pub name: String,
    /// `wot` or `shared`.
    pub scope: String,
    /// create | update
    pub kind: String,
    pub reverted: bool,
    pub description: String,
    pub body: String,
    pub reason: String,
    /// Line diff against the previous version (`+`/`-`/space prefixed); empty for new skills.
    pub diff: String,
    #[ts(type = "number")]
    pub created_at_ms: i64,
    /// The session it happened in, or `dream`.
    pub source: Option<String>,
}

/// One always-loaded core note (`user` or `memory`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct MemoryBlockInfo {
    pub name: String,
    pub text: String,
    pub cap_bytes: u32,
    /// Shared by every wot rather than private to this one.
    #[serde(default)]
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct MemoryFact {
    #[ts(type = "number")]
    pub id: i64,
    /// fact | preference | procedure | episode
    pub kind: String,
    pub text: String,
    pub tags: Vec<String>,
    pub importance: u8,
    #[ts(type = "number")]
    pub updated_at_ms: i64,
    pub use_count: u32,
    /// Shared by every wot rather than private to this one.
    #[serde(default)]
    pub shared: bool,
    /// Set when a newer memory replaced this one (it stays as history).
    #[ts(type = "number | null")]
    pub superseded_by: Option<i64>,
    /// The session it was learned in (or `dream`).
    pub source: Option<String>,
    /// Search relevance, when listed by a query.
    pub score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct MemoryMessage {
    pub session: String,
    pub role: String,
    pub text: String,
    #[ts(type = "number")]
    pub ts_ms: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct MemoryStats {
    pub active: u32,
    pub superseded: u32,
    pub messages: u32,
    /// Transcript messages the next dream pass will read.
    pub undigested: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct DreamSummary {
    #[serde(default)]
    pub skills_changed: u32,
    pub added: u32,
    pub superseded: u32,
    pub forgotten: u32,
    pub digested: u32,
    pub rejected: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct SessionSummary {
    pub id: SessionId,
    pub bot: BotId,
    pub status: SessionStatus,
    /// Directory the agent works in (absent for sessions created before workspaces existed).
    pub workspace: Option<String>,
    /// Set when another wot opened this session by @-mentioning this one: that wot.
    #[serde(default)]
    pub peer: Option<BotId>,
    #[ts(type = "number")]
    pub updated_at_ms: i64,
    /// `sub` (delegated sub-agent) or `job` (a job run): shown under their job or run, never in
    /// a chat list. `chat`: a quick chat (own scratch directory, listed under "Chats"). Absent:
    /// an ordinary wot session.
    #[serde(default)]
    pub kind: Option<String>,
    /// Quick chats (`kind = chat`): the chat's title — the generated or user-set title when
    /// there is one, else the opening message shortened. Absent for other sessions.
    #[serde(default)]
    pub title: Option<String>,
    /// Where `title` came from: `auto` (generated) or `user` (renamed). Absent when the title
    /// is still the opening-message fallback or the session is not a quick chat.
    #[serde(default)]
    pub title_source: Option<String>,
    /// Quick chats (`kind = chat`): pinned to the Pinned group at the top of the chat list.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    /// Quick chats (`kind = chat`): marked unread until opened (or a message is sent in it).
    #[serde(default, skip_serializing_if = "is_false")]
    pub unread: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct SessionSnapshot {
    pub id: SessionId,
    pub bot: BotId,
    pub status: SessionStatus,
    pub messages: Vec<Message>,
    pub pending_approvals: Vec<PendingApproval>,
    pub spend: Spend,
    /// Per-session usage counters and context estimates for the usage
    /// panel. Absent on snapshots from older daemons.
    #[serde(default)]
    pub usage: Option<SessionUsage>,
    /// Durable moments in the chat that are not messages (compactions, skills learned), so a
    /// client that connects later can show them where they happened.
    #[serde(default)]
    pub notices: Vec<Notice>,
    /// Secrets the wot is waiting for the user to enter.
    #[serde(default)]
    pub pending_secrets: Vec<SecretRequest>,
    /// Messages waiting for the running turn to end, oldest first.
    #[serde(default)]
    pub queue: Vec<QueuedMessage>,
    /// A phone pairing the wot started that is still open.
    #[serde(default)]
    pub pending_pairing: Option<PairingRequest>,
    /// The wot's current todo list. A finished list is dropped by the user's next message.
    #[serde(default)]
    pub todos: Vec<TodoItem>,
    /// Questions a coding agent waits on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_questions: Vec<crate::WorkQuestion>,
}

/// One line of the wot's todo list (the `todo` tool).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct TodoItem {
    pub text: String,
    pub status: TodoStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct PairingRequest {
    pub id: String,
    #[ts(type = "number")]
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct QueuedMessage {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

/// A file attached to a user message. `path` is the daemon's own copy, inside the session's
/// workspace (`attachments/`), so the wot's file tools can open it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    #[ts(type = "number")]
    pub size: u64,
    pub path: String,
}

/// A file a client asks to attach: a local absolute path. The daemon copies it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct AttachmentInput {
    pub path: String,
}

/// A non-message moment in the conversation, positioned after `at_message` messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct Notice {
    pub at_message: u32,
    /// `compacted` | `skill_learned` | `pairing` | `media_dropped`.
    pub kind: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum SessionStatus {
    Idle,
    Running,
    AwaitingApproval,
    /// Stopped by the stuck detector or a spend cap; needs `Op::Resume`.
    Paused,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct Message {
    pub turn: TurnId,
    pub role: Role,
    pub text: String,
    /// Wall-clock ms (the store's `events.ts_ms`) for this message: a user
    /// message's own event ts; an assistant message's turn-completed ts
    /// when its turn completed (earlier segments of that turn keep their
    /// last delta's ts), so `assistant.ts_ms - user.ts_ms` for the same
    /// turn is the run's worked time. `0` when unknown or the turn never
    /// completed (snapshots written by older daemons carry no timestamp).
    #[serde(default)]
    #[ts(type = "number")]
    pub ts_ms: i64,
    /// Emoji the wot reacted to this message with, in the order they
    /// were added (no duplicates). Empty for assistant messages and
    /// for snapshots written by older daemons. Meaningful on user
    /// messages.
    #[serde(default)]
    pub reactions: Vec<String>,
    /// Files attached to a user message (the daemon's own copies).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct PendingApproval {
    pub id: ApprovalId,
    pub turn: TurnId,
    pub call: ToolCallId,
    pub tool: String,
    /// Human-readable summary of what will happen (command line, file diff, ...).
    pub summary: String,
    /// Whether "approve for this session" may cover later calls of this tool.
    /// False for calls the server never honors for the session (MCP-server
    /// management, anything carrying a secret): clients must not offer it.
    /// Defaults false so approvals logged by older daemons parse uninferred.
    #[serde(default)]
    pub session_approvable: bool,
    /// Display-only label for what "For session" would cover, derived
    /// server-side from (tool, args) at decision time (e.g. `cargo test`,
    /// a write's parent directory, `POST api.example.com`, an exact
    /// interpreter command). Clients must never send it back or trust it
    /// for matching — the daemon recomputes the pattern key itself.
    /// `None` when the call is not session-approvable or no pattern can be
    /// derived; older daemons' approvals parse as `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_pattern: Option<String>,
}

/// One OpenCode Go rate-limit window (`GET /v1/usage`): `key` is
/// `rolling` | `weekly` | `monthly`; `percent` is provider-reported
/// (0–100, fractional); `status` is the provider's word (`ok`,
/// `rate-limited`, ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct GoWindow {
    pub key: String,
    pub percent: f64,
    #[serde(default)]
    pub status: String,
    /// Provider reset instant (RFC 3339), when reported.
    #[serde(default)]
    pub resets_at: Option<String>,
}

/// Usage counters and context estimates for one session, folded from
/// its event log (core) and enriched by the daemon (window, threshold,
/// guard cap, context size). Counters count `ToolCallStarted` events
/// over the active (post-rewind) log; `compaction_saved_total` sums
/// `tokens_before - tokens_after` over `Compacted` and `Shaken` events.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct SessionUsage {
    /// Current context size in tokens (daemon estimate, or the last
    /// provider-reported prompt size as fallback). `None` when unknown.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub context_tokens: Option<u64>,
    /// Resolved context window in tokens.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub window: Option<u64>,
    /// Where `window` came from: `settings` (user-set) or `model`.
    #[serde(default)]
    pub window_source: Option<String>,
    /// Auto-compaction trigger in tokens for `window`.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub compaction_threshold: Option<u64>,
    /// Input+output tokens since the current run started.
    #[serde(default)]
    #[ts(type = "number")]
    pub run_tokens: u64,
    /// Guard run-token cap, when set.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub guard_cap: Option<u64>,
    #[serde(default)]
    #[ts(type = "number")]
    pub tool_calls: u64,
    #[serde(default)]
    #[ts(type = "number")]
    pub skill_calls: u64,
    #[serde(default)]
    #[ts(type = "number")]
    pub mcp_calls: u64,
    /// MCP server names behind `mcp_calls`, in first-use order.
    #[serde(default)]
    pub mcp_servers: Vec<String>,
    /// Total tokens freed by compactions (`tokens_before - tokens_after`).
    #[serde(default)]
    #[ts(type = "number | null")]
    pub compaction_saved_total: Option<u64>,
    /// Most recent compaction's before/after sizes.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub compaction_last_before: Option<u64>,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub compaction_last_after: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct Spend {
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    #[ts(type = "number")]
    pub cached_tokens: u64,
    /// Provider-reported or estimated cost, in micro-USD.
    #[ts(type = "number")]
    pub cost_micro_usd: u64,
}

/// Why a session was auto-paused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum PauseReason {
    /// Semantic stuck detector fired (identical loops, ping-pong, ...).
    Stuck {
        detail: String,
    },
    /// A `--warn-cost` / `--max-cost` style cap was hit.
    SpendCap {
        detail: String,
    },
    /// An unattended run needed approval for something the guardian was not sure about.
    NeedsApproval {
        detail: String,
    },
    /// The guardian blocked three calls in a row within one run; the run
    /// stops instead of letting the model keep probing for a way through.
    GuardianDenied {
        detail: String,
    },
    User,
}

/// How a compaction replaced older history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum CompactMethod {
    /// A provider-native (server-side) compaction.
    Remote,
    /// The discarded history rendered onto bitmap frames and replayed as images (no model call).
    Snap,
    /// A model-written summary.
    Summary,
}

/// The append-only event log entry. The log is the single source of truth;
/// snapshots are derived by folding events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum SessionEvent {
    UserMessage {
        turn: TurnId,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    /// Memories the daemon looked up for this turn's user message. Not shown as a chat bubble;
    /// it is attached to that user message whenever the prompt is rebuilt, so the prefix stays
    /// stable across turns.
    MemoryRecalled {
        turn: TurnId,
        text: String,
        count: u32,
    },
    /// The skill index changed after this session started. Like `MemoryRecalled`, it rides along
    /// with the turn's user message so the system prompt (and its cache) stays untouched.
    SkillsChanged {
        turn: TurnId,
        text: String,
    },
    /// The MCP tools offered to the wot changed (a server was added, removed, refreshed or went
    /// away). Informational: it records when the tool list the model sees changed, which costs
    /// one prompt-cache miss. `tools` is the full list of tool names now offered.
    McpToolsChanged {
        hash: String,
        tools: Vec<String>,
        added: Vec<String>,
        removed: Vec<String>,
    },
    /// A skill was created or improved by background learning (post-task review), not by the
    /// wot's own tool call. Shown in the chat so the user can see the wot learning.
    SkillLearned {
        bot: String,
        name: String,
        /// `create` or `update`.
        kind: String,
        /// `wot` (private) or `shared`.
        scope: String,
        reason: String,
        /// `review` today; the id is the revertible change in the skill log.
        source: String,
        #[ts(type = "number")]
        change_id: i64,
    },
    /// The wot asked the user for a secret (an API key). The turn waits for the answer.
    SecretRequested {
        request: SecretRequest,
    },
    /// The request was answered: `stored`, or declined. The value is never logged.
    SecretResolved {
        id: String,
        stored: bool,
    },
    /// The wot asked the user to pair a phone: show a QR code of the link from
    /// `Op::PairDevice { request: id }` (never in the log). Nothing waits for it.
    PairingRequested {
        request: PairingRequest,
    },
    /// That request is over: `paired`, `expired` or `cancelled`.
    PairingResolved {
        id: String,
        outcome: String,
        /// The phone's own name for itself, when it paired.
        #[serde(default)]
        phone: Option<String>,
    },
    /// The guardian reviewed a call (an autonomous-secret use, an unattended
    /// risky call, or an `Other` call in attended auto mode). Kept for audit
    /// and shown in the chat: `allowed` (it ran), `blocked` (it did not),
    /// `asked` (the user was consulted), or `timed_out` (the guardian did not
    /// answer in time; gated exactly like `asked`).
    GuardianReview {
        call: ToolCallId,
        verdict: String,
        reason: String,
    },
    /// A message sent while a turn was running was put in the queue; it runs when the turn ends.
    /// `id` is the idempotency key the client sent, so it also names the message later.
    MessageQueued {
        id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    /// A provider refused a request that carried inline video, audio or PDFs, so the request
    /// was retried without them (the prompt note names the files, so the wot can open them by
    /// path). Recorded so every later prompt for this model leaves them out too, byte for byte.
    /// `kinds` are `video`, `audio` and `pdf`.
    MediaDropped {
        turn: TurnId,
        model: String,
        kinds: Vec<String>,
        reason: String,
    },
    /// A queued message left the queue: it started running (`sent`) or the user removed it.
    MessageDequeued {
        id: String,
        sent: bool,
    },
    /// The delegating (parent) agent steered a running sub-agent mid-run.
    /// Appended to the sub session's log at send time (its seq is usually
    /// mid-step, between tool calls), with `id` as the append idempotency
    /// key and a fresh `turn` per steer so snapshot/desktop keys never
    /// collide with the running turn. The sub-agent's loop only picks it
    /// up at its next step boundary, and history rebuilds emit it as a
    /// user message only once no tool calls are unresolved — a pure
    /// function of the log, so rebuilds stay byte-identical. The attended
    /// queue above is a different channel (next *turn*, not next step).
    SteerReceived {
        turn: TurnId,
        id: String,
        from_bot: String,
        text: String,
    },
    /// The wot reacted to the user message of `turn` with a single
    /// emoji. Informational: clients fold it onto that message's
    /// `reactions` (see `Message::reactions`); the prompt rebuild
    /// ignores it.
    MessageReacted {
        turn: TurnId,
        emoji: String,
    },
    /// The wot replaced its todo list (empty = cleared). Informational: the prompt rebuild
    /// ignores it, since the `todo` call itself is in the history.
    TodosUpdated {
        todos: Vec<TodoItem>,
    },
    /// Old tool outputs were replaced by short stubs to free context (no model call). Prompt
    /// rebuilds apply the same stubs, so the history stays byte-identical afterwards.
    Shaken {
        calls: Vec<ToolCallId>,
        #[ts(type = "number")]
        tokens_before: u64,
        #[ts(type = "number")]
        tokens_after: u64,
    },
    /// History before `first_kept_seq` was compacted. Everything before it stays in the log (so
    /// clients can still scroll back) but is no longer sent to the model; instead the model sees
    /// `summary` (and `frames`, for snap) followed by the events from `first_kept_seq` on.
    Compacted {
        method: CompactMethod,
        /// Summary text, or for `snap` the reading guide + the plain-text edges of the archive.
        summary: String,
        #[ts(type = "number")]
        first_kept_seq: u64,
        #[ts(type = "number")]
        tokens_before: u64,
        #[ts(type = "number")]
        tokens_after: u64,
        #[serde(default)]
        files_read: Vec<String>,
        #[serde(default)]
        files_modified: Vec<String>,
        /// `snap` only: base64 PNG frames (middle of the archive).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        frames: Vec<String>,
        /// `snap` only: the archive's full text, so a later compaction can re-render it.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        archive: String,
        /// Durable facts/skills saved to memory just before compacting.
        #[serde(default)]
        saved_memories: u32,
        /// What the user asked it to focus on (`/compact <focus>`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        focus: Option<String>,
        /// `true` when triggered by `/compact`, `false` when automatic.
        #[serde(default)]
        manual: bool,
    },
    AssistantTextDelta {
        turn: TurnId,
        text: String,
    },
    AssistantMessageDone {
        turn: TurnId,
    },
    ToolCallStarted {
        turn: TurnId,
        call: ToolCallId,
        tool: String,
        /// Raw JSON arguments as sent by the model.
        #[ts(type = "unknown")]
        args: serde_json::Value,
    },
    ToolCallFinished {
        turn: TurnId,
        call: ToolCallId,
        ok: bool,
        /// Bounded, secret-scrubbed output (never raw megabytes of stdout).
        output: String,
        /// Display-only unified diff of a file change (`edit`/`write`):
        /// `@@ -a,n +b,m @@` hunks of ` `/`-`/`+` lines, bounded and
        /// secret-scrubbed. Never sent to the model; empty for other tools.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        diff: String,
    },
    ApprovalRequested {
        approval: PendingApproval,
    },
    ApprovalResolved {
        approval: ApprovalId,
        approved: bool,
    },
    /// A coding agent (`kind = "work"`) asked the user something and waits.
    QuestionRequested {
        question: crate::WorkQuestion,
    },
    /// It was answered, or declined / withdrawn (`answers` absent).
    QuestionResolved {
        id: String,
        #[serde(default)]
        answers: Option<Vec<Vec<String>>>,
    },
    Usage {
        turn: TurnId,
        spend: Spend,
    },
    Paused {
        reason: PauseReason,
    },
    Resumed,
    TurnCompleted {
        turn: TurnId,
    },
    TurnFailed {
        turn: TurnId,
        message: String,
    },
    /// Conversation state rewound to `to_seq` (events with `seq > to_seq` before this event are
    /// hidden from the active chat and LLM context while remaining in the append-only log).
    Rewound {
        #[ts(type = "number")]
        to_seq: u64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_without_ts_ms_parses_as_zero_and_roundtrips_with_ts() {
        // Old snapshots (before Message.ts_ms) must still parse, with ts 0.
        let old: Message =
            serde_json::from_str(r#"{"turn":"t1","role":"user","text":"hi"}"#).unwrap();
        assert_eq!(old.ts_ms, 0);

        assert!(old.reactions.is_empty(), "old JSON has no reactions field");

        let stamped = Message {
            turn: old.turn.clone(),
            role: Role::Assistant,
            text: "hello".into(),
            ts_ms: 1_700_000_000_000,
            reactions: vec!["👍".into()],
            attachments: vec![],
        };
        let json = serde_json::to_string(&stamped).unwrap();
        assert!(json.contains(r#""ts_ms":1700000000000"#), "json: {json}");
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(back, stamped);
    }

    #[test]
    fn pending_approval_without_session_approvable_parses_as_false() {
        // Approvals logged before the field existed must still parse, and must
        // not claim session approval the server may ignore.
        let old: PendingApproval = serde_json::from_str(
            r#"{"id":"a1","turn":"t1","call":"c1","tool":"mcp","summary":"add server"}"#,
        )
        .unwrap();
        assert!(!old.session_approvable);
        assert_eq!(old.session_pattern, None);
        let mut stamped = old.clone();
        stamped.session_approvable = true;
        stamped.session_pattern = Some("cargo test".into());
        let json = serde_json::to_string(&stamped).unwrap();
        assert!(
            json.contains(r#""session_approvable":true"#),
            "json: {json}"
        );
        assert!(
            json.contains(r#""session_pattern":"cargo test"#),
            "json: {json}"
        );
        let back: PendingApproval = serde_json::from_str(&json).unwrap();
        assert_eq!(back, stamped);
        // `None` stays off the wire so older clients see exactly what they did.
        let mut bare = stamped.clone();
        bare.session_pattern = None;
        let json = serde_json::to_string(&bare).unwrap();
        assert!(!json.contains("session_pattern"), "json: {json}");
        assert_eq!(
            serde_json::from_str::<PendingApproval>(&json).unwrap(),
            bare
        );
    }

    #[test]
    fn guardian_denied_pause_reason_roundtrips() {
        let ev = SessionEvent::Paused {
            reason: PauseReason::GuardianDenied {
                detail: "the guardian blocked 3 calls in a row".into(),
            },
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.contains(r#""kind":"guardian_denied""#), "json: {json}");
        assert!(json.contains("blocked 3 calls"), "json: {json}");
        let back: SessionEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ev);
    }

    #[test]
    fn snapshot_without_usage_parses_as_none_and_roundtrips_with_usage() {
        // Snapshots from older daemons carry no `usage` field.
        let old: SessionSnapshot = serde_json::from_str(
            r#"{"id":"s1","bot":"b1","status":"idle","messages":[],"pending_approvals":[],
                "spend":{"input_tokens":1,"output_tokens":2,"cached_tokens":0,"cost_micro_usd":0}}"#,
        )
        .unwrap();
        assert_eq!(old.usage, None);

        let mut stamped = old.clone();
        stamped.usage = Some(SessionUsage {
            context_tokens: Some(42_000),
            window: Some(128_000),
            window_source: Some("settings".into()),
            compaction_threshold: Some(108_800),
            run_tokens: 7,
            guard_cap: None,
            tool_calls: 3,
            skill_calls: 1,
            mcp_calls: 2,
            mcp_servers: vec!["github".into()],
            compaction_saved_total: Some(900),
            compaction_last_before: Some(1000),
            compaction_last_after: Some(100),
        });
        let json = serde_json::to_string(&stamped).unwrap();
        let back: SessionSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back, stamped);
    }

    #[test]
    fn go_usage_message_roundtrips() {
        let msg = ServerMessage::GoUsage {
            req_id: ReqId("r1".into()),
            windows: vec![GoWindow {
                key: "rolling".into(),
                percent: 12.5,
                status: "ok".into(),
                resets_at: Some("2026-12-09T10:00:00Z".into()),
            }],
            fetched_at_ms: 1_700_000_000_000,
            error: None,
            message: None,
        };
        let json = serde_json::to_string(&msg).unwrap();
        assert!(json.contains(r#""type":"go_usage""#), "json: {json}");
        assert!(json.contains(r#""percent":12.5"#), "json: {json}");
        let back: ServerMessage = serde_json::from_str(&json).unwrap();
        assert_eq!(back, msg);

        let op = crate::Op::GetGoUsage;
        let json = serde_json::to_string(&op).unwrap();
        assert_eq!(json, r#"{"type":"get_go_usage"}"#);
        let back: crate::Op = serde_json::from_str(&json).unwrap();
        assert_eq!(back, op);
    }

    #[test]
    fn steer_received_roundtrips() {
        let ev = SessionEvent::SteerReceived {
            turn: TurnId("steer-turn-1".into()),
            id: "steer-1".into(),
            from_bot: "default".into(),
            text: "focus on tests".into(),
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.contains(r#""type":"steer_received""#), "json: {json}");
        assert!(json.contains(r#""id":"steer-1""#), "json: {json}");
        assert!(json.contains(r#""from_bot":"default""#), "json: {json}");
        assert!(json.contains(r#""turn":"steer-turn-1""#), "json: {json}");
        let back: SessionEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ev);
    }

    #[test]
    fn message_reacted_roundtrips() {
        let ev = SessionEvent::MessageReacted {
            turn: TurnId::new(),
            emoji: "❤️".into(),
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert!(json.contains(r#""type":"message_reacted""#), "json: {json}");
        let back: SessionEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ev);
    }
}
