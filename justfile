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
