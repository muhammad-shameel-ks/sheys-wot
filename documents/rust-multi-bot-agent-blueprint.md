# Project Blueprint: Custom Rust Multi-Bot Agent (Grok Bot Alternative)

A complete reference covering the 2026 Grok Bot alternative landscape, our interim daily-driver choice, the open-source architectural patterns to steal, the unbiased tech stack, critical blind spots, and the phased build roadmap.

---

## 1. Market Landscape & Interim Daily Driver

While building the custom daemon, **Rakazo (`elie222/rakazo`)** is the interim daily driver.

### Why Rakazo Wins Over the Other Contenders

* **Rakazo (`elie222/rakazo` — Apache-2.0):** 100% free for personal and commercial self-hosting with zero vendor cloud lock-in (local Postgres auth). Gives every bot its own isolated Docker/VM sandbox, routes per bot across BYOK APIs, Ollama, and consumer plans, bridges to 6 chat apps (WhatsApp, Telegram, Slack, Teams, SMS, iMessage), and ships a 4.6★ Android app + GitHub APK with remote desktop control.
* *Setup Gotchas:* Pair it with self-hosted **Hindsight** or **Honcho** in `Settings - Memory` to match Hermes-level recall (built-in `MEMORY.md` is capped at 4 KB). Use **direct API keys** instead of unpinned OpenRouter routing to avoid a known bug that can trigger 10× pricier provider routing. Use the built-in `~/.hermes/` importer to migrate existing bots.


* **OpenBot (`openbot.run` / Synthetify — PolyForm Noncommercial):** Best consumer Android/Wear OS app (4.9★) and slickest local CLI wrapper, but **not open source** ($12+/mo for commercial/work use), forces an `openbot.run` email OTP login even when self-hosted, and defaults to unsafe `danger-full-access` on the host machine.
* **OpenMausBot (`milind-soni/OpenMausBot` — Apache-2.0 core):** Strong local wrapper for 16 desktop CLIs with a 4.4★ voice-calling Android app, but lacks free WhatsApp/Telegram bridges, requires the host laptop to stay awake, and has weaker host isolation.
* **Hermes Agent (`NousResearch/hermes-agent` — MIT):** Industry-leading autonomous `SKILL.md` self-improvement loop, built-in cross-session memory, and 20+ messaging channels, but suffers from a cluttered UI and a waitlisted official mobile app (mitigated only by Telegram/WhatsApp gateways or the MIT community app **Ares**).
* **Others Noted:** **OpenDots** is deprecated and merged into CopilotKit OpenBot (enterprise K8s, paid Intelligence backend, early-access mobile). **Orca** (5.0★) and **Codync** (4.8★) are strictly coding-focused. **nanoMuse** and **Miffan** are Android-native specialists.

---

## 2. Core Architectural Decisions & Tech Stack

**Design Philosophy:** One ultra-low-RAM daemon owns 100% of state, memory, sandboxing, and scheduling. Every UI (CLI, Web, TUI, Mobile, Desktop) is a thin, stateless renderer consuming a typed `snapshot + delta` event stream.

### Monorepo Structure

A single **Cargo workspace** at the root with non-Rust clients under `apps/` prevents protocol drift and lets AI coding agents trace bugs end-to-end in one context window.

```text
my-agent/
├── Cargo.toml                # Workspace root (Rust crates only)
├── justfile                  # One-command dev/build/test orchestration
├── crates/
│   ├── protocol/             # Shared Op/Event enums + ts-rs TypeScript export
│   ├── core/                 # Agent loop, SQLite WAL, memory, skills, hashline tools
│   ├── daemon/               # Unix socket + WS/HTTP server, Landlock, cron, Telegram
│   ├── client-sdk/           # Reusable Rust WS/state client (also feeds UniFFI later)
│   └── tui/                  # OpenTUI (Rust) client
└── apps/
    ├── web/                  # Minimal SPA/PWA embedded into daemon via rust-embed
    ├── desktop/              # GPUI (gpui-kit) or Anomaly Rune (Phase 5)
    └── mobile/               # Flutter / KMP / UniFFI + Native (Phase 4)

```

### Layer-by-Layer Stack Choices

| Layer | Chosen Stack | Rationale |
| --- | --- | --- |
| **Daemon** | **Custom Pure Rust** (`tokio` + SQLite WAL + Landlock/Bubblewrap) | Targets under 15 MB idle RAM and ~0% idle CPU (proven by ZeroClaw's under 5 MB footprint). Shares exact Rust protocol types with TUI/GUI. Heavy integrations run as ephemeral subprocesses/MCP servers that auto-kill when idle. |
| **LLM Layer** | **`rig-core`** (or custom ~300-line `reqwest` + SSE client) | `rig-core` gives 20+ providers and `models.dev` pricing fast; a raw `reqwest` client gives total control over prompt caching and reasoning blocks. |
| **TUI** | **OpenTUI (official Rust crate `opentui`, pinned)** | Uses OpenCode's native Zig core (incremental streaming Markdown, tree-sitter diffs, Yoga Flexbox, mouse selection, split-footer scrollback, `opentui-ssh`) with zero JS/Bun RAM tax. Build the Zig archive without FFmpeg to keep binaries lean. *(Do not confuse with the unrelated `opentui_rust` crate.)* |
| **Desktop** | **Embedded Web UI first → GPUI (`gpui-kit`) later** | Skips Tauri's Linux Wayland/WebKitGTK bugs and Anomaly Rune's early-stage framework churn. `rust-embed` serves a clean control plane immediately; graduate to **GPUI + `gpui-kit`** (or revisit Rune) once the daemon stabilizes. |
| **Mobile** | **PWA + Telegram/`ntfy` first → Flutter/KMP or `UniFFI` + Native** | Avoids solo-dev burnout from maintaining parallel SwiftUI + Jetpack Compose apps early. If going native later, put all sync/state logic in `crates/client-sdk` via Mozilla **`UniFFI`**. |

---

## 3. The "Heist List": Patterns to Steal (and Leave Behind)

### A. Core Loop, Editing & Prompt Efficiency

* **Pi:** Keep the base system prompt around **~1,350 tokens** with just **4 core primitives** (`read`, `write`, `edit`, `bash`) plus on-demand `load_skill` and `recall_memory`.
* **Oh My Pi (`omp`) — Hashline Edits (Steal on Day 1):**
* *Flavor A (v0.1):* Prefix every line returned by `read` and `grep` with `LINE:HASH` (2-char `xxHash32` of the whitespace-stripped line). Edits target anchors (`replace 2:f1`, `replace 1:a3..3:0e`, `insert_after 3:0e`), validate against a pre-edit snapshot, apply bottom-up, and return fresh anchors in the tool response. Cuts output tokens by 50–61% and drastically boosts edit accuracy on smaller models.
* *Flavor B (Later):* Full-file snapshot tags (`[file.ts#TAG]`), `tree-sitter` syntactic block targeting, and 3-way merge recovery.


* **Oh My Pi — Time-Traveling Stream Rules (TTSR):** Keep project/behavior rules *out* of the system prompt (zero upfront token cost). Watch the live token stream with regexes; if the model drifts, abort mid-stream, inject the rule as a persistent reminder, and retry from that checkpoint.
* **Oh My Pi — Model Roles, Fallbacks & Spend Caps:** Map intents (`default`, `plan`, `smol`, `vision`, `advisor`) to different models/thinking levels, auto-failover on 429/quota errors, and enforce `--warn-cost` / `--max-cost` caps across subagents.
* **Oh My Pi — In-Process Native Search:** Link `grep-searcher`, `ignore`, `globset`, and `tree-sitter` directly into the Rust daemon for zero-fork file/AST search.
* **Aider & SWE-agent:** Build a token-budgeted **Tree-sitter + PageRank repo map** and enforce **bounded ACI tool outputs** (never dump raw 8,000-line stdout into context).
* **OpenHuman (`TokenJuice`):** Strip bloated HTML, email headers, and boilerplate from tool/connector payloads *before* they reach the LLM.

### B. Daemon State, Multi-Client Sync & Protocols

* **Codex CLI (`codex-rs/core`):** Use an **Op-Event queue-pair**—clients submit `Op` enums and subscribe to an `Event` stream, keeping the core 100% UI-agnostic. Support cascading `AGENTS.md` / `AGENTS.override.md` (capped at 32 KiB).
* **Goose:** Structure the agent loop as a **re-entrant, turn-by-turn state machine** (model call, approval, compaction, subagent) for clean pause/resume and trace replay.
* **`pi-durable` & OpenCode 2.0:** Persist every turn, fork, and tool call in an **append-only SQLite (WAL) event log** with idempotency keys. Stream `hello -> snapshot -> deltas` over Unix socket / WebSocket. Expose the daemon's own control API (spawn subagent, create git worktree, fork/cancel session) *as a tool* for the agent.
* **Zed & JetBrains (ACP):** Add a thin **`agent-client-protocol`** Rust adapter so the daemon plugs directly into Zed and JetBrains editors.

### C. Memory & Self-Improving Skills (Beating Hermes)

* **Tier 1 — Typed Memory Blocks in Git (`Letta MemFS`):** Split hot working memory into size-capped, Git-tracked Markdown blocks (`SOUL.md`, `USER.md`, `MEMORY.md`, `Tasks`) with auto-expiring dated notes.
* **Tier 2 — Hybrid SQLite Recall + Fact Superseding:** Index messages, summaries, and extracted facts in one SQLite DB using **FTS5 (BM25)** + **`sqlite-vec` (embeddings)** merged via Reciprocal Rank Fusion. Add **temporal decay** and **fact superseding** (`superseded_by = new_id`) so updated facts replace stale ones instead of contradicting them. Always tag recalled rows as *untrusted derived data*, never system instructions.
* **Sleep-Time "Dreaming" (`Letta`) + Self-Improving Skills (`Hermes`):** Run a cheap background pass while idle to consolidate transcripts into archival memory and propose diffs to `skills/<name>/SKILL.md` (with optional executable scripts = 0 MB idle RAM) queued for 1-click user approval.

### D. Safety, Unattended Reliability & Multi-Bot Coordination

* **Native OS Sandboxing (`Codex CLI` / `ZeroClaw`):** Enforce workspace isolation via **Linux Landlock + seccomp** or **Bubblewrap** directly in Rust (Docker optional).
* **Semantic Stuck Detector (`OpenHands`):** Watch the event log for 4 identical action-observation loops, repeating errors, 3+ no-progress monologues, or 6+ alternating ping-pong cycles; auto-pause before burning API credits.
* **Shadow Git Checkpoints (`Cline`):** Silently snapshot the working directory into an isolated shadow git repo before every turn for 1-click rollback without polluting real git history.
* **Guardian AI Judge (`Codex CLI`) & Outbound PII Redaction (`Octop`):** Route risky tool calls through a fast judge model before waking your phone, and scrub sensitive local strings before outbound cloud API calls.
* **Multi-Bot Coordination (`Oh My Pi` + `GNAP` / `baton`):** Run subagents in isolated git worktrees that return **schema-validated JSON** (or compact proof bundles) instead of bloated prose, tracked via a minimal 4-entity model (`agents`, `tasks`, `runs`, `messages`).

### What to Deliberately Leave Behind

* Do **not** dump 30+ tools into turn one (loads lazily via skills/MCP).
* Do **not** run persistent IPython or Bun kernels in the background (kills the low-RAM goal).
* Do **not** default to `yolo` approvals or auto-load untrusted repo hooks.

---

## 4. The 6 Unsexy Blind Spots (Solve Early)

1. **Background Push Notifications:** Mobile OSes kill background WebSockets. Integrate **UnifiedPush / self-hosted `ntfy`** (and Telegram) early so approval cards actually wake your phone; remember iOS requires APNs or a Telegram/`ntfy` wake-up channel.
2. **Remote Access & Device Pairing:** Default to **Tailscale** or **Cloudflare Tunnel** for transport, but build **revocable per-device tokens + QR pairing** (and optionally `omp`-style E2EE relay) into the daemon instead of a single static password.
3. **Secrets & OAuth Vaulting:** Store API keys and OAuth tokens in an encrypted local vault, inject them inside the daemon's HTTP/tool layer, and scrub secret values from `stdout`/responses before they ever enter LLM context.
4. **Ephemeral Browser / Computer Use:** Spawn headless Playwright/CDP **strictly on demand**, auto-kill after 2 minutes idle, and expose a quick live takeover view for logins/CAPTCHAs.
5. **Prompt-Cache & Eval Discipline:** Keep the system prompt prefix **byte-identical** across turns (append dynamic memory/skills at the bottom or via tool results), enforce hard daily dollar caps per bot, and build a **trace replay CLI** to test memory/compaction tweaks against saved SQLite runs.
6. **Multi-Bot Blast Radius:** Give every bot its own workspace directory, separate SQLite memory namespace, explicit tool/secret allowlist, and dedicated Landlock/Bubblewrap policy so an inbox bot can never touch coding or finance credentials.

---

## 5. Phased Implementation Roadmap

### Stage 1: The Daemon + Dumb CLI (Weeks 1–2)

* **Goal:** Prove the brain, persistence, and safety rails without fighting UI bugs.
* **Build:** `crates/protocol` (Op/Event enums + `ts-rs`), `crates/core`, `crates/daemon`, and a 50-line CLI (`my-agent send "..."` with streaming stdout and `[y/n]` approvals).
* **Features:** SQLite WAL event log, Unix socket + WebSocket `snapshot/delta` server, streaming LLM client with model roles/fallbacks, Pi's 4 core tools + **Hashline edits**, Linux Landlock/Bubblewrap sandbox, OpenHands **Stuck Detector**, and zero-token pre-routine check scripts.

### Stage 2: Embedded Web App / PWA (Weeks 3–4)

* **Goal:** Visual testbed, instant desktop control plane, and temporary mobile app (PWA over Tailscale).
* **Build:** `apps/web` (boringly clean Tailwind SPA) compiled and embedded into the daemon binary via `rust-embed`, consuming auto-generated TypeScript types from `crates/protocol`.
* **Features:** Multi-bot roster, live event/approval cards, spend/token dashboard, routine editor, and **Tier-1 `MemFS` Markdown block editor**.

### Stage 3: OpenTUI Client + Memory/Skills Brain + Phone Alerts (Month 2)

* **Goal:** Daily-driver terminal workflow, Hermes-beating memory, and reliable phone wake-ups.
* **Build:** `crates/tui` using **OpenTUI (Rust crate)** with streaming Markdown, diffs, split-footer scrollback, and `opentui-ssh`. Add a ~200-line **Telegram + `ntfy`** daemon adapter for lock-screen approvals and voice memos.
* **Features:** Tier-2 SQLite FTS5 + `sqlite-vec` hybrid recall with fact superseding, post-task `SKILL.md` diff loop, sleep-time dreaming pass, Shadow Git checkpoints, and encrypted Secret Vault.

### Stage 4: Dedicated Mobile Client (Month 3+)

* **Goal:** Native-feeling mobile app informed by real usage of the PWA + Telegram.
* **Build:** `apps/mobile` in **Flutter** or **KMP/CMP** (or `crates/client-sdk` via **`UniFFI`** + SwiftUI/Jetpack Compose if going pure native).
* **Features:** UnifiedPush/APNs native alerts, offline-resilient `snapshot/delta` sync, voice input, approval cards, and share-sheet intake.

### Stage 5: Native Desktop GPU Client & Power Features (Optional / Later)

* **Goal:** Ultra-fast native desktop experience and ecosystem interop.
* **Build:** `apps/desktop` (or `crates/gui`) in **Zed GPUI (`gpui-kit`)** or **Anomaly Rune** attached to the exact same daemon socket.
* **Features:** `agent-client-protocol` (ACP) adapter for Zed/JetBrains, TTSR stream rules, Tree-sitter + PageRank repo map, GNAP-style multi-bot task board, and ephemeral Playwright takeover.

---

## 6. Implementation Status & Decisions (living section)

_Last updated 2026-12-09. Name: **sheys-wot**; a bot is a **wot**; binaries `wot` (CLI) and `wotd` (daemon)._

### Stage 1 progress

- [x] Cargo workspace: `protocol`, `core`, `daemon` (`wotd`), `client`, `cli` (`wot`); TS bindings via `ts-rs` into `apps/web/src/generated/`
- [x] SQLite WAL event log; per-session gap-free `seq`; idempotency keys; startup recovery of interrupted turns
- [x] Unix socket server (`hello → snapshot → deltas`, `since_seq` replay), daemon auto-start from the CLI
- [x] Streaming LLM client (OpenAI-compatible, OpenCode Go first) with model fallback on 429/5xx and reasoning-effort control; prompt caching confirmed live
- [x] Core tools `read` / `write` / `edit` (Hashline) / `bash`; workspace confinement; bounded output
- [x] Approvals over the wire; "approve for session"
- [x] **Approval modes** `ask` / `auto` / `yolo` (`wot mode`, `--mode`): read-only shell commands never prompt; `auto` also lets workspace edits through. Deliberately not the default: `yolo`.
- [x] CLI: `login`, `models` (type-to-search picker), `effort`, `mode`, `run` (`-c` to continue), `sessions`, `daemon`
- [x] **Wots + web UI first cut**: per-wot `AGENTS.md`, `@`-messaging between wots, embedded web UI
- [x] **Memory (Tiers 1-2 + dreaming, see below)**
- [x] **Stuck detector + run token cap** (built 2026-12-09): between steps the agent checks the current run (events since the last user message or resume) for 4 identical call+result repeats, 5 identical errors, or a 6-step A/B ping-pong, and for a token cap; either pauses the session (`Paused{Stuck|SpendCap}`), and Resume starts a fresh run. Subscription providers report no price, so the cap is in tokens, not dollars (per-run only; daily per-wot caps are still open). `wot guard [stuck on|off] [run-tokens N|off]`.
- [ ] **Sandbox** (Landlock + seccomp on Linux, Seatbelt on macOS, behind a trait) — prerequisite for unattended bots and safe `yolo`
- [ ] Zero-token pre-routine check scripts
- [ ] Anthropic provider (OpenAI-compatible only so far)
- [ ] Deny rules that even `yolo` cannot override, and pattern-based "always allow" approvals (OpenCode-style `git status *`) — refine later

### Stage 5 spike: Anomaly Rune desktop app (built 2026-12-09)

`apps/desktop/` is a native desktop client in **Anomaly Rune** (`anomalyco/rune`, pinned by git rev in its own workspace so the daemon gates stay fast), implementing the web UI contract over the wotd Unix socket: quick-chat draft with default-wot preselection, `hello → snapshot → deltas` folding (approvals, secrets, queue, guardian reviews, compacted/shaken/skill-learned notices, tool rows), and `matched`-geometry + spring animation for every event (thinking orbit, streaming caret, editing morph, approval card springs — see `apps/desktop/README.md`). It runs against the real daemon today and ships a seeded demo conversation when `wotd` is unreachable. Rune is pre-release (no crates.io semver; nine `[patch.crates-io]` git pins must move together), so this is a spike beside the embedded web UI, not a replacement: if Rune churns badly, the web UI remains the fallback and the protocol fold ports over unchanged. Full-parity pages landed the same day via parallel per-module builders (Settings editing the shared `settings.json`, Memory/Skills, MCP, Jobs & Runs, Secrets vault, wot-admin modal, Markdown renderer; 33 tests, live-verified against `wotd`).

### Decisions since the original blueprint

- **Auto mode:** OpenCode's `--auto` simply answers every prompt, honouring explicit `deny` rules; ours is a safe-command classifier plus workspace-scoped edits (closer to Claude Code's `acceptEdits`). The classifier is a convenience filter, not a security boundary: the sandbox is.
- **Wots:** a wot is a directory under the data dir containing its own `AGENTS.md` (its identity and standing instructions, folded into the system prompt) and its default workspace.
- **Bot-to-bot messaging:** a message that *starts with* `@name` is routed to that wot, whether typed in a composer or produced by another wot. Replies use the same mechanism. A hop cap stops runaway ping-pong. This is the seed of the multi-bot coordination layer (§3.D).
- **Web UI first cut:** a single embedded page served by `wotd` on `127.0.0.1`, speaking the same JSON protocol over a WebSocket (Origin/Host checked). Per-device tokens and QR pairing (§4.2) come before any non-loopback exposure.

### Memory system (built 2026-12-09)

Hermes' memory is two tiny capped files (MEMORY.md 2,200 chars, USER.md 1,375) frozen into the prompt, plus keyword-only FTS5 search over past sessions. Research on the stronger systems (Zep/Graphiti temporal invalidation, Mem0 consolidation, Letta sleep-time compute) points at the same gaps: facts go stale, retrieval is keyword-only, nothing consolidates while idle. Published benchmark numbers are not comparable across papers, so none are claimed here. Graph memory was rejected: reported token cost is high.

What is implemented, per wot (namespaced, `memory.db` separate from the event log):

- **Tier 1 core notes** `USER.md` (4 KiB) and `MEMORY.md` (8 KiB), edited via the `memory` tool or the UI; the prompt shows usage so the wot consolidates; text is frozen per session so prompt caching is not broken. Not Git-tracked yet.
- **Tier 2 archival memories**: facts / preferences / procedures / episodes with importance 1-5, provenance, FTS5 (porter stemming, BM25), **fact superseding** (`superseded_by`, history kept), forget (soft), recency **decay** for episodes only, reinforcement by use, dedupe, secret screening, and "related memories" returned on every write so contradictions get reconciled. Optional **embeddings** are stored and fused with BM25 by reciprocal rank fusion; no embedding provider is wired up yet (OpenCode Go has none known), so recall is keyword-only until one is configured.
- **Transcript index**: every message of every session is searchable ("did we discuss X?").
- **Dreaming**: `wot memory dream` / UI button runs one model call over undigested transcript + current memories and applies validated adds/supersedes/forgets; with nothing new it makes no model call. The model can only touch memories it was shown.
- Recalled text is always labelled untrusted data. Memory writes need no approval (own namespace, capped, reversible).

- **Proactive recall** (built): before each turn a keyword search (no model call, relevance-gated) attaches up to 4 matching memories to the user's message, logged as `memory_recalled`; the attachment is rebuilt identically on later turns so the prompt prefix stays byte-stable for provider caching.
- **Shared vs private memory** (built): memories are private to a wot or **shared** with all (`bot='*'` rows in `memory.db`); the `USER.md` core note is one shared file (`<data>/shared/USER.md`, old per-wot notes are merged once), `MEMORY.md` stays private. The wot decides at `remember` time (`shared=true` for facts about the user, e.g. their name); the dream pass decides the same way; the user (or the wot, on request) can move any memory with `memory share` / `wot memory share|unshare` / the UI.
- **Skills** (built, autonomous): per-wot `skills/<name>/SKILL.md` plus a shared pool `<data>/shared/skills`. Only the one-line index is in the system prompt (frozen per session). The wot maintains them itself via the `skill` tool: `save` (creates; `shared=true` gives it to every wot), `patch` (fix one passage the moment it is found wrong), `load`, `feedback` (worked/failed + note), `share`. **No approval step**: every change is applied immediately and recorded with the version it replaced, so the user can **revert** any change (UI, `wot skills revert <id>`); also versioned on disk under `.history/`, secret-screened, 32 KiB cap, 30 changes/wot/day. Usage and outcome counts (loads, wins, fails, last failure note) are tracked and surfaced when a skill is loaded; the dream pass acts as a curator that rewrites skills with failures, merges overlaps and learns new ones from transcripts. Rejected design: an approval queue (built first, dropped: it defeats self-improvement).

- **Passive learning** (built, on by default; `wot passive on|off`): (1) **post-task review**: after a turn with 8+ tool calls or a failed skill rating, a background model call reads that turn and may create a skill or patch one that was loaded in it (read-before-write; skills the wot already saved itself are skipped); (2) **idle dreaming**: a wot with 4+ undigested messages that has been quiet for 20 min dreams by itself (at most every 6 h; memory + skill curation); (3) **model-free housekeeping**, daily: skills unused 30 days go *stale* (dropped from the prompt index, still loadable), 90 days are archived to `.removed/` (an `archive` change, revertible); (4) **auto-revert**: each background edit records the skill's win/fail counts; if after 3+ rated uses at least half fail and the rate rose 15+ points, the edit is undone and annotated. **Pinning** (`wot skills pin`) makes a skill untouchable for wots and background passes. **Frozen index**: the system prompt (and its cache) never changes mid-session; skills added/changed later are attached to the next user message as a `skills_changed` note. Inspired by Hermes' background review + curator (30/90-day archive, never deletes); differences: idle-triggered instead of weekly, outcome-based auto-revert, shared pool.

### Compaction (built 2026-12-09)

Researched oh-my-pi (method chain `remote → snapcompact → handoff → shake → soft`, async pre-summary, six triggers), pi (cut points, split turns, structured summary with file tracking), Claude Code/Codex/OpenCode/Gemini CLI (prune before summarizing; Gemini verifies). What we took: a **tiered chain, cheapest first** (shake → remote → snap → summary); pi's cut-point rule and summary template (Goal / Constraints / Progress / Key Decisions / Next Steps / Critical Context + cumulative read/modified files, updated incrementally); trigger from the real reported prompt size with a 15% reserve; overflow-error recovery (compact + retry once); a **background pre-summary** at ~85% of the threshold that is committed instantly when the threshold is hit; manual `/compact [focus]`. Ours alone: **memory is saved before history is discarded** (one cheap-model `curate` call), and the compaction is an event (`Compacted` / `Shaken`) that `history::build_messages` applies identically on every rebuild, so the cached prompt prefix never changes. Provider-native compaction is a trait seam (`LlmBackend::compact_remote`) for the future Claude/Codex subscription providers. **Snapcompact** renders discarded history to bitmap pages for vision models (no model call; re-rendered from archive text so quality does not decay). Measured on OpenCode Go with a probe transcript: page cost is fixed (≈1.1k tokens on DeepSeek V4.1 Flash, 2.5k MiMo, 3.3k Kimi); at 1x glyph size DeepSeek misread two numbers, at 2x (default) all three models read every value correctly; snap is only used when pages cost under ~60% of the same text. Left out on purpose: branch summaries, idle compaction. Settings: `wot compaction [on|off|method|window|summary-model|snap-scale|vision]`; the summary model is the configured cheap model or the default.

### Message queue (built 2026-12-09)

Sending while a turn runs queues the message (`MessageQueued` / `MessageDequeued` events, so every client and late joiner sees the same queue). The queue drains in order when a turn completes or fails; after a stop or pause it waits. "Send immediately" (`Op::SendQueuedNow`) cancels the running turn and runs that message first (interrupt, not mid-turn steering). Open: queueing wot-to-wot deliveries, editing a queued message.

### Secret vault (built 2026-12-09, §4.3)

A wot that needs an API key asks with the `secret` tool; the user types it into a password field (web card or hidden CLI prompt) and it goes straight into an encrypted vault (ChaCha20-Poly1305; `vault.key` mode 0600 beside `vault.json`, protecting backups and accidental commits, not a same-user process). The wot only learns "stored". It uses a secret through `http` (`{{secret:NAME}}` placeholders, https only, host-pinned to the hosts the owner allowed) or `bash` (`secrets: [...]` → env vars for one command); all tool output is scrubbed of stored values before the model or the log sees it. **Autonomy is per secret and granted by the owner** when they enter it (with allowed hosts): an autonomous secret needs no approval card, so unattended jobs work, but every use is reviewed by the **guardian** (§3.D Guardian AI Judge: a cheap model sees the call, the secret's purpose and the owner's recent instructions, never tool output, and answers allow / deny / ask; unsure or failing means ask). A non-autonomous secret always asks. Private per wot or shared. Open: OAuth refresh tokens, a UI to browse/delete, an OS-keychain master key, host-pinning for `bash`.

### Sub-agents and jobs (built 2026-12-09, §3.D multi-bot coordination)

A sub-agent is an unattended, fresh run of a wot in its own session; its result is a `runs` row (status, report, transcript), not a chat message. A wot delegates with the `delegate` tool (waits for the report, or gets it later as a message). A *job* is a cron entry owned by exactly one wot with two kinds: `agent` (a sub-agent does the task; each run sees summaries of its last five runs and a notes file) and `script` (shell, no AI, vault secrets as env vars). Jobs never report back to the wot; the wot reads `job list` / `job runs` when asked. Autonomy model: the user approves a job **once, at creation** (the card shows the task or the exact script); runs then never ask: safe calls run, risky or credentialed calls are judged by the guardian, and only an unsure guardian stops a run as `blocked`. The daemon ticks every 20 s, catches up one run missed under 12 h, and never overlaps a job with itself. Open: a UI for jobs and runs, per-job model / token cap, failure notifications (needs push), retries, webhook / file-watch triggers, per-job secret allowlists for agent jobs.

### UI note

The web UI in `apps/web/index.html` is a testing/debugging surface, not the final design. The real UI must render `compacted`, `shaken` and `skill_learned` (background skill patches, with an animation) events; see AGENTS.md "UI contract".

Not done yet: Git-tracked blocks/skills, a real embedding provider, `sqlite-vec` (brute-force cosine is fine at this scale).
