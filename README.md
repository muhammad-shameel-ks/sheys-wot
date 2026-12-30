<p align="center">
  <img src="apps/desktop/assets/logo/wot-256.png" width="96" alt="wot logo">
</p>

<h1 align="center">sheys-wot</h1>

<p align="center">
  A self-hosted team of AI agents ("wots") that live in one tiny Rust daemon.<br>
  Memory, self-written skills, cron jobs, sub-agents, a secret vault, MCP, and a native GPU desktop app.<br>
  <b>Idle cost: ~11 MB RSS (3.4 MB physical footprint), 0.0% CPU.</b>
</p>

<p align="center">
  <a href="https://github.com/muhammad-shameel-ks/sheys-wot/actions/workflows/ci.yml"><img src="https://github.com/muhammad-shameel-ks/sheys-wot/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="Apache-2.0">
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux-lightgrey" alt="macOS | Linux">
  <img src="https://img.shields.io/badge/status-0.x%2C%20one--person%20project-orange" alt="status">
</p>

<p align="center">
  <img src="docs/screenshots/launch.png" width="860" alt="The wot desktop app: wot roster on the left, a chat with tool calls and an approval card">
</p>

---

## The honest pitch

I wanted something like Grok's bots, Hermes Agent and Claude Code smashed together: several named
agents I can message like teammates, which remember things, teach themselves skills and run jobs
while I sleep. Every option I tried was a Node or Python process eating hundreds of MB, an Electron
app eating more, or both.

So I built my own, and I'll be upfront about how: **I mostly stole stuff I found interesting.**
The UI is inspired by T3 Code and Grok Bot. The editing, compaction and model-role tricks come
from Oh My Pi. The self-improving skills and memory files are Hermes Agent's idea, made a bit
better. The `Op`/`Event` architecture is Codex CLI's. The loop detector is OpenHands'. The full list,
with links, is in [Where I stole it from](#where-i-stole-it-from). None of those projects'
code is in here; the ideas were re-implemented in Rust from scratch.

What *is* mine is the combination, plus a stubborn design goal: **as small and fast as possible,
yet powerful**. One daemon owns all the state; everything else is a thin client.

It is also **heavily AI-written**. I steered, reviewed and tested it; agents typed most of it. Judge
the code on its merits.

## What it costs to run

Measured on an Apple M4 MacBook (macOS 26.6), release build, fresh data dir, default wot, no MCP
servers, 60 s after start:

| | sheys-wot |
|---|---|
| `wotd` idle RSS | **11.4 MB** (macOS physical footprint: 3.4 MB) |
| `wotd` idle CPU | **0.0%** (0.02 s of CPU time across 65 s) |
| `wotd` binary (stripped, thin LTO; SQLite, TLS and the web UI baked in) | **17 MB** |
| `wot` CLI binary | **5.8 MB** |
| `wot-desktop` binary | **45 MB** |
| `wot-desktop` idle window | **~100 MB RSS** (38 MB physical footprint; most of it is the GPU stack), 0.0% CPU |
| Runtime dependencies | none: SQLite is compiled in, TLS is rustls. No Node, Python or webview. |

For context, here is what other projects **claim** for themselves (their numbers, their machines,
their methods; I haven't verified them):

| Project | Language | Claimed RAM |
|---|---|---|
| [NullClaw](https://github.com/nullclaw/nullclaw) | Zig | ~1 MB peak RSS |
| [ZeroClaw](https://github.com/zeroclaw-labs/zeroclaw) | Rust | "<5 MB" (older README revision) |
| [PicoClaw](https://github.com/sipeed/picoclaw) | Go | "<10 MB", recent builds 10–20 MB |
| [OpenClaw](https://github.com/openclaw/openclaw) | TypeScript | ">1 GB" according to competitors' tables |

So no, it's not the smallest agent around. The Zig and minimal Rust ones are smaller. sheys-wot
trades a few MB for a lot more features (multi-agent, memory, skills, jobs, vault, MCP, compaction,
and a desktop app). How to reproduce the numbers: [Measuring](#measuring).

## Screenshots

| | |
|---|---|
| ![Chat with an approval card](docs/screenshots/launch.png) | ![Tool calls](docs/screenshots/tools.png) |
| **Quick chat** with the default wot (the crown) and a "Needs your OK" approval card | **Tool calls**: bash, http and read results, expandable inline |
| ![Every wot busy at once](docs/screenshots/expressions.png) | ![Memory](docs/screenshots/memory.png) |
| **Several wots at work**: each face shows what it's doing (searching, editing, saving memory, running a command) | **Memory**: facts, preferences and episodes, superseding, shared vs private, "Dream now" |
| ![Jobs](docs/screenshots/jobs.png) | ![Face editor](docs/screenshots/face-editor.png) |
| **Jobs**: per-wot cron (agent or script) and the live runs rail | **Wot faces**: 14 shapes, moods, accessories, colours |

All screenshots come from the native desktop app (`wot-desktop`), rendered headlessly from its
built-in demo scenes (`--snap out.png --scene <name>`, debug build). The data is demo data.

## Features

### Agents
- **Wots**: named agents, each with its own `AGENTS.md` persona, workspace, memory and skills,
  living in `<data>/bots/<name>/`.
- **Wot-to-wot messaging**: a reply that *starts with* `@name` goes to that wot, like messaging a
  teammate (hop cap of 8 so they can't ping-pong forever).
- **Quick chats** with a default wot (the one with the crown); switch wots from the composer.
- **The default wot manages the others**: create wots, rewrite their personas, change their faces,
  delete them (always behind a confirmation card).
- **Tools**: `read`, `write`, `edit` (hashline), `bash` (foreground or background), `http`,
  `websearch`, `memory`, `skill`, `secret`, `sessions`, `job`, `task`, `delegate`, `react`,
  `wots`, plus any MCP server's tools. Independent tool calls run in parallel waves.

### Memory and learning
- **Core notes**: a shared `USER.md` (about you) and a private `MEMORY.md` per wot.
- **Archival memory** in SQLite FTS5 (BM25): facts, preferences, procedures and episodes with
  importance, **fact superseding** (new facts replace stale ones, history kept), recency decay, and
  a searchable index of every past transcript.
- **Proactive recall**: before each turn a keyword search (no model call) attaches relevant
  memories to your message, labelled untrusted.
- **Dreaming**: idle wots consolidate transcripts into memory and curate their skills.
- **Self-written skills**: wots create, patch, rate and share `SKILL.md` files themselves, with no
  approval queue. Every change is versioned and revertible, edits that make things worse are
  auto-reverted, and pinned skills are locked.
- **Passive learning** (on by default, `wot passive off`): post-task review, idle dreaming and
  daily housekeeping (stale after 30 days, archived after 90).

### Long runs
- **Compaction**, cheapest tier first: **shake** (stub old tool output) → **remote** (provider
  native) → **snap** (old history rendered as bitmap pages for vision models) → **summary**
  (incremental). Memory is saved before history is dropped, and a pre-summary is warmed at ~85%.
- **Prompt-cache discipline**: the system prompt is frozen per session and dynamic context rides on
  the user message, so the cached prefix rebuilds byte-for-byte.
- **Stuck guard**: pauses runs that loop (4 identical call+result pairs, 5 identical errors, a
  6-step ping-pong) or exceed a per-run token cap.
- **Message queue**: type while a turn runs and the message waits its turn; "send now" interrupts.

### Autonomy and safety
- **Approval modes** `ask` (default) / `auto` / `yolo`, per tool-call risk. Read-only shell commands
  are recognised and don't prompt.
- **Secret vault**: wots *use* API keys but never *read* them. ChaCha20-Poly1305 at rest; injected
  only into host-allowlisted https requests or one command's environment, and scrubbed from all
  output.
- **Guardian**: a cheap-model judge reviews unattended or credentialed calls and returns allow,
  deny or ask. It never sees tool output or web content.
- **Sub-agents** (`delegate`): fresh unattended runs with narrowed tools, which you can steer
  mid-run and which return a structured report.
- **Jobs**: per-wot cron (`agent` or `script`), approved once at creation, with run history and
  catch-up after downtime.
- **Background tasks**: `bash background: true` detaches; completion lands back in the chat.

### Integrations and clients
- **MCP**: stdio and streamable HTTP servers, global or per wot, with OAuth sign-in, hot reload
  between model steps, and secrets in env/headers resolved only at connect time.
- **Providers**: any OpenAI-compatible chat API (OpenCode Go by default), or drive the `claude`,
  `opencode` or `omp` CLIs you're already signed in to.
- **`wot` CLI**: setup wizard, chat/run, models, modes, memory, skills, jobs, secrets, MCP, daemon
  control.
- **`wot-desktop`**: a native, GPU-rendered app on [Anomaly Rune](https://github.com/anomalyco/rune).
  No webview, no Electron, no tokio in the UI process. Spring animations, wot faces with moods, and
  a live sub-agent strip.
- **Web UI**: a single embedded HTML file on loopback, for debugging.

## Pros and cons

**Pros**

- **Tiny and quiet.** One Rust binary, embedded SQLite, about 11 MB idle and nothing spinning
  while idle. It's fine to leave running on a small Linux box or a laptop.
- **Agents that actually get better.** Memory with superseding and decay, self-written skills with
  outcome tracking and auto-revert, and dreaming while idle.
- **Multi-agent for real.** Named wots with their own memory and workspace, messaging each other,
  delegating to sub-agents and running cron jobs.
- **The event log is the truth.** Every session is an append-only SQLite log, and clients can
  disconnect and reconnect whenever they like. The CLI, web UI and desktop app all see the same
  state.
- **Honest about safety.** Use-not-read secrets, a guardian for unattended work, conservative
  approvals, and untrusted text labelled as data.
- **Cheap on tokens.** A frozen prompt prefix for provider caching, tiered compaction that tries the
  free tiers first, and hashline edits that cut output tokens.
- **A native desktop app** that starts instantly and doesn't ship a browser.

**Cons (read these)**

- **No sandbox.** No Landlock, seccomp or Seatbelt yet. Approved commands run as you. `yolo` is
  exactly as dangerous as it sounds. See [SECURITY.md](SECURITY.md).
- **macOS and Linux only.** The daemon uses Unix sockets; there is no Windows build. The desktop app
  is only built in CI for macOS.
- **Provider support is thin.** It's built for OpenCode Go (OpenAI-compatible). There's no native
  Anthropic or OpenAI API client yet, only driving the `claude`/`opencode`/`omp` CLIs.
- **Keyword-only recall.** The embedding fusion code exists, but no embedding provider is wired
  up.
- **No mobile app yet.** The daemon side is ready (encrypted remote access through your own tunnel,
  QR pairing, revocable phones), but there is no app or push notifications. Approval cards can't
  wake your phone.
- **Unsigned macOS binaries.** You'll need `xattr -d com.apple.quarantine`.
- **Pre-1.0 and churny.** Minor versions may break the protocol, settings or on-disk data. The
  desktop app sits on a pre-release GUI framework pinned by git rev.
- **One maintainer, mostly AI-written.** There are 800+ tests, but it has had one heavy user.
  `apps/desktop/src/main.rs` is 26k lines and needs splitting.
- **The desktop app is not tiny.** It needs no webview, but a GPU UI still costs ~100 MB RSS (38 MB
  physical footprint) and a 45 MB binary. Only the daemon is truly small.
- **The web UI is a debug tool**, not a product.

## Where I stole it from

The ideas, not the code. Go star these.

| Idea in sheys-wot | Stolen from |
|---|---|
| Desktop UI feel: a thread-first layout, calm dense chrome, "a dropped frame is a bug" | [T3 Code](https://github.com/pingdotgg/t3code) (pingdotgg) |
| Bot roster with blob avatars, "Needs your OK" cards, the idea that a bot is a persistent agent and a chat is how you talk to it | xAI's Grok Bot ([design post](https://x.ai/news/designing-grok-bot)) |
| Hashline edits (`LINE:HASH` anchors), the tiered compaction chain (remote → snapcompact → shake), bitmap "snap" pages, model roles | [Oh My Pi](https://github.com/can1357/oh-my-pi) (can1357) |
| A tiny system prompt with 4 core tools (`read`/`write`/`edit`/`bash`), compaction cut points and summary template | [Pi](https://github.com/earendil-works/pi) (Mario Zechner) |
| Self-improving `SKILL.md` loop, `MEMORY.md`/`USER.md` core notes, background curator (stale → archived) | [Hermes Agent](https://github.com/NousResearch/hermes-agent) (Nous Research) |
| `Op` in, `Event` out: a UI-agnostic core; the guardian reviewer for risky calls | [Codex CLI](https://github.com/openai/codex) (OpenAI) |
| Append-only event log, `hello → snapshot → deltas` to clients | OpenCode / pi-durable |
| Stuck detector (repeat, error and ping-pong patterns) | [OpenHands](https://github.com/OpenHands/OpenHands) |
| Sleep-time "dreaming" memory consolidation | [Letta](https://github.com/letta-ai/letta) ([paper](https://arxiv.org/abs/2504.13171)) |
| Fact superseding / temporal invalidation | Zep / Graphiti, Mem0 |
| GPU-rendered Rust UI framework the desktop app is built on | [Anomaly Rune](https://github.com/anomalyco/rune) (the OpenCode team) |
| "Under 15 MB idle" as a target that's actually reachable | [ZeroClaw](https://github.com/zeroclaw-labs/zeroclaw) |

Where I think I improved on the source: Hermes caps memory at two tiny files with keyword search.
Here you get archival memory with superseding, decay, shared and private rows, and proactive
recall. Skill edits are outcome-tracked and auto-revert when they make things worse. Compaction
saves memory *before* discarding history, and compaction is itself an event, so the cached prompt
prefix never changes.

## How much of the plan is built

The project started from a private blueprint (a 5-stage roadmap). Here's the honest scorecard:

| Stage | Planned | Status |
|---|---|---|
| **1. Daemon + CLI** | event log, socket server, streaming LLM client with fallbacks, 4 core tools + hashline, stuck detector, **OS sandbox** | ✅ all except the **sandbox** (not started) |
| **2. Web UI** | embedded control plane, approval cards, multi-bot roster | ✅ as a single-file debug UI; the real UI went native instead |
| **3. Brain + TUI + phone alerts** | FTS5 + vector recall, superseding, skill loop, dreaming, vault, **TUI**, **Telegram/ntfy**, **shadow git checkpoints** | ✅ memory, skills, dreaming, vault · ⚠️ vectors (code, no provider) · ❌ TUI, Telegram/ntfy, checkpoints |
| **4. Mobile app** | native mobile client, push | ❌ not started |
| **5. Native desktop + power features** | GPU desktop app, ACP for Zed/JetBrains, stream rules (TTSR), repo map, browser takeover | ✅ desktop app (Rune, with full web-UI parity) · ❌ the rest |
| **Extras, not in the original plan** | | ✅ sub-agents + steering, cron jobs, background tasks, MCP + OAuth, guardian, compaction tiers, message queue, wot faces, onboarding |

Also open: daily per-wot spend caps, Git-tracked notes and skills, and auto-spawning the daemon from the desktop app.

## Install

**Early beta.** One command installs prebuilt `wot` + `wotd` (checksum-verified, no root needed):

```sh
# macOS and Linux
curl -fsSL https://raw.githubusercontent.com/muhammad-shameel-ks/sheys-wot/main/install.sh | sh

# Windows (PowerShell)
irm https://raw.githubusercontent.com/muhammad-shameel-ks/sheys-wot/main/install.ps1 | iex
```

It installs the newest release (pre-releases included) into `~/.local/bin` (Windows:
`%LOCALAPPDATA%\wot\bin`); pin one with `WOT_VERSION=0.1.0-beta.1`. Add `WOT_DESKTOP=1` to install the
desktop app too. **Or just download the desktop app** from the
[Releases](https://github.com/muhammad-shameel-ks/sheys-wot/releases) page: on first launch it
installs `wot` + `wotd` itself and starts the daemon. On Linux, grab the self-contained
`wot-desktop-v<version>-<target>.AppImage` (x86_64 or aarch64; `chmod +x` and run — works on Arch,
Fedora, Debian and other glibc ≥ 2.35 distros).

Windows also has a regular setup wizard, `wot-setup-<version>-x86_64.exe` on the
[Releases](https://github.com/muhammad-shameel-ks/sheys-wot/releases) page (per-user, no admin rights,
Start Menu entry, uninstaller in Settings > Apps).

Targets: macOS (Apple Silicon, Intel), Linux (x86_64, aarch64; glibc ≥ 2.34), Windows 10/11
(x86_64). On Windows the agent's shell tool needs bash, so the installer adds Git for Windows (via
winget) if it is missing. Binaries are unsigned for now (macOS Gatekeeper / Windows SmartScreen may
warn).

From source:

```sh
git clone https://github.com/muhammad-shameel-ks/sheys-wot && cd sheys-wot
just install            # wot + wotd → ~/.cargo/bin   (needs stable Rust + just)
wot setup               # API key, name your default wot, done
wot chat "hi"           # or: wot web   (debug web UI on 127.0.0.1:7777)

just install-app        # optional: desktop app (macOS Wot.app / Linux .desktop launcher)
```

The CLI starts the daemon on demand; `wot daemon status|start|stop|restart` controls it.

## Architecture

```
            wot (CLI)      wot-desktop (Rune, GPU)      web UI (debug)
                 \                 |                      /
           Unix socket (NDJSON)    |          WebSocket (loopback, Origin/Host checked)
                   \               |                    /
                    +------------- wotd ---------------+
                    |  sessions · approvals · @-routing · jobs · sub-agents · MCP hub |
                    +------------------ wot-core -------------------------------------+
                    |  agent loop · tools · compaction · guard · memory · skills ·   |
                    |  vault · guardian · LLM client                                 |
                    +------- SQLite (WAL): append-only event log + per-wot memory.db +
```

| Path | Role |
|---|---|
| `crates/protocol` | Wire types (`Op` in, `ServerMessage`/`SessionEvent` out), TypeScript via ts-rs |
| `crates/core` | Agent loop, tools, event log, LLM client, memory, skills, vault, guardian, MCP |
| `crates/daemon` | `wotd`: socket + web server, approvals, wots, routing, jobs, background tasks |
| `crates/client`, `crates/cli` | `wot` and its daemon connection |
| `apps/desktop` | `wot-desktop`, a native Rune app (its own Cargo workspace) |
| `apps/web/index.html` | Debug web UI, embedded in `wotd` |

[`AGENTS.md`](AGENTS.md) is the full map: every feature, where it lives, and the gotchas.

## Measuring

```sh
cargo build --release -p wot-daemon -p wot-cli
export WOT_DATA_DIR=$(mktemp -d) WOT_CONFIG_DIR=$(mktemp -d) WOT_SOCKET=/tmp/wot-m.sock
target/release/wotd & sleep 30
ps -o rss=,%cpu= -p $!        # RSS in KB
wot daemon stop
```

## Contributing

PRs welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first; the short version is that every change
has to earn its RAM. Security issues go through [SECURITY.md](SECURITY.md), and the
[Code of Conduct](CODE_OF_CONDUCT.md) applies everywhere.

## License

[Apache-2.0](LICENSE). The projects credited above have their own licenses; no code from them is
included.
