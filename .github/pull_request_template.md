## What and why

<!-- What changes for users or developers, and why. -->

## Checklist

- [ ] `just fmt`, `just lint`, `just test` pass (and the desktop test + clippy if `apps/desktop` changed)
- [ ] User-visible change recorded under `## [Unreleased]` in `CHANGELOG.md` (or label `no-changelog`)
- [ ] Protocol changes stay backward compatible (`#[serde(default)]`); `just types` re-run and committed
