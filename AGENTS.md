# sheys-wot

A self-hosted, multi-agent daemon in Rust. A **wot** is one named agent ("bot"): it has its own
`AGENTS.md`, workspace, memory and skills, and can message other wots like a teammate. A
long-running daemon (`wotd`) owns all state; the CLI (`wot`) and a web UI are thin clients.
It runs primarily on Linux, is developed on macOS, and talks to an OpenCode Go subscription
(OpenAI-compatible API) today. The design source of truth is
`documents/rust-multi-bot-agent-blueprint.md` (§6 records what is built and why).

## Layout

| Crate | Role |
|---|---|
| `crates/protocol` | Wire types: `Op` (client → daemon), `ServerMessage` / `SessionEvent` (daemon → client). ts-rs generates TypeScript into `apps/web/src/generated/`. |
| `crates/core` | Agent loop, tools, SQLite event log, LLM client, memory, skills. No daemon or UI code. |
| `crates/daemon` | `wotd`: Unix-socket server (NDJSON), WebSocket + web UI server, approvals, wots, @-routing, passive background work. |
| `crates/client` | Daemon connection (handshake, request matching) used by the CLI. |
| `crates/cli` | `wot`: login, models, mode, passive, memory, skills, web, run, daemon control. |
| `apps/web/index.html` | The whole web UI, one vanilla-JS file embedded in `wotd` via `include_str!`. **A testing/debugging UI only, not the final design** (see "UI contract" below). |

## Core ideas

- **Event log is the truth.** Every session is an append-only, gap-free SQLite (WAL) log of
  `SessionEvent`s. Clients fold `hello → snapshot → deltas`; they hold no authority.
- **Prompt-cache discipline.** The system prompt is frozen per session. Anything dynamic (recalled
  memories, skill-index changes) is attached to the *user message* and logged as an event
  (`MemoryRecalled`, `SkillsChanged`), so earlier prompts rebuild byte-identically.
- **Approval modes** `ask | auto | yolo` per tool-call `Risk` (`ReadOnly`, `WorkspaceWrite`,
  `Other`); `tools/safe_bash.rs` is a conservative read-only command classifier.
- **Wots**: `<data>/bots/<name>/` (name `[a-z0-9][a-z0-9_-]{0,31}`). A reply that *starts with*
  `@name` is delivered to that wot (hop cap 8). The daemon never parses the user's composer text;
  the wot itself relays, like a teammate.
- **Memory** (per-wot `memory.db`, shared rows use `bot = '*'`): FTS5/BM25 search, fact
  superseding, recency decay, transcript index, core notes (`USER.md` is one shared file,
  `MEMORY.md` is private), `dream` consolidation, keyword proactive recall. Memories are
  private or *shared*; the wot decides.
- **Skills** are autonomous (no approval queue): `skills/<name>/SKILL.md`, private or shared
  (`<data>/shared/skills`). The `skill` tool saves, patches, loads, rates and shares them. Every
  change is logged with the version it replaced and is revertible. Pinning locks a skill.
- **Passive learning** (on by default, `wot passive off`): a background review after heavy or
  failed turns, idle dreaming, daily model-free housekeeping (stale at 30 days, archive at 90),
  and auto-revert of background edits that make a skill fail more.

- **Compaction** (`crates/core/src/compact/`): long sessions keep going. Trigger: last reported
  prompt size ≥ window − reserve (max(15% of window, 16k)), or a provider "context too long"
  error (compact, retry once), or `/compact [focus]` / `wot compact <session>`. Tiers, cheapest
  first: **shake** (old tool outputs become stubs, no model; `Shaken` event) → **remote**
  (provider-native compaction through `LlmBackend::compact_remote`; none today, the seam for
  Claude/Codex subscriptions) → **snap** (discarded history rendered onto 1568 px bitmap pages and
  replayed as images, no model call, vision models only) → **summary** (pi-style template, updated
  incrementally). Cut points are only at user messages or finished tool results. Before anything
  is discarded, one cheap-model call saves durable facts/skills to memory
  (`memory::dream::curate`). The summary model is `compaction.summary_model` (the cheapest model
  you set) or the default model. A summary is prepared in the background at ~85% of the
  threshold (`PreCache`) so compaction is instant. Settings: `wot compaction ...`.
  Measured on OpenCode Go: image pages cost a fixed ~1.1k (DeepSeek V4.1 Flash) to ~3.3k (Kimi)
  tokens; at 1x glyph size DeepSeek misread digits ("0042"→"0842"), at 2x (default) it read
  everything correctly. Snap is skipped when pages would cost more than ~60% of the text.
  Not built on purpose: branch summaries, idle compaction.

- **Guard** (`core/src/stuck.rs`): between steps the agent pauses a looping run (4 identical
  call+result, 5 identical errors, 6-step ping-pong) with `Paused{stuck}`, or a run over
  `max_run_tokens` with `Paused{spend_cap}`; Resume starts a fresh run. `wot guard ...`.

- **Message queue**: a message sent while a turn runs is not refused; it becomes a
  `message_queued` event (the id is the idempotency key) and runs when the turn completes or fails.
  After a stop or a pause the queue waits. `Op::SendQueuedNow{session,id}` ("send immediately")
  stops the running turn and runs that message first, the rest follow; `Op::RemoveQueued` drops one.
  `SessionSnapshot.queue` carries the pending messages. Per-message `TurnOptions` live in memory
  only. Wot-to-wot deliveries to a busy wot are still refused, not queued.

- **Secret vault** (`core/src/vault.rs`, `<data>/vault/`): API keys wots can *use* but never *read*.
  A wot calls `secret request` (name, description, suggested `hosts`) and the user gets a password
  field (`secret_requested` → `Op::SubmitSecret{session, request, value|null, autonomous, hosts}`);
  the daemon writes the value into the vault (ChaCha20-Poly1305, master key `vault.key` 0600 next
  to `vault.json`) and logs only `secret_resolved{stored}`. Use: `http` (`{{secret:NAME}}` in
  headers/body; https only, no redirects, no private addresses, host must be in the secret's allowed
  hosts) or `bash` (`secrets: ["NAME"]` → env vars for that one command). Every tool output is
  scrubbed of stored values (raw, base64, URL-encoded). Private per wot or `shared`.
  **Autonomy is per secret and the owner's choice** (needs allowed hosts): an *autonomous* secret
  is used without an approval card, so unattended jobs (a daily LinkedIn post) work, but every use
  goes through the **guardian** (`core/src/guardian.rs`): a cheap-model review of the call, the
  secret's stated purpose and the owner's last instructions (never tool output or web content) that
  answers allow / deny / ask and is logged as `guardian_review`. Deny blocks the call; ask (or an
  unreachable/garbled guardian) shows the normal approval card with the guardian's concern. A
  non-autonomous secret always asks and "approve for session" never covers it; `yolo` skips both.
  Hard limits that do not depend on the guardian: host allowlist (http), never-readable values,
  scrubbing. Weak spot: `bash` with an autonomous secret is only judged, not host-pinned. `SecretValue`
  has a redacting `Debug`; ops are not logged. CLI: `wot secret list|set [--auto --host H]|delete`.
  Limits: a same-user process can read the key file (the sandbox is the answer).

- **Background tasks** (`daemon/src/tasks.rs`, `core/src/tools/background.rs`): `bash` with `background: true`
  (optional `name`) starts the command detached (same approval as a normal bash call, output to
  `<data>/tasks/<id>.log`, 12 h cap, max 5 running per wot) and returns a task id at once, so the wot
  keeps chatting. When it ends, `[Background task "x" (id) finished: exited N]` + the scrubbed output
  tail is delivered to the session as a message (queued if the wot is busy). The `task` tool lists,
  reads the output of, and kills a wot's own tasks. In memory only: a daemon restart stops them.
  Sub-agents and job runs have no background tasks. `delegate` with `wait:false` is the same idea for
  sub-agents.
- **Sub-agents and jobs** (`daemon/src/jobs.rs`, `core/src/jobs.rs`, `core/src/tools/{delegate,job}.rs`):
  a *sub-agent* is a fresh, **unattended** run of a wot in a session of its own (`sessions.kind` =
  `sub`/`job`, hidden from chat lists), with the wot's workspace, read-only memory/skills, its
  autonomous secrets, and no job/delegate/messaging tools (no recursion; max 4 running, 3 per wot).
  Its outcome is a `runs` row (`RunInfo`: running/succeeded/failed/blocked/incomplete/cancelled +
  report + transcript session); it ends its report with `STATUS: success|failed - why`. The wot
  starts one with `delegate`, choosing `model`, `effort` and `tools` per spawn (`tools`: `read_only` preset or any of read/write/edit/bash/memory/skill/http; it can only narrow, never add job/delegate/messaging; unset = the wot's own) (waits for the report, or `wait:false` and the report arrives later as a
  message). A running delegate can be steered mid-run with `delegate message` (id + message
  text): the daemon appends a `SteerReceived` event to the sub session and it reaches the
  sub-agent as a user message at its next step boundary (never mid-tool-batch); finished,
  paused or blocked runs reject it. A **job** is cron (5 fields, daemon local time) owned by ONE wot, two kinds, neither
  reports back to the wot: `agent` (a sub-agent does `task` each run; it is given the summaries of
  its last 5 runs and a notes file) and `script` (shell, no AI, optional vault secrets as env vars;
  exit status and output tail recorded). Last 30 runs kept per job; a wot answers "how is job X
  doing?" with `job list` / `job runs`. The daemon ticks every 20 s, advances `next_run` before
  starting (no double fire), catches up one run missed under 12 h, skips older, never overlaps a
  job with its own running run. **Approval model: one approval, at creation** (the wot's `job create`
  card shows the task or the full script; the CLI confirms scripts). After that, unattended runs
  never show approval cards: reads/workspace edits run, anything risky or credentialed goes to the
  guardian (allow / deny → tool error the sub-agent sees / ask → the run stops as `blocked` with
  `Paused{needs_approval}`). Ops: `list_jobs`, `create_job`, `set_job`, `delete_job`, `run_job`,
  `list_runs`, `cancel_run` (replies `jobs`, `runs`). CLI: `wot job list|add|runs|pause|resume|run|cancel|rm`.

- **MCP servers** (`core/src/mcp/`, `daemon/src/mcp.rs`, `cli/src/mcp.rs`): wots get extra tools from MCP
  servers, **global** (`<config>/mcp.json`, every wot) or **per wot** (`<data>/mcp/<wot>.json`; a wot's entry
  wins, `enabled:false` there opts out of a global one). Claude Code's `mcpServers` format is accepted. A server
  is local (`command`/`args`/`env`, stdio child with a scrubbed environment) or remote (`url`/`headers`,
  streamable HTTP, https or localhost), via `rmcp`. The per-wot file lives **outside the workspace** on purpose:
  a wot can edit workspace files unasked, and a server definition is code execution. Env/header values hold
  `{{secret:NAME}}` placeholders resolved from the vault only at connect (HTTP: the secret's allowed hosts must
  include the server's host); literal credentials are refused (`mcp::manage::vet`, shared by tool, daemon, CLI).
  The `core/mcp/hub.rs` `Hub` (one in the daemon) keeps connections per wot and a synchronous `snapshot`;
  `Agent::sync_mcp` runs before **every model step**, so adds, removals, edits to the files, other sessions'
  changes and a server's `tools/list_changed` reach the very next request with **no session restart**. Each change
  is logged as `McpToolsChanged` (costs one prompt-cache miss; list order is stable otherwise). Tools are named
  `mcp__<server>__<tool>`, output is labelled untrusted, risk is `Other` (asks in `ask`/`auto`, guardian when
  unattended) unless the server sets `trust_read_only` *and* marks the tool read-only. The wot's `mcp` tool
  (`list|add|remove|enable|disable|refresh|auth|sign_out`) lets the user say "add this MCP server" loosely: the
  wot works out the definition and scope; **every add/change shows one card with the exact command/URL and is never
  covered by "approve for session"** (`Tool::session_approvable`); not offered to unattended runs. Sub-agents
  get MCP tools via `tools: [mcp_tools]` or `mcp__<server>`. **OAuth** (`mcp/oauth.rs`, rmcp's flow): a 401 or
  `oauth:true` makes the server `needs_auth`; `mcp auth` / `Op::McpAuth` returns a link, the browser returns to the
  loopback web server's `/oauth/callback` (matched by `state`, Host-checked) or the user pastes the address
  (`wot mcp auth-callback`, for a daemon on another machine). Tokens are vault values under the reserved
  `MCP_OAUTH_` prefix: encrypted, never listable, usable or readable by a wot; refresh is automatic; a global
  server shares one sign-in. CLI: `wot mcp list|add|rm|enable|disable|refresh|auth|auth-callback|sign-out`.
- **Quick chats** (`sessions.kind = "chat"`): the app opens straight into a draft chat with the
  *default wot* (`Settings.default_bot`, falls back to the built-in `default` wot; `BotInfo.is_default`;
  `Op::SetDefaultBot`, `wot default-bot`). Nothing exists until the first message: `Op::StartChat{bot?,
  text, idempotency_key, options}` creates the session and sends it in one step (replies
  `SessionCreated`; subscribe with `since_seq: 0` or a snapshot afterwards). `bot` lets the composer's
  switcher chat with any wot; the wot is fixed once the chat has started. A chat is an ordinary
  attended session (own memory read/write, jobs, delegation) with two differences: its workspace is a
  scratch directory `<data>/chats/<session id>/`, and its file tools are **not confined** to it
  (`AgentConfig.global_access`; the vault dir stays off limits; a write outside the workspace is
  `Risk::Other`, so `auto` mode still asks). Memory is the wot's own, so chats and the wot's other
  sessions share it. `SessionSummary.title` = first line of the opening message. `Op::DeleteChat`
  removes an idle chat and its directory (what the wot remembered stays); empty chats left by a crash
  are swept at startup. Only `sub`/`job` kinds are unattended runs (`is_run_kind`).

## UI contract (for whoever builds the real UI)

- App start = quick chat: read `is_default` from `list_bots`, show an empty composer with a wot
  dropdown (default preselected, "make default" -> `set_default_bot`), call `start_chat` on send.
  List `kind = chat` sessions in their own "Chats" section (title + wot tag, delete = `delete_chat`);
  wot sessions (`kind` absent) stay under their wot. Do not remember the last-used wot for new chats.

The current web UI is throwaway. The real one must handle these durable events (all arrive as
`SessionEvent`s and, for late joiners, as `SessionSnapshot.notices`):

- `compacted` (method `remote|snap|summary`, `tokens_before/after`, `summary`, `frames`, `manual`,
  `saved_memories`, `focus`): show a clear "context compacted" marker where it happened, with the
  summary expandable and the token drop; `/compact [focus]` is sent as `Op::Compact`, not a chat
  message. `shaken`: a quiet "freed context" note.
- `skill_learned` (background review created/improved a skill, `change_id` is revertible): show it
  in the chat, ideally with a small animation, and link to the skill diff / revert.
- `message_queued` / `message_dequeued` (`sent`: it started running, else removed): show waiting
  messages with "send now" and remove actions; `queue` in the snapshot for late joiners.
- `paused` with reason `needs_approval`: an unattended run stopped because the guardian was unsure; surface it on the job.
- Sessions with `kind` `sub`/`job` are runs, not chats: show them under their job / run (`list_runs` gives the session id).
- `guardian_review` (`verdict` allowed|blocked|asked, `reason`): show it on the tool call, it is the audit trail for autonomous secrets.
- `secret_requested` (`request`: name, description, shared, hosts) / `secret_resolved`: render a private
  input (password field), send `submit_secret`; never echo the value, never put it in chat; `pending_secrets` in the snapshot for late joiners.
- `mcp_tools_changed` (`added`, `removed`, `tools`): a quiet note that the wot's MCP tool list changed. Server state/management is `Op::ListMcp`/`SetMcp`/... (reply `mcp`); show `needs_auth` with a sign-in button (`Op::McpAuth` → open the returned link).
- Live sub-agent strip (desktop chat view, directly above the composer, below queued rows):
  one row per RUNNING run with `parent_session` == the active session, refreshed via
  `list_runs` — title, resolved `RunInfo.model`/`effort`, daemon-computed `context_pct`
  (percent of window; null renders `—`), elapsed. Cron job runs have no parent and stay
  Jobs-page-only; display-only. Generic chat sends to sub/job run transcripts are rejected
  by the daemon (steering is the parent wot's `delegate message`, never the chat queue).
- `memory_recalled`, `skills_changed`: collapsed context notes attached to the user message.
- Frames in `compacted` are large base64 PNGs; do not render them as chat content.

## Commands

```
just check | test | lint | fmt     # cargo check / test / clippy -D warnings / fmt
just types                          # regenerate TS bindings (cargo test -p wot-protocol)
just install                        # install wot + wotd to ~/.cargo/bin
wot daemon restart                  # needed after installing a new wotd
wot chat "..." [--bot b]            # quick chat from the terminal; wot default-bot [name]
wot web                             # open the UI (default 127.0.0.1:7777)
```

Before finishing a change: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace` must all pass.

## Conventions and gotchas

- Prefer existing dependencies; keep protocol changes backward compatible (`#[serde(default)]` on
  new fields) because a daemon and its clients can be different versions.
- Anything a model produces is data: label recalled text and tool output as untrusted, screen
  secrets before storing (`looks_secret`), never store credentials.
- The web server binds loopback only and checks `Origin`/`Host` (anti-CSRF, DNS rebinding).
- End-to-end testing offline: run `wotd` with `WOT_GO_ROOT` pointing at a fake OpenAI-compatible
  server, plus `WOT_DATA_DIR`, `WOT_CONFIG_DIR`, `WOT_WEB=127.0.0.1:<port>` and
  `OPENCODE_API_KEY=k`. Unix socket paths must be under ~100 bytes, so set `WOT_SOCKET=/tmp/x.sock`.
  Stop the test daemon with `wot daemon stop` under the same env; never `pkill wotd` (that would
  kill the real one).
- macOS has no `timeout`; poll with a loop instead.

## Not built yet

Daily per-wot spend caps, a UI to browse/delete secrets (CLI only now), sandbox (Seatbelt/Landlock), Anthropic/OpenAI subscription
providers (which should implement `compact_remote` and report image support), auth tokens /
pairing / push notifications, a real embedding provider, Git-tracked core notes and skills.
Background dreaming and housekeeping changes are not yet announced in chats (only the post-task
skill review is, via `skill_learned`).
