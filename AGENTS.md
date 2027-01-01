# sheys-wot

A self-hosted, multi-agent daemon in Rust. A **wot** is one named agent ("bot") with its own
`AGENTS.md`, workspace, memory and skills that can message other wots like a teammate. A
long-running daemon (`wotd`) owns all state; the CLI (`wot`), native desktop app and throwaway
web UI are thin clients. Runs primarily on Linux, developed on macOS, talks to an OpenCode Go
subscription (OpenAI-compatible API) today. Planning notes: the maintainer's local
`documents/rust-multi-bot-agent-blueprint.md` (git-ignored, not in the public repo; §6 records what
is built and why); this file is the public source of truth. Desktop visual design lock:
`docs/design.md`.

**Design goal: minimal resource footprint — as low, fast and small as possible, yet powerful.**
Custom Rust daemon (`tokio` + SQLite WAL; target <15 MB idle RAM, ~0% idle CPU) and a custom
Rust-based UI (`apps/desktop`, Anomaly Rune GPU-rendered: no webview/Electron, no tokio in the UI
process). Every change must earn its RAM/CPU/disk/binary cost: reuse existing dependencies, add
no heavy ones, no needless allocation/copy/compute, no background work nobody asked for.

## Layout

| Crate / app | Role |
|---|---|
| `crates/protocol` | Wire types: `Op` (client → daemon), `ServerMessage` / `SessionEvent` (daemon → client). ts-rs generates TypeScript into `apps/web/src/generated/`. |
| `crates/core` | Agent loop, tools, SQLite event log, LLM client, memory, skills, vault, guardian, MCP. No daemon or UI code. |
| `crates/daemon` | `wotd`: Unix-socket server (NDJSON), WebSocket + web UI server, approvals, wots, @-routing, jobs, background work. |
| `crates/remote` | End-to-end encryption for paired phones (Noise IK records, pairing link). No I/O. |
| `crates/client` | Daemon connection (handshake, request matching) used by the CLI. |
| `crates/cli` | `wot`: login, models, mode, passive, memory, skills, web, run, daemon control, jobs, mcp, secrets. |
| `apps/desktop` | The real UI: native Rune app (`wot-desktop`), connects over the Unix socket. **Own Cargo workspace** (not in the root one, so Rune's git-pinned patches never slow the daemon gates). |
| `apps/web/index.html` | Throwaway testing/debug web UI: one vanilla-JS file embedded in `wotd` via `include_str!`. Not the final design. |

## Core ideas

- **Event log is the truth.** Every session is an append-only, gap-free SQLite (WAL) log of
  `SessionEvent`s. Clients fold `hello → snapshot → deltas`; they hold no authority.
- **Prompt-cache discipline.** The system prompt is frozen per session. Dynamic things (recalled
  memories, skill-index changes) attach to the *user message* and are logged
  (`MemoryRecalled`, `SkillsChanged`), so earlier prompts rebuild byte-identically.
- **Approval modes** `ask | auto | yolo` per tool-call `Risk` (`ReadOnly`, `WorkspaceWrite`,
  `Other`); `tools/safe_bash.rs` classifies read-only bash conservatively.
- **Wots** live in `<data>/bots/<name>/` (name `[a-z0-9][a-z0-9_-]{0,31}`). A reply that *starts
  with* `@name` is delivered to that wot (hop cap 8). The daemon never parses composer text; the
  wot relays like a teammate.
- **Model output is data.** Label recalled text and tool output untrusted, screen secrets before
  storing (`looks_secret`), never store credentials.

## Features (implementation map)

- **Memory** (`core/src/memory/`, per-wot `memory.db`): FTS5/BM25, fact superseding, recency
  decay, transcript index, core notes (`USER.md` shared, `MEMORY.md` private), `dream`
  consolidation, keyword proactive recall; rows private or shared (`bot = '*'`).
- **Skills** (autonomous, no approval queue): `skills/<name>/SKILL.md`, private or shared
  (`<data>/shared/skills`). `skill` tool saves, patches, loads, rates, shares; changes are
  versioned and revertible; pinning locks.
- **Passive learning** (default on, `wot passive off`): post-turn review, idle dreaming, daily
  model-free housekeeping, auto-revert of background skill edits that worsen failures.
- **Compaction** (`core/src/compact/`): triggers are last prompt size ≥ window − reserve
  (max(15%, 16k)), provider "context too long" (retry once), `/compact [focus]` (`Op::Compact`).
  Tiers cheapest first: **shake** (stub old tool output, `Shaken`) → **remote**
  (`LlmBackend::compact_remote`, seam for subscriptions) → **snap** (discarded history as
  1568 px bitmap pages, vision models only) → **summary** (incremental). Cuts only at user
  messages or finished tool results; cheap-model curate to memory before discarding
  (`memory::dream::curate`); summary pre-warmed at ~85% (`PreCache`). Settings `wot compaction`.
- **Guard** (`core/src/stuck.rs`): pauses looping runs (4 identical call+result, 5 identical
  errors, 6-step ping-pong) as `Paused{stuck}`, or over `max_run_tokens` as
  `Paused{spend_cap}`; Resume starts fresh. `wot guard`.
- **Message queue**: messages sent during a turn become `message_queued` (id is idempotency
  key) and run after it completes/fails; after stop/pause they wait. `Op::SendQueuedNow` stops the
  turn and runs that message first; `Op::RemoveQueued` drops it; `SessionSnapshot.queue` carries
  pending ones. Per-message `TurnOptions` are memory-only. Wot-to-wot delivery to a busy wot is
  still refused, not queued.
- **Secret vault** (`core/src/vault.rs`, `<data>/vault/`): API keys wots *use* but never *read*.
  `secret request` → user password field (`secret_requested` / `Op::SubmitSecret`); stored
  ChaCha20-Poly1305 (key `vault.key` 0600), ops not logged, values scrubbed from all tool output.
  Use via `http` (`{{secret:NAME}}` in headers/body; https only, no redirects/private addresses,
  host in secret's allowed hosts) or `bash` (`secrets: [...]` → env for one command). Per-secret
  autonomy (needs hosts) routes every use through the **guardian** (`core/src/guardian.rs`): a
  cheap-model review of call + purpose + owner's last instructions (never tool output/web
  content), allowing by default with hard and soft deny rules → allow / deny / ask, logged as `guardian_review`. Non-autonomous secrets always ask
  and "approve for session" never covers them; `yolo` skips both. Hard limits: host allowlist,
  unreadable values, scrubbing. `bash` with an autonomous secret is judged, not host-pinned.
  CLI `wot secret list|set [--auto --host H]|delete`.
- **Todos** (`core/src/tools/todo.rs`): `todo` replaces the wot's whole list; intercepted in `agent.rs` like `react`,
  logged as `TodosUpdated`. Attended sessions only. An unfinished list is appended to a `Compacted` summary.
- **Background tasks** (`daemon/src/tasks.rs`, `core/src/tools/background.rs`): `bash`
  `background: true` (optional `name`) detaches (same approval as bash, log
  `<data>/tasks/<id>.log`, 12 h cap, max 5 running per wot) and returns an id; completion
  message with scrubbed tail is delivered to the session (queued if busy). `task` tool lists,
  reads, kills own tasks. Memory-only (daemon restart stops them); no background tasks in
  sub-agents/jobs. `delegate wait:false` is the same for sub-agents.
- **Sub-agents & jobs** (`daemon/src/jobs.rs`, `core/src/jobs.rs`, `core/src/tools/{delegate,job}.rs`):
  sub-agent = fresh **unattended** run of a wot (`sessions.kind` = `sub`/`job`, hidden from chat
  lists) with the wot's workspace, read-only memory/skills, autonomous secrets, no
  job/delegate/messaging tools (max 4 running, 3 per wot). Outcome is a `runs` row (`RunInfo`:
  running/succeeded/failed/blocked/incomplete/cancelled + report + transcript session); report = the final message only,
  ends `STATUS: success|failed - why`. `delegate` picks `model`/`effort`/`tools` (narrow-only,
  never adds job/delegate/messaging), waits or `wait:false`; running sub-agents can be steered via
  `delegate message` (arrives at next step boundary, `SteerReceived`; finished/paused/blocked
  reject). A **job** is per-wot cron (5 fields, daemon local time), two kinds, neither reports
  back: `agent` (sub-agent does `task`, gets summaries of last 5 runs + notes file) or `script`
  (shell, optional vault secrets as env; exit status + output tail). Last 30 runs kept; ticks
  every 20 s, advances `next_run` before starting, catches up one run missed under 12 h, never
  overlaps itself. **One approval at creation** (job create card shows task or full script); then
  reads/workspace edits run, risky/credentialed go to guardian (deny → tool error; ask → run
  stops `blocked` with `Paused{needs_approval}`). Ops: `list_jobs`, `create_job`, `set_job`,
  `delete_job`, `run_job`, `list_runs`, `cancel_run`. CLI: `wot job list|add|runs|pause|resume|run|cancel|rm`.
- **Agent CLIs as providers** (`core/src/llm/agents.rs`, `claude_code.rs`, `opencode_cli.rs`, `omp_cli.rs`):
  not ACP; the CLI is a plain model, wot keeps tools, approvals and memory. Conversations stay open between steps
  (`live.rs`: reused only when the next request is an exact continuation, else restarted from the log; 5 min idle,
  max 4 per agent). Claude: one process per session, tools served over its pipes (`type: sdk` MCP), a call stays
  unanswered until our loop has the result. OpenCode: one shared `opencode serve --stdio` (`opencode_server.rs`),
  archived sessions deleted on close; falls back to `opencode run` per step. omp: one process per step. Found through the login shell's `PATH` (`core/src/user_path.rs`; app-launched daemons
  inherit a bare one). `settings.agents.<id>.{enabled,path}` is separate from the default `provider`; every
  enabled agent is in the model picker. Probes are cached in the daemon, `Op::ListProviders{refresh}` rescans.
  Tests: `daemon/tests/agents.rs` (fake CLIs; `WOT_LIVE_AGENTS` + `--ignored` for real ones).
- **MCP servers** (`core/src/mcp/`, `daemon/src/mcp.rs`, `cli/src/mcp.rs`): global
  `<config>/mcp.json` or per-wot `<data>/mcp/<wot>.json` (wot entry wins; `enabled:false` opts out;
  per-wot file is outside the workspace on purpose — server defs are code execution). Claude Code
  `mcpServers` format accepted; local stdio (scrubbed env) or remote streamable HTTP (https or
  localhost) via `rmcp`. Env/header values support `{{secret:NAME}}` resolved only at connect
  (HTTP host must be in secret's allowed hosts); literal credentials refused
  (`mcp::manage::vet`). `core/mcp/hub.rs` `Hub` (one per daemon) keeps per-wot connections;
  `Agent::sync_mcp` runs before **every model step**, so edits, other sessions' changes and
  `tools/list_changed` reach the next request with no restart (`McpToolsChanged`, one cache
  miss). Tools named `mcp__<server>__<tool>`, output untrusted, `Risk::Other` (asks in
  ask/auto, guardian when unattended) unless server sets `trust_read_only` *and* tool is
  read-only. Wot `mcp` tool (`list|add|remove|enable|disable|refresh|auth|sign_out`): every
  add/change shows one card with exact command/URL, never covered by session approval
  (`Tool::session_approvable`), not offered to unattended runs. Sub-agents select
  `tools: [mcp_tools]` or `mcp__<server>`. OAuth (`mcp/oauth.rs`): 401 or `oauth:true` →
  `needs_auth`; `mcp auth` / `Op::McpAuth` returns link; callback on loopback web server
  `/oauth/callback` (state-matched, Host-checked) or paste via `wot mcp auth-callback`; tokens
  are vault values under reserved `MCP_OAUTH_` prefix (never listable/usable/readable by wots,
  auto-refresh, one sign-in shared globally). CLI: `wot mcp list|add|rm|enable|disable|refresh|auth|auth-callback|sign-out`.
- **Remote access** (`crates/remote`, `daemon/src/remote.rs`, `cli/src/remote.rs`): off by default. `Op::SetRemote`
  opens a second loopback listener (port 6769, path `/remote`) for the user's own tunnel; the web UI port has no login
  and must never be tunnelled. One WebSocket binary message = one Noise record; inside is the ordinary JSON protocol,
  run through the same `run_connection_with` with `Access::Phone`. The phone's key is its login (`Op::Hello.token`
  unused); `Op::PairDevice` gives a single-use 10 min link (`wot://pair?k=..&c=..&u=..`). State:
  `<data>/vault/remote.json` (0600, off limits to wots). `server.rs::allowed_remotely` decides per op what a phone may
  send, with no wildcard: classify every new `Op`. Unpaired/revoked = close code 4401. CLI `wot remote [on|off]`,
  `wot pair`, `wot devices [list|revoke]`, `wot remote check` (`Op::CheckRemote`: GET to the public URL with a nonce
  only this daemon can answer; tunnel errors become advice). Default wot, attended only: `remote` tool
  (`core/src/tools/remote.rs`: `status|on|check|pair|revoke|off`; `on` always shows a card, even in yolo). `pair`
  logs `pairing_requested` and returns; clients fetch the link with `Op::PairDevice{request}`, so it is never in the
  log or the prompt. The daemon ends it with `pairing_resolved` (`paired|expired|cancelled`) and sends the wot a
  `[Phone pairing …]` message (also once for a bad code). `cargo run -p wot-daemon --example phone` stands in for the mobile app.
- **Onboarding** (`wot setup` / `wot onboard`, `apps/desktop/src/onboarding.rs`): first-run wizard (API key,
  default wot name/persona, global prompt, passive learning; every step skippable). State is
  `Settings.onboarded: Option<bool>` in `settings.json` (no new op: CLI uses `SettingsStore`, desktop patches the
  file). Rule (`Settings::needs_onboarding`, mirrored in the desktop): explicit flag wins; unset (older installs)
  = onboarded if an API key or a non-`default` wot exists. `Op::WipeAllData` writes `onboarded: false` (kept key
  must not hide the wizard) and the desktop wipe ack reopens the wizard. Desktop shows it full-window instead of
  the launch chat; CLI offers it on a TTY before `chat`/`run`/`web`.
- **Greetings** (`core/src/greetings.rs`, `apps/desktop/src/hello.rs`): `Op::GetGreetings` returns the user's name (from
  `USER.md`, never the account) and personal lines for an empty new chat. The idle passive tick writes new lines with the
  cheap model, only if a client asked in the last 3 days; secrets and touchy subjects are filtered in code, both ways.
  `<data>/shared/greetings.json`, never in a prompt. The desktop mixes them with built-in lines.
- **Notifications** (`apps/desktop/src/notify.rs`, `rune-notify`): client-side, from status changes seen in `poll`, only
  while no window is focused. `desktop.json` `notifications` / `notification_sound` (`off`). macOS posts natively only from
  a `.app`; a bare binary falls back to `osascript` (not clickable). Windows needs `notify::register` first in `main`.
- **Wot management** (`daemon.rs::delete_bot`, `tools/wots.rs`): `Op::DeleteBot{bot}` (CLI
  `wot wots [list|rm]`, desktop Settings > General > Wots, typed-name confirm) removes the wot dir,
  sessions/runs, jobs, private memory, per-wot MCP config; refused for the default wot and while any
  of its sessions run/await approval. Only the **default wot** gets `wots` actions `create`,
  `persona`/`edit` (read/replace a wot's AGENTS.md, card shows the new persona; applies from that
  wot's next turn) and `delete` (attended only); `delete` always shows a card naming the wot, never session-approvable,
  never skipped by `yolo`/guardian (`agent.rs::always_ask`). Other wots' frozen prompt says to ask
  the default wot instead.
- **Wot display names**: optional free-form `BotInfo.display_name` (`Op::SetBotName`, max 40 chars,
  `<data>/names/<id>`, removed with the wot / wipe). The id stays the directory, @mention and memory
  key. Onboarding names the default wot this way and creates none.
- **Appearance (per-device desktop settings)** (`apps/desktop/src/theme.rs`, `appearance_page.rs`):
  Settings > Appearance (near General) changes the whole app live, saves in `desktop.json`
  (`appearance_theme`, `appearance_ui_font`, `appearance_code_font`, `appearance_scale`,
  `appearance_text_size`; unknown keys kept), and applies from the first frame at next start with no
  old-look flash (native `ColorScheme`, registered/chosen fonts, palette and zoom in `view`). Themes:
  Default (pixel-identical), Tokyo Night, Everforest Dark/Light, Catppuccin Mocha/Latte, Gruvbox Dark,
  Nord, Dracula, Rosé Pine, Kanagawa, One Dark, Solarized Dark — official-source palettes mapped onto
  semantic roles (`Palette` table; contrast-tested, default tokens resolved by `c(hex)` with no lock;
  wot faces/accents stay fixed via `fixed()`). No global accent: themes change neutrals/semantic
  colours only. Fonts: interface + code pickers (Default Inter / system mono, bundled JetBrains Mono,
  Cascadia Mono, OpenMono under SIL OFL in `apps/desktop/assets/fonts`, or installed families via
  Rune's `installed_families`; missing falls back to default). Scale 80–150 % uses Rune `cx.zoom`
  (⌘−/⌘+/⌘0; min window size scales; traffic-light strip pad follows zoom); text size 90–120 % scales
  `body()`/row heights/virtual-list estimates. Every change bumps `appearance_gen` (memo row/list
  versions) and clears markdown/relay/popup/avatar caches. Snapshot scenes accept
  `--wot-theme ID --wot-font ID --wot-code-font ID --wot-scale N --wot-text-size N`.
- **Wot faces** (`protocol BotAppearance`, `daemon/src/bots.rs`, `apps/desktop/src/face_editor.rs`): the avatar
  blob is per-wot data at `<data>/appearance/<wot>.json` (outside the workspace; removed with the wot / wipe).
  Every field optional — unset = the client's name-derived face — clamped by `BotAppearance::sanitized`:
  shape (14: circle…diamond hand-built, egg…burst part-built via desktop `shape_parts`), light/base gradient,
  blob corners, tilt, size, eye width/height/spacing/y/roundness, resting `mood`, `accessory`. `BotInfo.appearance`;
  `Op::SetBotAppearance{bot, appearance|null}`. Wots change faces with `wots` action `face` (partial patch merged,
  `reset`): own face always, any wot's for the default wot (re-checked in the daemon). The default wot always
  wears a crown (client-drawn, not stored). Desktop editor: `face_editor::open(st, wot)` (Settings > Wots page header,
  chat overflow "Face"); snap scenes `face-editor`, `face-gallery`.
- **Attachments** (`core/src/attachments.rs`, `core/src/llm/{media,chat_completions}.rs`, `daemon.rs::send_with_attachments`):
  `Op::StartChat`/`SendMessage` carry `attachments: [{path}]` (absolute local paths; max 10, 100 MB each, regular files,
  never from the vault dir). The daemon copies them into `<session workspace>/attachments/` (sanitized, suffixed
  on collision, refuses an `attachments` symlink) **before** logging, off the executor; refusals are op errors with no
  partial copies or empty chat. Events/snapshots/queue carry `Attachment{name,mime,size,path}`, never bytes. Phones
  (`Access::Phone`) may not attach (`allowed_remotely`); socket/web clients may. Queued messages keep them (removal
  deletes the copies). The prompt gets a deterministic note (name, type, size, path) on the user message; model-native
  media goes as parts when the model's `modalities.input` (from the model list, `llm/opencode.rs`) accepts the type and
  it is under the per-kind inline cap (`MediaPolicy`, greedy oldest-first, so later messages never change earlier
  decisions); else the note says why it was not shown. Bytes are read once into a bounded memo
  (`load_media`), so rebuilds stay byte-identical even if the wot edits/deletes its copy. Non-image media is sent only
  over APIs that carry it (`attachments::api_carries`); CLI backends get images only. A provider media refusal retries once
  without non-image media and logs `MediaDropped` (kept for later prompts of that model). `ModelInfo.input_types`
  reports what is really sent. Vision off (`settings.compaction.vision`) drops images only.
- **Two wire APIs for OpenCode Go** (`core/src/llm/{go,openai,responses}.rs`): `GoBackend` speaks each model in its native
  API, chosen per model (never per message) from the model list's `api` map (`attachments::api_for`): `responses` only when
  listed without `chat-completions` (muse-ember), else chat-completions (also for models with no metadata, custom
  endpoints and `messages`/`generate-content`-native ones, which get images inline and video/audio/PDF by path).
  The Responses client is stateless (`store:false`, full history, frozen system prompt as `instructions`), maps
  text/reasoning/parallel tool calls/usage (cached tokens)/effort onto the same `LlmEvent`s, maps rate-limit,
  context-too-long and overload errors onto `LlmError::Status`, and reports a stream that ends before
  `response.completed` as an error. Every request carries `x-opencode-session` (OpenCode Go refuses it otherwise).
  Media: `input_image`, `input_video`, `input_file` (audio is not sent over Responses).
- **Quick chats** (`sessions.kind = "chat"`): app opens a draft chat with the *default wot*
  (`Settings.default_bot`, else built-in `default`; `BotInfo.is_default`; `Op::SetDefaultBot`,
  `wot default-bot`). Nothing exists until the first message: `Op::StartChat{bot?, text,
  idempotency_key, options}` creates and sends in one step (replies `SessionCreated`;
  subscribe with `since_seq: 0` or snapshot). `bot` lets the composer switch wots; fixed once
  started. An ordinary attended session (own memory read/write, jobs, delegation) except its
  workspace is `<data>/chats/<session id>/` and file tools are **not confined** to it
  (`AgentConfig.global_access`; vault dir off limits; outside writes are `Risk::Other`, so `auto`
  still asks). Shares the wot's memory. `SessionSummary.title` is the stored title when there is
  one (`title_source` `auto`|`user`), else the first line of the opening message (never a
  secret-looking line). On a chat's opening message a background call to the cheap/summary model
  (`core/src/title.rs`: low effort, 64 tokens, 8s timeout, one retry, message truncated and labelled
  untrusted, attachments by name/type only, secret input skipped) stores a cleaned 3–6-word title;
  pending generations resume at startup, it never touches the event log, prompt, status or
  recency. Chat metadata (`pinned`, `unread` columns on `sessions`, like the title columns;
  optional `SessionSummary` fields omitted when false) is shared by `Op::SetChatPinned`,
  `Op::SetChatUnread` and `Op::RenameChat` (only `kind = chat`; rename uses `Store::set_user_title`
  after trim/single-line/control-strip/cap/`looks_secret` checks, empty clears to fallback;
  sending marks read; none change recency, status, log or prompt). Live metadata changes push one
  general `ServerMessage::SessionMeta` (title, title_source, pinned, unread) to clients that
  advertise `CAP_CHAT_META` in `Op::Hello`; legacy `SessionTitle` still goes only to
  `CAP_SESSION_TITLE` clients on title changes (old clients never receive an unknown message).
  Desktop row menu: Pin/Unpin, Mark as unread/read, Rename inline, Delete (deferred Undo, no
  Sure? step; running chats refused); pinned chats sit in a Pinned group above Today and unread
  shows a neutral dot + brighter title until opened or sent in. `Op::DeleteChat` removes an
  idle chat + directory (memory stays); crash-left empty chats swept at startup. Only `sub`/`job`
  are unattended runs (`is_run_kind`).

## UI contract

App start = quick chat: read `is_default` from `list_bots`, empty composer with wot dropdown
(default preselected, "make default" → `set_default_bot`), `start_chat` on send. It greets like a
general assistant, not a DM to a bot. Do not remember the last-used wot for new chats.

Desktop shell (`apps/desktop/src/shell.rs`): icon rail, section panel and content in one inset
rounded surface. Sections are rows of `SECTIONS`; a new one is one row, plus one list function if it
has a panel. **Chats** (default) lists only `kind = chat` sessions, grouped by recency (wot tag only
when not the default wot, `delete_chat`); **Wots** lists the wots and opens their own session (`kind`
absent). Jobs, Memory, Skills, MCP and Secrets open as pages in the surface; Settings is a modal. A
section the panel isn't showing gets a rail badge while something in it waits for approval. The panel's
collapsed state is `desktop.json` `panel_collapsed`.

Durable events (arrive as `SessionEvent`s, and as `SessionSnapshot.notices` for late joiners):

- `compacted` (`method`, `tokens_before/after`, `summary`, `frames`, `manual`, `saved_memories`,
  `focus`): clear "context compacted" marker with expandable summary and token drop; never
  render `frames` (large base64 PNGs) as chat content; `/compact [focus]` sends `Op::Compact`.
  `shaken`: quiet "freed context" note.
- `media_dropped` (`model`, `kinds`, `reason`): the model refused inline video/audio/PDF and the step was retried without
  it; quiet notice.
- `skill_learned` (`change_id` revertible): show in chat, link to diff/revert.
- `message_queued` / `message_dequeued` (`sent`): waiting messages with "send now" and remove;
  `queue` in snapshot for late joiners.
- `paused` `needs_approval`: unattended run stopped by an unsure guardian; surface on the job.
- `guardian_review` (`verdict` allowed|blocked|asked, `reason`): show on the tool call.
- `secret_requested` (`name`, `description`, `shared`, `hosts`) / `secret_resolved`: password
  field, send `submit_secret`; never echo the value or put it in chat; `pending_secrets` in
  snapshot for late joiners.
- `pairing_requested` (`request.id`, `expires_at_ms`) / `pairing_resolved` (`outcome`, `phone`): get the link with
  `Op::PairDevice{request: id}` and draw it as a QR code; never put the link in chat text. `pending_pairing` in
  snapshot for late joiners. Phones may not fetch it.
- Assistant text: a ```` ```qr ```` fence is drawn as a QR code of its content; links are clickable and offer a QR code.
- `mcp_tools_changed` (`added`, `removed`, `tools`): quiet notice; server management is
  `Op::ListMcp`/`SetMcp`/... (reply `mcp`); `needs_auth` gets a sign-in button (`Op::McpAuth`
  → open link).
- `memory_recalled`, `skills_changed`: collapsed context notes attached to the user message.
- `sub`/`job` sessions are runs, not chats: show under their job/run (`list_runs` gives
  session id). Generic chat sends to run transcripts are rejected; steering is the parent wot's
  `delegate message`.
- `todos_updated` (`todos: [{text, status: pending|in_progress|done}]`, the full list; `todos` in snapshot): the
  wot's own checklist, read-only for the user. An all-done list is dropped by the next real user message
  (not `[Sub-agent`/`[Background task`/`[Phone pairing` deliveries); the daemon fold and clients apply the same rule.
- Desktop activity panel (`activity.rs`), attached to the composer's top edge and collapsible: todos, then the
  sub-agents with `parent_session` == active session (via `list_runs`). Running ones always, finished ones until
  the next user message. Cron job runs have no parent and stay Jobs-page-only. The
  close buttons are view state only (`desktop.json` `activity_closed`): a closed list returns when its items change. Clicking one opens the floating
  agent window: subscribes to the run's session with `since_seq: 0` (snapshots carry no tool calls) while open.

`apps/desktop` mirrors `apps/web/index.html`'s fold step for step; wire shapes are read as JSON
values so protocol additions are tolerated. Rune pin: update `rune` to the same `dev` rev and
mirror Rune's `[patch.crates-io]` list (none at the current rev; see
`apps/desktop/README.md`).

## Commands

```
just check | test | lint | fmt     # cargo check / test / clippy -D warnings / fmt (root workspace)
just types                         # regenerate TS bindings (cargo test -p wot-protocol)
just install                       # install wot + wotd to ~/.cargo/bin
just ci                            # every CI gate locally
just release minor|patch|x.y.z     # release PR (bump + CHANGELOG); merging it publishes, see RELEASING.md
wot daemon restart                 # needed after installing a new wotd
wot chat "..." [--bot b]           # quick chat from the terminal; wot default-bot [name]
wot web                            # open the UI (default 127.0.0.1:7777)

# desktop (own workspace)
cargo test --manifest-path apps/desktop/Cargo.toml
cargo clippy --manifest-path apps/desktop/Cargo.toml --all-targets -- -D warnings
cargo run --manifest-path apps/desktop/Cargo.toml -- --snap out.png --scene launch|editing|...
cargo run --manifest-path apps/desktop/Cargo.toml -- --snap out.png --scene appearance --wot-theme catppuccin-latte --wot-font jetbrains-mono --wot-scale 1.25 --wot-text-size 1.1
```

Before finishing: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace` must pass; when touching `apps/desktop`, its own test + clippy above too.

## Conventions and gotchas

- User-visible change → one line under `## [Unreleased]` in `CHANGELOG.md` (Keep a Changelog
  sections), or label the PR `no-changelog`. Never hand-edit versions; `scripts/release.sh` owns them.
- Prefer existing dependencies; keep protocol changes backward compatible (`#[serde(default)]` on
  new fields) — daemon and clients can be different versions.
- The web server binds loopback only and checks `Origin`/`Host` (anti-CSRF, DNS rebinding).
- End-to-end offline testing: run `wotd` with `WOT_GO_ROOT` pointing at a fake
  OpenAI-compatible server, plus `WOT_DATA_DIR`, `WOT_CONFIG_DIR`, `WOT_WEB=127.0.0.1:<port>` and
  `OPENCODE_API_KEY=k`. Unix socket paths must stay under ~100 bytes → set `WOT_SOCKET=/tmp/x.sock`.
  Stop the test daemon with `wot daemon stop` under the same env; never `pkill wotd` (kills the
  real one).
- `CLAUDE.md` is a symlink to `AGENTS.md`. macOS has no `timeout`; poll with a loop instead.

## Not built yet

Daily per-wot spend caps, sandbox (Seatbelt/Landlock), Anthropic/OpenAI subscription providers
(should implement `compact_remote` + image support), the mobile app and push notifications,
a real embedding provider, Git-tracked core notes and skills. Background dreaming/housekeeping
changes are not announced in chats (only post-task skill review via `skill_learned`). Desktop:
mic button is a visual stub; long-form editors use Rune's single-line-ish `TextEdit`; daemon
must already be running (app reconnects when it appears; auto-spawn is future work).
