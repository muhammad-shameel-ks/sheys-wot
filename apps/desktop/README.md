# wot desktop — Grok-bot-inspired native app in Anomaly Rune

A native desktop client (macOS, Linux, Windows) for sheys-wot wots, built with
[Anomaly Rune](https://github.com/anomalyco/rune) (the OpenCode team's GPU-rendered
Rust UI framework). Grok-bot-style layout from the reference shot: colourful
blob-bot roster on the left (tiles + rows), chat bubbles, "Needs your OK"
approval cards, an "Exploring" thinking orbit, and a pill composer.

![Launch Bot conversation](demo/launch.png)
![Editing a message](demo/editing.png)

This is its **own Cargo workspace** (`apps/desktop/Cargo.toml` declares `[workspace]`
and is not a member of the root workspace), so the Rune dependency stack — and its
nine `[patch.crates-io]` git pins — never slows down the daemon's
`cargo test --workspace` / clippy gates.

## Run it

```sh
wot daemon start            # or however you normally run wotd
cargo run --manifest-path apps/desktop/Cargo.toml
# …or the built binary:
apps/desktop/target/debug/wot-desktop
```

If `wotd` is not installed it installs `wot` + `wotd` first (the same checksum-verified script as `install.sh` / `install.ps1`), then starts the daemon (`WOT_NO_AUTOSTART=1` turns this off). It connects over the **Unix socket** (Windows: a loopback TCP port named in `<data dir>\\ipc.json`, with the token from that file) (`$WOT_SOCKET`, else
`$XDG_RUNTIME_DIR/sheys-wot/wotd.sock`, else `<data dir>/wotd.sock` — same
resolution as `crates/core/src/paths.rs`), speaks `hello → snapshot → deltas`
exactly like the web UI and CLI client, and reconnects automatically. If `wotd`
isn't reachable it shows a seeded **demo conversation** (the screenshot scene,
fully interactive locally) and swaps to your real wots the moment the daemon
answers — the sidebar footer shows which mode you're in.

Environment:

| Var | Effect |
|---|---|
| `WOT_SOCKET` | daemon socket path (same as the daemon) |
| `WOT_NO_AUTOSTART=1` | never install or start `wotd` |
| `WOT_NO_UPDATE_CHECK=1` | skip background update checks (manual Check still works) |
| `WOT_REPO` / `WOT_BASE_URL` | override the release repo / download root for updates (and inherited by the first-run install script) |
| `WOT_DESKTOP_DEBUG=1` | log connection + every daemon message type to stderr |
| `WOT_DESKTOP_NO_DAEMON=1` | never connect; demo seed only |

## Build / test / verify headlessly

Rune apps render headless, which is how this was verified:

```sh
cargo test --manifest-path apps/desktop/Cargo.toml   # fold + interaction tests
cargo clippy --manifest-path apps/desktop/Cargo.toml --all-targets -- -D warnings

# screenshots of the animated states (demo scenes):
cargo run --manifest-path apps/desktop/Cargo.toml -- --snap out.png --scene launch
cargo run --manifest-path apps/desktop/Cargo.toml -- --snap out.png --scene editing --chrome
cargo run --manifest-path apps/desktop/Cargo.toml -- --list-scenes   # launch thinking editing approval paused

# scripted interaction -> MP4 (tap by element key, type, keys):
cargo run --manifest-path apps/desktop/Cargo.toml -- \
  --script script.json --scene launch --video demo.mp4
# {"t":0.5,"type":"tap","key":"approval-primary"} / {"type":"type","text":"…"} / {"type":"tap","key":"composer-send"}
```

Release: `cargo build --release --manifest-path apps/desktop/Cargo.toml`.

## How it's wired

- **Bridge thread** (`io_loop`): a std thread owns the socket, does the `Hello`
  handshake, forwards each NDJSON line into an inbox `VecDeque` and wakes Rune.
  UI handlers write ops through a shared writer handle. No tokio in the UI process.
- **`poll` folds events** into state and calls `tx.animated()` whenever it applied
  a daemon message — Rune only plays entrances in "animated" commits, and daemon
  commits are unprompted, so without this every arrival would land instantly.
- **The fold** mirrors `apps/web/index.html` step for step: bots/sessions lists
  (3 s re-list, there is no push for roster changes), subscribe → snapshot ->
  delta replay, dedupe by per-session `seq`, `sub`/`job` sessions hidden,
  quick chats in their own section, draft-first-message `start_chat` with the
  default wot preselected (the wot itself relays `@mentions` — the app never
  parses composer text).
- **Wire shapes are read as JSON values**, like the web UI, so the desktop app
  tolerates protocol additions; new fields stay `#[serde(default)]` daemon-side.
  One shape to know: `session_created.session` is a bare id string.

## Animation system (all Rune-native, no timers in app code)

Spring tokens are `rune::tok::motion` pairs (`SNAP` 250 ms, `SETTLE` 300 ms,
`REFLOW` 400 ms, `MORPH` 300 ms/0.16 bounce, `POP` 250 ms/0.15, exits ~15% shorter).
Reduced Motion is handled by Rune's property classes: spatial lanes snap, opacity
lanes become a ≤180 ms fade, loops hold their calm pose.

Idle memory: when the window loses focus, decorative loops hold their calm pose
and Rune caps any remaining unsteered motion at 1 Hz (`ambient_fps(30)` focused,
`unfocused_fps(1)` unfocused). With nothing drawing, Rune rests after 2 s and
releases its GPU/text/image caches plus the app caches cleared in `on_rest`.

| Event | Animation |
|---|---|
| Message arrives (`user_message`, first `assistant_text_delta`) | Keyed bubble rises 8 pt + fades + scales .98 on `SETTLE`; siblings reflow on `REFLOW`; 30 ms stagger per row |
| Streaming deltas | Markdown is formatted as it arrives (`live_md.rs`): whole words are revealed at a steady pace and fade in over 180 ms, unfinished markup waits; blinking caret bar (`looping` opacity) after the last word until the text is complete, which moves nothing else |
| Thinking (`running`, no stream yet) | Screenshot orbit: 3 dots on a renderer-owned `LoopSpec::rotation(1.4s)` wrapper + breathing core, entering 120 ms late on `SETTLE`; verb label crossfades on key change ("Exploring" / "Running bash" / "Writing") |
| Tool call started/finished | Row slides in on `SNAP`; rim-dot spinner rotates (`looping`); on finish ✓ pops green / ✗ red gem shakes once (keyframe `Sequence`, glyph only); expandable output reflows |
| `guardian_review` | Amber audit line mounts inside the tool row (`SNAP`) |
| Approval requested/resolved | Card grows from the composer corner (`scale .96` + 14 pt rise, `MORPH` pair, crisp 160 ms opacity tween); exit rides the same presence transition; buttons press-scale with `INSTANT`/`SNAP` token motion |
| Secret requested/resolved | Same card choreography, amber border; the password field is masked (`.secure()`) and its value is never echoed into any state the view renders as text |
| Message queued/dequeued | Pills stack in with 50 ms stagger; "Send now" stops the turn and runs it first |
| Memory/skills/MCP/compacted/shaken/skill-learned notices | Centred pills slide/fade on `SNAP`, tap to expand (height `REFLOW`); compacted shows token drop and counts snap frames without rendering them |
| Paused / resumed | Thinking orbit exits, streaming bubble dims to 65%, amber banner springs in with a Resume pill; resume reverses it |
| Editing your message | Click your bubble: it morphs (`MORPH` — radius + fill spring) into a dark editor with Save/Cancel staggering in 60 ms later; Enter saves via `edit_message` |
| Switching wots / chats | Selection background is a `matched` element that **flies** between tiles/rows on `MORPH`; header pill morphs per bot |
| Bot avatars (focused) | Breathing (`looping` scale, staggered per bot), pill-eye blinks (repeating keyframe sequence, staggered), eyes widen and glance while that bot is running; status dots pulse (teal running / amber awaiting / red paused). Decorative loops pause while the window is unfocused so Rune can rest. |
| Composer | Mic button morphs into a send arrow with a `POP` scale the moment the draft is non-empty; border+glow spring on `SETTLE`; text is vertically centred (`align_y`) |
| Sending | Bubble enters on `SNAP`, scroll sticks to bottom (`stick_bottom`), thinking orbit is delayed 120 ms so instant replies don't flash it |

## Updating the Rune pin

Rune is pre-release: pin a `dev` rev (never rewritten) in
`apps/desktop/Cargo.toml` and mirror the `[patch.crates-io]` list from
`git show <rev>:Cargo.toml` in the Rune repo (`scripts/check_rune_pins.py` there
verifies; the current rev has no patches). Then `cargo test` + a `--snap` pass.
Current pin: `5def4f51c184f010bc15037ec72091bea1b1b0df`.

## Pages (full web-UI parity + product surfaces)

Sidebar navigation drives dedicated pages (the chat header pill swaps to the
page title; a bot/chat click returns to Chat):

- **Memory** (`library.rs`): per-wot search, core notes (`USER.md` shared /
  `MEMORY.md` private) editor, facts (share/forget, superseded dimming),
  transcript hits, Dream now.
- **Skills** (`library.rs`): skill cards (pin/share/delete, loads·wins·fails),
  background-learning changes with revert + diffs, Tidy now.
- **MCP Servers** (`mcp_page.rs`): status pills, tools list, enable/disable,
  OAuth sign-in (copyable link + paste-callback), sign-out, add/restart/remove.
- **Jobs & Runs** (`jobs_page.rs`): create agent/script jobs (cron), pause/run/
  delete, run reports, open run transcripts in chat, cancel runs.
- **Secrets** (`secrets_page.rs`): vault browser — add (masked, write-only),
  shared/autonomous with hosts, two-step delete. Values are never rendered.
- **Updates** (`updates.rs`, `updates_page.rs`): GitHub release check with the
  release changelog, in-app install of the desktop app + `wot` + `wotd`
  (SHA-256 verified), daemon restart and app relaunch, plus an
  update-available popup (dismissed versions persist in `desktop.json`).
- **Settings** (`settings_page.rs`): edits the shared `settings.json` directly
  (same file as the CLI): default model/effort/approval mode, default wot,
  passive learning, guard, compaction, embeddings; unknown keys preserved.
- **Appearance** (`theme.rs`, `appearance_page.rs`): Settings > Appearance — live
  theme cards, interface/code font pickers (bundled OFL JetBrains Mono, Cascadia
  Mono and OpenMono plus installed families in a searchable list; fonts in
  `assets/fonts/`), scale 80–150 % and text size steppers (⌘−/⌘+/⌘0), saved
  per device in `desktop.json` and applied from the first frame. Headless
  snapshots take `--wot-theme ID --wot-font ID --wot-code-font ID --wot-scale N
  --wot-text-size N` alongside `--scene`.
- **Wot admin modal** (`wot_admin.rs`): New wot, Persona edit, Global prompt
  (sidebar “Wots +”, chat-header Persona button, Settings page).
- **Markdown** (`markdown.rs`): hand-rolled renderer for assistant bubbles and
  long-form bodies (headings, bold/italic/code/links, lists, quotes, fences).
  `live_md.rs` feeds it a reply that is still streaming; only the growing end is parsed again.

Every page seeds demo data when `wotd` is unreachable, so
`--snap --scene settings|memory|skills|mcp|jobs|secrets|updates|updates-popup|persona` always works.

## Known gaps

- Mic button in the composer is a visual stub (no voice input yet).
- Long-form editors (persona, core notes, job task/script) use Rune's
  single-line-ish `TextEdit` in a tall field — functional, not a full editor.
- The daemon must already be running (or start later — the app reconnects);
  auto-spawning `wotd` is future work.
- In-chat secret cards use the daemon-suggested hosts and go autonomous when
  hosts are known; per-secret host editing lives on the Secrets page instead.
