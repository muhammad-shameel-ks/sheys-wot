# Changelog

All notable changes to sheys-wot (`wot`, `wotd`, `wot-desktop`) are recorded here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). While the version is `0.x`, a minor
bump may break the wire protocol, settings or on-disk data; patch releases never do.

Every user-visible change adds a line under **[Unreleased]** in the same PR (sections: Added,
Changed, Deprecated, Removed, Fixed, Security). See [RELEASING.md](RELEASING.md).

## [Unreleased]

### Added

- Work (WIP): wots can start, follow and stop coding agents in your projects (new `work` tool), and coding agents can start
  other agents (`wot` MCP tools). Starting one follows the chat's approval mode.
- Desktop: Work section (WIP) for coding agents — projects and workspaces in the panel (search, filter, row menus, archive warnings), a New workspace flow on the normal composer with project/worktree/base pickers, agent transcripts with approval cards, queue, steer, todos and question cards, and a lineage view of agents started by chats or other agents (breadcrumb, sibling steps, child strip, family tree, shortcuts, waiting marks on ancestors).
- Desktop: clicking a picture opens it inside the app, fitted to the window, with arrow keys through a message's pictures
  and "Open in system viewer" for the usual one. Other files open as before.
- Desktop: a resizable right side panel toggled from the chat header beside the context ring, with tabs for Review (diffs), Browser (local servers opened in your system browser), Terminal, Open file, Media, Context usage and Routines; its tabs have shortcuts (⌃⌘R/B/T/P/M/K on macOS, Ctrl+Shift+R/B/T/P/M/K elsewhere).
- Desktop: Work workspaces get split panes with tabs for agents, terminals, files and changes; layouts, dividers and open tabs are saved per workspace.
- Desktop: system notifications on macOS, Windows and Linux when a reply is finished, a wot needs you or a job is stuck,
  only while the app is in the background; pressing one opens the chat. Switches for them and their sound in Settings > General.
- Desktop: code blocks show their language and a Copy button, and so do commands (a command on its own line, approval cards, bash details).
- Desktop: replies can be selected with the mouse, across paragraphs and code.
- Desktop: new chats greet you in many ways, by the name your wots remember, with a few personal lines written now and then
  in the background (`get_greetings`; off with passive learning).

### Changed

- Desktop: the Wots item in the rail shows a wot's face (one waiting for you, else the default wot).
- Desktop: squarer corners on buttons, inputs, cards, menus and modals, to match the app shell.
- Desktop: QR codes in chat sit centred on their own, without a card.
- Desktop: the thinking level is an animated slider, and stands apart from the model name in the message box.
- Desktop: Settings uses the same model picker as the message box.
- Desktop: a chat is accented in its wot's colour (links, list marks, your messages, main buttons, the model picker).
- The guardian allows by default and stops only what is destructive, leaks data or reaches outside what you asked for.

### Fixed

- Desktop: switches that are on no longer show a light line sticking out above them.
- Windows: starting the desktop app or its background commands no longer opens a terminal window.

## [0.1.0-beta.6] - 2027-01-01

### Added

- Desktop: tooltips on icon-only buttons and unlabelled status dots (short, theme-aware and following text size), such as new chat, filters, send, stop and run status.
- Desktop: each chat row has a three-dot menu (Pin/Unpin, Mark as unread/read, inline Rename, Delete with Undo); pinned chats group at the top, unread chats show a dot until opened, and the state is shared live across clients.
- Quick chats get short, meaningful automatic titles in the background (cheap model, one retry, cleaned in code),
  shown live in the sidebar and kept across restarts; a failed or secret-looking chat keeps its first-line title.
- Desktop: attach files to a message with the new + button, by dropping them on the chat or by pasting, in a roomier
  two-row message box.
- Wots receive attached files (`attachments` on `start_chat`/`send_message`): the daemon keeps a copy in the workspace,
  and models that accept images, video, audio or PDFs get them directly. Not available from paired phones.
- Models whose only native API is Responses (such as Muse Ember) are now used through it, so they can watch video.
- Remote access for phones through your own tunnel (`wot remote on wss://wot.example.com`), end-to-end encrypted so
  the tunnel provider cannot read it. `wot pair` shows a one-time QR code; `wot devices list|revoke` manages paired
  phones. Off by default. The mobile app itself does not exist yet.
- The default wot can set up phone access with you: it walks through the tunnel, checks that it works, shows the
  pairing QR code in the chat and is told when the phone is paired, failed or ran out of time. It never sees the code.
- Settings > Phones: turn phone access on or off, check the tunnel (also `wot remote check`), pair, and unpair phones.
- Links in chat open in the browser, and resting on one offers a QR code to open it on your phone. Wots can also draw
  QR codes in chat.
- `wot provider enable|disable <agent>` and `wot provider <agent> --path <file>`: turn an installed
  agent CLI on or off without changing the default, or point at one in an unusual place.
- Model effort is now passed on to OpenCode and Oh My Pi, and Oh My Pi reports token usage.
- Wots keep a todo list for longer work (new `todo` tool), shown live in the desktop app above the message box.
- Desktop: click a sub-agent to watch it work in a floating window, with its steps, a stop button and a link to
  the full transcript.
- Wots can have a free-form display name (spaces, unicode, emoji); the id used for @mentions is unchanged.
- Desktop: Settings > Appearance with live themes (Tokyo Night, Everforest, Catppuccin, Gruvbox, Nord, Dracula, Rosé Pine, Kanagawa, One Dark, Solarized), interface/code fonts (bundled JetBrains Mono, Cascadia Mono and OpenCode's OpenMono, or installed families), app scale 80–150% and text size, saved per device and applied from the first frame.

### Changed

- Desktop: grouped tool calls now show a natural-language summary ("Ran 67 commands, read 11 files, and searched 4 times") with a sweeping highlight while running, rolling live counts, type icons and one-line steps with between-step text inside an expanded rail; a single tool uses the same step line.
- Desktop: new app shell. An icon rail switches between Chats, Wots and the other pages, chats are grouped by date
  with search and filters, the side panel can be hidden, and the app always opens on a new chat.
- Settings > General: Providers is now one list (API and every agent) with a clear default, a "Make default" button
  and an on/off switch per agent. Every enabled agent's models show in the model picker, not only the
  default's. Rescan really re-checks what is installed.
- Desktop: sub-agents now share one collapsible panel with the todo list, attached to the message box. Finished and
  failed ones stay listed until your next message, or until you close them: todos, finished agents and the whole
  panel each have a close button.
- Sub-agents and agent jobs report only their final message, no longer everything they wrote while working.
- Desktop: a sub-agent's or background task's report is a slim divider in the chat with a View button, instead of a
  long message that looked like yours.
- Desktop: the `/`, `@`, model and usage popups attach to the message box in the same style and width.
- Desktop: replies are formatted while they stream and appear at a steady pace, instead of showing raw Markdown until
  they finish.
- Desktop: notices in a chat (compaction, learned skills, failed turns, ...) are plain lines instead of chips.
- Emoji reactions no longer show a "Using react" tool row or count as a tool in the chat, only the emoji.
- Desktop remembers the model picked for each chat across restarts.
- Claude Code and OpenCode stay open between steps of a chat instead of starting again each time, and
  OpenCode and Oh My Pi replies now stream as they are written. Idle ones close after five minutes.

### Fixed

- Installed agents (Claude Code, OpenCode, Oh My Pi) showed as "Not installed" when the daemon was
  started by the desktop app: it now uses the login shell's `PATH`, also for `bash` and MCP servers.
- OpenCode turns no longer leave sessions in your own OpenCode history (when the installed version
  supports it), and long conversations no longer hit the command-line length limit.
- Desktop: a failed turn now says why in the chat (e.g. "Usage limit reached for this model" with the
  provider's message) instead of only "Turn failed".
- OpenCode and Oh My Pi: an empty final reply no longer shows up in the chat as `{"reply":"","tool_calls":[]}`.
- A wot that reacted with an emoji while replying no longer answers the same message twice.
- Tool calls made through an agent CLI had ids that repeated between steps.
- Compaction in a chat using another provider asked it for the default provider's model.
- Naming the default wot during onboarding now renames it instead of creating a second wot beside `default`.

## [0.1.0-beta.5] - 2026-12-22

### Added

- Desktop: GFM markdown table parsing and rendering in chat bubbles and skill/memory bodies.
- Onboarding support for installed agent CLIs (`claude-code`, `opencode`, `omp`), live OpenCode Go API key verification (`Op::CheckApiKey`), and default model/thinking effort selection during both `wot setup` and desktop onboarding.

### Fixed

- Core: parse and execute raw DeepSeek DSML tool-call blocks (`< | DSML | calls>` / `<｜DSML｜function_calls>`) instead of leaking them into assistant chat text.
- Daemon no longer recreates the built-in `default` wot on restart after it was deleted in favour
  of another default wot.
- Release workflow: fixed the Linux desktop AppImage verification path (`$PWD` read after `cd`),
  which failed packaging with exit 127 and dropped the Linux desktop assets from v0.1.0-beta.5.
- Desktop and CLI onboarding edge cases: live starter persona sync and preservation of custom personas, re-editing on Back, saving over invalid-key or offline errors, clearing empty global prompts, full keyboard/scroll navigation, and landing quick chat on the chosen default wot.

## [0.1.0-beta.4] - 2026-12-17

### Fixed

- Desktop: giant white provider logos (e.g. the DeepSeek whale), smeared blobs over the wot list and
  Settings content spilling out of its modal. The lean Rune build had dropped the `uber-shaders` and
  `layer-effects` features, which pushed the renderer onto its simplified flat core.

## [0.1.0-beta.3] - 2026-12-17

### Added

- Linux AppImages of the desktop app (`wot-desktop-v<version>-<target>.AppImage`, x86_64 and aarch64)
  are built in CI and attached to releases: self-contained (bundles the app's shared libraries) so
  one file runs on Arch, Fedora, Debian 12+ and other glibc ≥ 2.35 distros.
- Windows setup wizard `wot-setup-<version>-x86_64.exe` (per-user install, PATH, Start Menu entry,
  uninstaller; installs Git for Windows via winget if bash is missing).
- Desktop **Updates** page with an in-app updater: checks GitHub releases, shows the release
  changelog (falls back to the tag's `CHANGELOG.md`), downloads the desktop app + `wot` + `wotd`
  with SHA-256 verification, restarts the daemon and reopens the app. A popup announces new
  releases ("Later" remembers the dismissed version); `WOT_NO_UPDATE_CHECK=1` skips background
  checks.

### Changed

- Desktop app: leaner Rune build (unused media/image/spell/WebGPU features dropped, thin LTO and
  stripped release), idle caches trimmed on rest, and unsteered motion capped at 30 fps focused /
  1 Hz unfocused with decorative loops paused in the background so idle memory and CPU drop.
- Desktop Settings is the single overlay hub: Memory, Skills, MCP Servers, Jobs & Runs, Secrets and
  Updates open inside its rail (Updates is no longer full-screen) with a back arrow to the prior
  settings section and a close X; the sidebar gear toggles Settings closed. The modal expands to
  full width on narrow windows, Memory and Jobs get a wot switcher, and the form modals (MCP, Jobs,
  Secrets, Wot admin, Face) stack above it and close on Escape, backdrop or their top-right X.
- Desktop UX polish: the update popup closes on Escape/outside click; sidebar search autofocuses,
  closes on Escape and says when nothing matches; `/models` has a close X; Escape cancels message
  editing; onboarding accepts Enter and shows Back on every step; Settings keeps unsaved drafts and
  offers "Run setup again"; the face editor fits the 900x600 window; MCP/Secrets show validation
  errors and reset form toggles; Secrets list real Used/Added dates; Jobs rail "+ New routine" opens
  the create modal and closing the rail resets the drill; Wots action errors stay visible.
- Desktop chat: the transcript sits in a centred 720 pt column matching the composer, and sending a
  message keeps the view pinned at the bottom instead of scrolling the new message to the top.

## [0.1.0-beta.2] - 2026-12-16

### Added

- Native Windows support: `wot.exe` and `wotd.exe` (loopback TCP endpoint with a per-user token file
  instead of a Unix socket; data in `%LOCALAPPDATA%\sheys-wot`, config in `%APPDATA%\sheys-wot`; the
  shell tool uses Git for Windows' bash). `install.ps1` installs them natively, without WSL.
- Desktop app builds for macOS (Apple Silicon and Intel), Linux (x86_64, aarch64) and Windows.
  The app now installs `wot` + `wotd` itself when they are missing and starts the daemon (set
  `WOT_NO_AUTOSTART=1` to opt out). `WOT_DESKTOP=1` makes the installers fetch the app too.

### Fixed

- The Windows installer no longer reports success when nothing was installed.

## [0.1.0-beta.1] - 2026-12-16

First tagged release. Everything built so far:

### Added

- One-line installers: `curl -fsSL …/install.sh | sh` (macOS, Linux; animated progress, SHA-256
  verified, installs to `~/.local/bin`) and `irm …/install.ps1 | iex` (Windows, runs the Linux build
  in WSL2). The first tagged release is an early beta (`0.1.0-beta.1`).
- `wotd` daemon: Unix-socket NDJSON server, loopback web UI, append-only SQLite (WAL) event log per
  session, approvals hub (`ask | auto | yolo`), turn recovery.
- `wot` CLI: login, models, chat/run, sessions, daemon control, onboarding wizard (`wot setup`).
- Wots: named agents with their own `AGENTS.md`, workspace, memory and skills; `@name` messaging
  between wots; quick chats with a default wot; wot management (create, persona edit, delete).
- Memory (FTS5, superseding facts, recency decay, dreaming), autonomous skills with versioned
  revert and passive learning.
- Context compaction (shake, remote, snap, summary), stuck/spend guard, message queue.
- Secret vault with guardian review, sub-agents (`delegate`), cron jobs, background shell tasks.
- MCP servers (stdio and streamable HTTP, OAuth), free web search tool, parallel tool waves.
- Native desktop app (`wot-desktop`, Anomaly Rune) with full web-UI parity.
- Wot faces: per-wot avatar editor (14 shapes, colours, eyes, resting moods, accessories), the
  default wot wears a crown, and wots can change faces through the `wots` tool (`face`).
- App logo and `just install-app`: installs `Wot.app` with its icon on macOS, or a `wot.desktop`
  launcher with hicolor icons on Linux.
- CI (fmt, clippy, tests, bindings drift, changelog check) and tag-based releases with prebuilt
  binaries for Linux and macOS.

### Fixed

- Desktop: the chat `…` menu (Memory, Skills, MCP, Jobs, Secrets) now shows on a new empty chat,
  and Settings lists those pages under "Pages".
- Desktop: frees its markdown cache when the window goes idle and no longer keeps a multi-MB read
  buffer after a large session snapshot.

[Unreleased]: https://github.com/muhammad-shameel-ks/sheys-wot/compare/v0.1.0-beta.6...HEAD
[0.1.0-beta.6]: https://github.com/muhammad-shameel-ks/sheys-wot/compare/v0.1.0-beta.5...v0.1.0-beta.6
[0.1.0-beta.5]: https://github.com/muhammad-shameel-ks/sheys-wot/compare/v0.1.0-beta.4...v0.1.0-beta.5
[0.1.0-beta.4]: https://github.com/muhammad-shameel-ks/sheys-wot/compare/v0.1.0-beta.3...v0.1.0-beta.4
[0.1.0-beta.3]: https://github.com/muhammad-shameel-ks/sheys-wot/compare/v0.1.0-beta.2...v0.1.0-beta.3
[0.1.0-beta.2]: https://github.com/muhammad-shameel-ks/sheys-wot/compare/v0.1.0-beta.1...v0.1.0-beta.2
[0.1.0-beta.1]: https://github.com/muhammad-shameel-ks/sheys-wot/releases/tag/v0.1.0-beta.1
