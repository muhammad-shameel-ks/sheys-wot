# Contributing to sheys-wot

Thanks for looking. This is a one-person project that went public, so expect a small, opinionated
codebase and a maintainer who will say no to things that cost RAM. Read this before you open a PR.

## The one rule: earn your footprint

The whole point of sheys-wot is a daemon that is **small, fast and idle when idle** (target: under
15 MB RSS and ~0% CPU while nothing is running). Every change has to earn its RAM, CPU, disk and
binary-size cost:

- Reuse the dependencies already in `Cargo.toml`. A new crate needs a reason in the PR description
  (what it replaces, what it costs in binary size and compile time).
- No background work nobody asked for: no polling loops, timers or threads that run while the
  daemon is idle.
- No needless allocation, cloning or copying on hot paths (the agent loop, event fold, socket I/O).
- No webview, Electron, Node or Python in the shipped product.

If a feature can't be made cheap, it should be off by default or live outside the daemon (an MCP
server, a script job, a skill).

## Before you start

- **Bugs:** open an issue with the bug template. Include `wot --version`, OS and steps.
- **Features:** open an issue (or a discussion) first, for anything bigger than a small fix. The
  "Not built yet" list in [`AGENTS.md`](AGENTS.md) is the roadmap; things on it are welcome,
  things that fight the design goal are not.
- **Security problems:** do **not** open a public issue, see [SECURITY.md](SECURITY.md).

## Setup

Requirements: stable Rust (edition 2024), [`just`](https://github.com/casey/just), macOS or Linux.
Windows is not supported (the daemon uses Unix sockets).

```sh
git clone https://github.com/muhammad-shameel-ks/sheys-wot && cd sheys-wot
just check          # cargo check
just test           # cargo test --workspace
just install        # wot + wotd into ~/.cargo/bin
wot setup           # first-run wizard (API key, default wot)
```

The desktop app is its **own Cargo workspace** (so its git-pinned GPU stack never slows the
daemon gates):

```sh
cargo run  --manifest-path apps/desktop/Cargo.toml
cargo test --manifest-path apps/desktop/Cargo.toml
```

### Testing against a fake model (no API key, no real data)

Run a throwaway daemon with its own data dir and a fake OpenAI-compatible server:

```sh
export WOT_GO_ROOT=http://127.0.0.1:9999   # your fake server
export WOT_DATA_DIR=$(mktemp -d) WOT_CONFIG_DIR=$(mktemp -d)
export WOT_SOCKET=/tmp/wot-test.sock        # keep socket paths under ~100 bytes
export WOT_WEB=127.0.0.1:7790 OPENCODE_API_KEY=k
wotd &
wot daemon stop                             # same env; never `pkill wotd` (kills your real one)
```

## Pull requests

1. Branch from `main`. `main` is protected: every change lands through a PR with green CI.
2. Keep PRs focused. One change, one PR.
3. Run the gates locally, they are the same ones CI runs:

   ```sh
   just fmt && just lint && just test        # or: just ci
   # if you touched apps/desktop:
   cargo test   --manifest-path apps/desktop/Cargo.toml
   cargo clippy --manifest-path apps/desktop/Cargo.toml --all-targets -- -D warnings
   ```

4. **Changelog:** a user-visible change adds one line under `## [Unreleased]` in
   [`CHANGELOG.md`](CHANGELOG.md) (Keep a Changelog sections), written for someone running wot.
   Refactors, tests, CI and docs: ask for the `no-changelog` label instead.
5. **Protocol:** daemon and clients can be different versions. New wire fields get
   `#[serde(default)]`; never rename or remove one in a patch release. If you changed
   `crates/protocol`, run `just types` and commit the regenerated TypeScript.
6. Don't bump versions by hand; `scripts/release.sh` owns them (see [RELEASING.md](RELEASING.md)).

## Code conventions

- `unsafe` is forbidden workspace-wide.
- Clippy runs with `-D warnings`; fix the lint rather than `#[allow]` it unless there's a reason
  in a comment.
- **Model output is data.** Anything that came from a model, a tool, the web or memory is
  untrusted: label it, never execute it as an instruction, and screen secrets before storing
  (`looks_secret`). Never log or store credentials.
- **Prompt-cache discipline.** The system prompt is frozen per session. Dynamic context attaches
  to the user message and is logged as an event, so earlier prompts rebuild byte-identically.
- **The event log is the truth.** Clients fold `hello → snapshot → deltas` and hold no authority.
- The desktop app mirrors the fold in `apps/web/index.html` step for step and reads wire shapes as
  JSON values. UI contract and design lock: [`AGENTS.md`](AGENTS.md), [`docs/design.md`](docs/design.md).

[`AGENTS.md`](AGENTS.md) is the full map of the codebase: what lives where, every feature, and the
gotchas. It is written for AI coding agents and humans alike. Read it.

## AI-written code

Most of this codebase was written with AI coding agents, and AI-assisted PRs are fine. You are
still the author: you must have read, run and understood every line you submit, and the PR
description should be yours. Unreviewed agent dumps get closed.

## License

By contributing you agree that your contribution is licensed under the
[Apache License 2.0](LICENSE), the same as the project.
