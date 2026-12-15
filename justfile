default:
    @just --list

check:
    cargo check --workspace --all-targets

test:
    cargo test --workspace

# Regenerate TypeScript bindings into apps/web/src/generated/
types:
    cargo test -p wot-protocol

fmt:
    cargo fmt --all

lint:
    cargo clippy --workspace --all-targets -- -D warnings

daemon:
    cargo run -p wot-daemon

cli *ARGS:
    cargo run -p wot-cli -- {{ARGS}}

# Install both binaries (wot + wotd) to ~/.cargo/bin
install:
    cargo install --path crates/cli --locked
    cargo install --path crates/daemon --locked

# Every CI gate locally (fmt, versions/changelog, clippy, tests)
ci:
    cargo fmt --all --check
    cargo fmt --manifest-path apps/desktop/Cargo.toml --check
    scripts/release.sh check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo test --workspace --locked

# PRs merged since the last release, to help write CHANGELOG.md [Unreleased]
changelog-draft:
    scripts/release.sh draft

# Print the release notes (CHANGELOG section) for a version
release-notes VERSION:
    scripts/release.sh notes {{VERSION}}

# Cut a release: VERSION is x.y.z, x.y.z-rc.N, major, minor or patch.
# Bumps versions + CHANGELOG on branch release/vX.Y.Z and opens the PR; merging it publishes.
release VERSION:
    scripts/release.sh prepare {{VERSION}}
    git push -u origin HEAD
    gh pr create --base main --title "Release v$(scripts/release.sh version)" \
      --body "$(scripts/release.sh notes $(scripts/release.sh version))"

# Build and install the desktop app with its logo (macOS: ~/Applications/Wot.app; Linux: .desktop launcher)
install-app:
    apps/desktop/scripts/install-app.sh
