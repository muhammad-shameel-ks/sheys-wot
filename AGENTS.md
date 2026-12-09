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

## UI contract (for whoever builds the real UI)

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
- `memory_recalled`, `skills_changed`: collapsed context notes attached to the user message.
- Frames in `compacted` are large base64 PNGs; do not render them as chat content.

## Commands

```
just check | test | lint | fmt     # cargo check / test / clippy -D warnings / fmt
just types                          # regenerate TS bindings (cargo test -p wot-protocol)
just install                        # install wot + wotd to ~/.cargo/bin
wot daemon restart                  # needed after installing a new wotd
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

Daily per-wot spend caps, sandbox (Seatbelt/Landlock), Anthropic/OpenAI subscription
providers (which should implement `compact_remote` and report image support), auth tokens /
pairing / push notifications, a real embedding provider, Git-tracked core notes and skills.
Background dreaming and housekeeping changes are not yet announced in chats (only the post-task
skill review is, via `skill_learned`).
