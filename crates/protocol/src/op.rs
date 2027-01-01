use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    ApprovalId, AttachmentInput, BotAppearance, BotId, McpScope, McpServerSpec, ReqId, SecretValue,
    SessionId, TurnId,
};

/// Everything a client sends to the daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct ClientMessage {
    pub req_id: ReqId,
    pub op: Op,
}

/// Commands a client can submit. The core is UI-agnostic: it only ever sees `Op`s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum Op {
    /// First message on a connection.
    Hello {
        client: String,
        protocol_version: u32,
        /// Per-device token (revocable). `None` on trusted local sockets.
        token: Option<String>,
        /// Additive client features such as `"session_title"` / `"chat_meta"` (see
        /// `CAP_SESSION_TITLE` and `CAP_CHAT_META`). Old clients omit it; the daemon only pushes
        /// opt-in messages to clients that name them here.
        #[serde(default)]
        capabilities: Vec<String>,
    },
    ListBots,
    /// Ask the daemon for the provider's model list with each model's
    /// advertised capabilities (effort ladder, reasoning, context). Replies
    /// `Models`. Brief asks the daemon to fetch it fresh (with its key).
    ListModels,
    /// Ask the daemon to discover model providers: the API provider (key
    /// status + models) and installed agent CLIs (version, sign-in/plan,
    /// available models). Replies `Providers`. Answers are cached for a few
    /// minutes; `refresh` looks again now (after installing or signing in).
    ListProviders {
        #[serde(default)]
        refresh: bool,
    },
    /// Ask the daemon for the account's OpenCode Go rate-limit windows.
    /// Replies `GoUsage` (cached 300s daemon-side).
    GetGoUsage,
    /// Ask for the user's name and personal lines for an empty new chat. Replies `Greetings` at
    /// once with what there is; new lines are written in the background while passive learning
    /// is on and a client asks for them.
    GetGreetings,
    /// Verify an OpenCode Go API key without saving it to disk.
    /// Replies `ApiKeyCheck`.
    CheckApiKey {
        key: String,
    },
    /// Create a wot with its persona (`agents_md` on the wire). `name` is `[a-z0-9][a-z0-9_-]{0,31}`.
    CreateBot {
        name: String,
        agents_md: String,
    },
    /// Replace a wot's persona. Takes effect from the next turn.
    UpdateBot {
        bot: BotId,
        agents_md: String,
    },
    /// Replace (or, with `None`, reset to the client default) a wot's avatar face.
    /// Stored outside the wot's workspace; values are clamped, unset fields keep the
    /// client default. Replies `Ack`.
    SetBotAppearance {
        bot: BotId,
        #[serde(default)]
        appearance: Option<BotAppearance>,
    },
    /// Set (or, with `None`/blank, clear) a wot's display name. The id is unchanged.
    /// Trimmed; control characters and more than 40 characters are refused. Replies `Ack`.
    SetBotName {
        bot: BotId,
        #[serde(default)]
        name: Option<String>,
    },
    /// Delete a wot and everything it owns: persona/workspace directory, sessions, runs, jobs,
    /// private memory and its per-wot MCP config. Refused for the default wot and while the
    /// wot has a running or approval-waiting session. Replies `Ack`. Irreversible.
    DeleteBot {
        bot: BotId,
    },
    /// Read the user-defined global system prompt (never includes the built-in prompt).
    GetGlobalPrompt,
    /// Update (or clear, when empty) the user-defined global system prompt applied to every bot.
    SetGlobalPrompt {
        #[serde(default)]
        prompt: String,
    },
    ListSessions,
    /// Choose the wot quick chats open with (`None` clears it).
    SetDefaultBot {
        #[serde(default)]
        bot: Option<BotId>,
    },
    /// Start a quick chat: create a `chat` session (its own scratch directory, file tools not
    /// confined to it) and send its first message in one step. `bot` defaults to the default wot.
    /// Replies `SessionCreated`; subscribe to it afterwards.
    StartChat {
        #[serde(default)]
        bot: Option<BotId>,
        #[serde(default)]
        text: String,
        idempotency_key: String,
        #[serde(default)]
        options: TurnOptions,
        /// Local files to attach (absolute paths on the daemon's machine). `text` may be empty
        /// when there are attachments. Refused from paired phones.
        #[serde(default)]
        attachments: Vec<AttachmentInput>,
    },
    /// Delete a quick chat (and its scratch directory). Other sessions cannot be deleted; a
    /// running chat is refused.
    DeleteChat {
        session: SessionId,
    },
    /// Pin or unpin a quick chat (`kind = chat`). Pinned chats sit in a Pinned group above the
    /// recency groups. Never changes recency, status, the event log or the prompt. Replies `Ack`.
    SetChatPinned {
        session: SessionId,
        pinned: bool,
    },
    /// Mark a quick chat unread (or read). Only `kind = chat`; never changes recency, status,
    /// the event log or the prompt. Replies `Ack`.
    SetChatUnread {
        session: SessionId,
        unread: bool,
    },
    /// Rename a quick chat (`kind = chat`), or with `None`/blank return to the fallback title.
    /// The daemon trims, makes it one line, strips control characters, caps the length and
    /// refuses text that looks like a secret. Replies `Ack`.
    RenameChat {
        session: SessionId,
        #[serde(default)]
        title: Option<String>,
    },
    /// A wot's memory: core notes, archival memories (newest/most important first, or the best
    /// matches for `query`) and, with a query, matching past conversations.
    ListMemory {
        bot: BotId,
        #[serde(default)]
        query: Option<String>,
    },
    /// Mark an archival memory as wrong/unwanted. It stops being recalled but is kept on record.
    ForgetMemory {
        bot: BotId,
        #[ts(type = "number")]
        id: i64,
    },
    /// Replace a core note (`user` or `memory`). Takes effect for new sessions.
    SetMemoryBlock {
        bot: BotId,
        block: String,
        text: String,
    },
    /// List a wot's skills and skill proposals.
    ListSkills {
        bot: BotId,
    },
    /// Undo one skill change (restores what it replaced, or removes a skill it created).
    RevertSkillChange {
        bot: BotId,
        #[ts(type = "number")]
        id: i64,
    },
    /// Share a skill with every wot (`shared`) or make it private to `bot` again.
    MoveSkill {
        bot: BotId,
        name: String,
        shared: bool,
    },
    /// Share a memory with every wot (`shared`) or make it private to `bot` again.
    MoveMemory {
        bot: BotId,
        #[ts(type = "number")]
        id: i64,
        shared: bool,
    },
    /// Lock a skill against changes by wots and background passes (or unlock it).
    PinSkill {
        bot: BotId,
        name: String,
        pinned: bool,
    },
    /// Run skill housekeeping now: archive long-unused skills, undo background edits that hurt.
    TidySkills {
        bot: BotId,
    },
    /// Remove a skill from use (kept on disk under `skills/.removed/`).
    DeleteSkill {
        bot: BotId,
        name: String,
    },
    /// Compact a session's history now (`/compact [focus]`): the same tiers as the automatic
    /// trigger, but forced. Refused while a turn is running.
    Compact {
        session: SessionId,
        #[serde(default)]
        focus: Option<String>,
    },
    /// Run a consolidation ("dream") pass over the transcript the wot has not digested yet.
    Dream {
        bot: BotId,
    },
    /// Create a session. `workspace` is the directory the agent works in;
    /// when omitted the bot's own workspace is used.
    CreateSession {
        bot: BotId,
        #[serde(default)]
        workspace: Option<String>,
    },
    /// Subscribe to a session. Without `since_seq` the daemon sends an `Ack`, a
    /// `Snapshot`, then live `Delta`s. With `since_seq` it skips the snapshot and
    /// replays every `Delta` with `seq > since_seq` before going live (fast resume).
    Subscribe {
        session: SessionId,
        since_seq: Option<u64>,
    },
    Unsubscribe {
        session: SessionId,
    },
    /// Submit a user message. Idempotent on `idempotency_key`. While a turn is running the message
    /// is queued (see `MessageQueued`) and runs when the turn ends.
    SendMessage {
        session: SessionId,
        #[serde(default)]
        text: String,
        idempotency_key: String,
        #[serde(default)]
        options: TurnOptions,
        /// Local files to attach (absolute paths on the daemon's machine); see `StartChat`.
        #[serde(default)]
        attachments: Vec<AttachmentInput>,
    },
    /// "Send immediately": take a queued message out of the queue and run it now, stopping the
    /// running turn first. The rest of the queue follows after it.
    SendQueuedNow {
        session: SessionId,
        id: String,
    },
    /// Drop a queued message.
    RemoveQueued {
        session: SessionId,
        id: String,
    },
    /// Answer a wot's request for a secret: the value, or `None` to decline. Not logged.
    SubmitSecret {
        session: SessionId,
        request: String,
        #[serde(default)]
        value: Option<SecretValue>,
        /// Let the wot use it without asking every time (a guardian reviews each use).
        #[serde(default)]
        autonomous: bool,
        /// Where it may be sent; `None` keeps what the wot suggested.
        #[serde(default)]
        hosts: Option<Vec<String>>,
    },
    /// Stored secrets visible to `bot` (its own and the shared ones). Names only.
    ListSecrets {
        bot: BotId,
    },
    /// Store a secret ahead of time. `shared` makes it visible to every wot.
    SetSecret {
        bot: BotId,
        name: String,
        value: SecretValue,
        #[serde(default)]
        description: String,
        #[serde(default)]
        shared: bool,
        #[serde(default)]
        autonomous: bool,
        #[serde(default)]
        hosts: Vec<String>,
    },
    DeleteSecret {
        bot: BotId,
        name: String,
        #[serde(default)]
        shared: bool,
    },
    /// MCP servers `bot` runs (global ones and its own) and how each is doing.
    ListMcp {
        bot: BotId,
    },
    /// Add or replace an MCP server. Takes effect at once (the wot's next step); no restart.
    SetMcp {
        bot: BotId,
        scope: McpScope,
        name: String,
        spec: McpServerSpec,
    },
    RemoveMcp {
        bot: BotId,
        scope: McpScope,
        name: String,
    },
    /// Switch a server off or on. For a global server, `scope: wot` switches it for that wot only.
    SetMcpEnabled {
        bot: BotId,
        scope: McpScope,
        name: String,
        enabled: bool,
    },
    /// Start an OAuth sign-in for a remote MCP server. Replies with the link to open in a browser.
    McpAuth {
        bot: BotId,
        name: String,
    },
    /// Finish a sign-in by hand: the address the browser was sent to after the provider's page
    /// (for when the daemon is not on the machine with the browser, so the redirect did not arrive).
    McpAuthCallback {
        url: String,
    },
    /// Forget a server's stored sign-in.
    McpSignOut {
        bot: BotId,
        name: String,
    },
    /// Reconnect and re-read tool lists; `force` restarts every server.
    RefreshMcp {
        bot: BotId,
        #[serde(default)]
        force: bool,
    },
    /// Jobs (all, or one wot's).
    ListJobs {
        #[serde(default)]
        bot: Option<BotId>,
    },
    /// Create a job for `bot`, run whenever the 5-field `cron` (daemon local time) matches.
    /// `kind` `agent`: a sub-agent does `task`. `kind` `script`: `script` runs with no AI.
    CreateJob {
        bot: BotId,
        name: String,
        kind: String,
        cron: String,
        #[serde(default)]
        task: String,
        #[serde(default)]
        script: String,
        #[serde(default)]
        secrets: Vec<String>,
    },
    /// Pause or resume a job (by id).
    SetJob {
        id: String,
        enabled: bool,
    },
    DeleteJob {
        id: String,
    },
    /// Run a job now, without changing its timetable.
    RunJob {
        id: String,
    },
    /// Recent runs, newest first: of one job, of one wot, or all.
    ListRuns {
        #[serde(default)]
        job: Option<String>,
        #[serde(default)]
        bot: Option<BotId>,
        #[serde(default)]
        limit: Option<u32>,
    },
    /// Stop a running sub-agent.
    CancelRun {
        id: String,
    },
    /// Answer a pending approval card.
    Approve {
        approval: ApprovalId,
        decision: ApprovalDecision,
    },
    /// Cancel the running turn.
    Cancel {
        session: SessionId,
    },
    /// Resume a session paused by the stuck detector or a spend cap.
    Resume {
        session: SessionId,
    },
    /// Rewind conversation history before `turn` (or the last user turn when omitted).
    /// Append-only: logs `SessionEvent::Rewound` without deleting history.
    Undo {
        session: SessionId,
        #[serde(default)]
        turn: Option<TurnId>,
    },
    /// Rewind before `turn` and re-submit `text` as a new turn.
    EditMessage {
        session: SessionId,
        turn: TurnId,
        text: String,
        idempotency_key: String,
        #[serde(default)]
        options: TurnOptions,
    },
    /// Remote access: whether it is on, where, and which phones are paired. Replies `Remote`.
    GetRemote,
    /// Turn remote access on or off. `None` keeps the saved address / port. Replies `Remote`.
    SetRemote {
        enabled: bool,
        /// Public address phones connect to (`wss://...`), forwarded to `port` on this machine.
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        port: Option<u16>,
    },
    /// Prove that the public address reaches this computer. Replies `RemoteCheck`.
    CheckRemote,
    /// Make a one-time pairing link. Replies `Pairing`. Refused while remote access is off.
    PairDevice {
        /// The id of a wot's `pairing_requested`: get the link made for it, not a new one.
        #[serde(default)]
        request: Option<String>,
    },
    /// Unpair a phone and drop its connection. Replies `Remote`.
    RevokeDevice {
        id: String,
    },
    /// Debug reset: delete every wot, session, job/run, memory, shared
    /// skill, background task log, per-wot MCP config and vault secret,
    /// then recreate the built-in `default` wot fresh. Login credentials
    /// and config-dir settings (global MCP config, models) are kept so
    /// the user does not sign in again. Replies `Ack`.
    WipeAllData,
    /// Everything in Work. Replies `Work`; `WorkChanged` says when to ask again.
    ListWork,
    /// Add a folder to Work (the same folder twice is the same project). Replies `Work`.
    AddProject {
        path: String,
    },
    /// Take a project out of Work. Its folder stays; refused while it has workspaces. Replies `Work`.
    RemoveProject {
        project: String,
    },
    /// Branches a worktree can start from, most recent first. Replies `Branches`.
    ListBranches {
        project: String,
    },
    /// Make (or reuse) a workspace and optionally start a coding agent in it. Replies `WorkStarted`.
    /// A repeated `idempotency_key` replies with the first result.
    StartWork {
        project: String,
        placement: crate::WorkPlacement,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        agent: Option<crate::WorkAgentSpec>,
        idempotency_key: String,
    },
    RenameWorkspace {
        workspace: String,
        title: String,
    },
    /// Stop everything in a workspace and remove it (a worktree's directory too; its branch
    /// stays). Without `force` nothing happens when work would be lost. Replies `WorkArchive`.
    ArchiveWorkspace {
        workspace: String,
        #[serde(default)]
        force: bool,
    },
    /// Stop a coding agent and take it out of its workspace. Replies `Ack`.
    ArchiveWorkAgent {
        session: SessionId,
    },
    /// Answer a `question_requested`: for each prompt the chosen labels or free text.
    /// `None` declines. Replies `Ack`.
    AnswerQuestion {
        session: SessionId,
        question: String,
        #[serde(default)]
        answers: Option<Vec<Vec<String>>>,
    },
    /// What changed in a workspace. Replies `WorkChanges`.
    GetWorkChanges {
        target: crate::WorkTarget,
    },
    /// Files whose path matches `query` (all when empty), best match first. Replies `WorkFiles`.
    ListFiles {
        target: crate::WorkTarget,
        #[serde(default)]
        query: String,
    },
    /// Read one file, by its path relative to the target. Replies `WorkFile`.
    ReadFile {
        target: crate::WorkTarget,
        path: String,
    },
    /// Images, video, audio and PDFs attached to or made in a session, newest first. Replies `Media`.
    ListMedia {
        session: SessionId,
    },
    /// What fills a session's context. Replies `ContextUsage`.
    GetContextUsage {
        session: SessionId,
    },
    /// Start a shell in a workspace. Replies `Terminal`.
    OpenTerminal {
        target: crate::WorkTarget,
        cols: u16,
        rows: u16,
    },
    /// Send `TerminalOutput` for this terminal to this connection, starting with a full frame.
    WatchTerminal {
        terminal: String,
    },
    UnwatchTerminal {
        terminal: String,
    },
    /// Bytes typed into a terminal, base64. No reply unless it fails.
    TerminalInput {
        terminal: String,
        data: String,
    },
    ResizeTerminal {
        terminal: String,
        cols: u16,
        rows: u16,
    },
    /// Look `lines` above the live screen (0 = live) on this connection.
    ScrollTerminal {
        terminal: String,
        lines: u32,
    },
    CloseTerminal {
        terminal: String,
    },
    /// A coding agent calls one of its wot tools. Only on a connection that said `Hello` with the
    /// agent's own token; who is calling comes from that token. Replies `WorkTool`.
    WorkTool {
        name: String,
        #[ts(type = "unknown")]
        args: serde_json::Value,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum ApprovalDecision {
    ApproveOnce,
    ApproveForSession,
    Deny,
}

/// Thinking effort for one turn. `Auto` means "don't send the parameter";
/// `None` is the explicit wire `"none"` (thinking off) some models advertise.
/// The rest mirror the per-model ladders the provider advertises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum EffortChoice {
    Auto,
    None,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

/// How much the agent may do without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub enum ApprovalMode {
    /// Reads and read-only shell commands run freely; edits and other commands ask.
    Ask,
    /// Like `Ask`, plus file writes/edits inside the workspace run freely.
    Auto,
    /// Never ask. Only for sandboxed, disposable workspaces.
    Yolo,
}

/// Per-turn overrides. Anything left unset falls back to the user's saved settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../../apps/web/src/generated/")]
pub struct TurnOptions {
    /// Model fallback chain; empty means the saved default model.
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub effort: Option<EffortChoice>,
    #[serde(default)]
    pub max_steps: Option<u32>,
    #[serde(default)]
    pub mode: Option<ApprovalMode>,
    /// Provider override (`"api"`, `"claude-code"`, `"opencode"`, `"omp"`); `None` uses saved settings.
    #[serde(default)]
    pub provider: Option<String>,
}
