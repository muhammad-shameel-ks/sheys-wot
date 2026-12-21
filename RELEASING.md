# Versioning, changelog and releases

## Versioning

- One version for the whole product: `[workspace.package] version` in `Cargo.toml`. Every crate
  inherits it; `apps/desktop/Cargo.toml` (its own workspace) is kept equal by the release script,
  and CI fails if they differ. `wot --version`, `wotd --version` and the daemon's
  `server_version` in the hello handshake all report it.
- [SemVer](https://semver.org). While `0.x`: **minor** = may break the wire protocol, settings or
  on-disk data (say how to migrate in the changelog); **patch** = fixes and compatible additions.
  Pre-releases look like `0.3.0-rc.1` and are published as GitHub pre-releases.
- Tags are `v<version>` and are created by the release workflow; don't hand-edit versions.

## Changelog

`CHANGELOG.md` follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Each PR with a
user-visible change adds a line under `## [Unreleased]` (`### Added | Changed | Deprecated |
Removed | Fixed | Security`). Write it for someone running wot, not for the reviewer. The
**Changelog** check enforces this; label a PR `no-changelog` for refactors, tests, CI or docs.
`just changelog-draft` lists PRs merged since the last tag, so you can see what is missing.

## Cutting a release

```sh
git switch main && git pull
just release minor        # or patch | major | 0.4.0 | 0.4.0-rc.1
```

This runs `scripts/release.sh prepare`. On a new `release/vX.Y.Z` branch it bumps both manifests
and lockfiles, moves `[Unreleased]` to `## [X.Y.Z] - date`, updates the compare links, commits,
pushes, and opens a PR whose body is the release notes. Review the notes, wait for CI, merge.

When the merge lands on `main`, `.github/workflows/release.yml`:

1. **Plan**: releases only if the version has a CHANGELOG section and no GitHub release yet.
   Every other push to `main` is a no-op.
2. **Build** in parallel:
   - `wot` + `wotd` (release profile, `--locked`) for `x86_64`/`aarch64` Linux (native Ubuntu 22.04
     runners, glibc ≥ 2.35, so Ubuntu 22.04+ / Debian 12+), `aarch64`/`x86_64` macOS
     (12+, combined onto one runner to cut macOS queue pressure) and `x86_64` Windows (`.zip`).
     Native builds are smoke-tested with `--version`.
   - **Desktop** (best effort, starts in parallel with CLI builds): `wot-desktop` for Apple Silicon
     and Intel macOS, `x86_64`/`aarch64` Linux (a tarball plus a self-contained
     `wot-desktop-<tag>-<target>.AppImage` built on Ubuntu 22.04 for glibc ≥ 2.35) and `x86_64`
     Windows. A failure here never blocks publishing CLI/daemon binaries.
3. **Windows installer** (best effort): builds `wot-setup-<version>-x86_64.exe` directly from the
   run's Windows artifacts via Inno Setup.
4. **Publish**: tag `vX.Y.Z` on the merge commit and create the GitHub release atomically in one
   step with the changelog section as notes, all CLI + desktop + installer assets, and a complete
   `SHA256SUMS`.

You can also push a `vX.Y.Z` tag on a `main` commit whose version and CHANGELOG match. To retry a
failed release, run the **Release** workflow by hand on `main`; it skips anything already
published.

## Installer

`installer/windows/wot.iss` (Inno Setup) builds `wot-setup-<version>-x86_64.exe` from the Windows
builds during each release (and `windows-installer.yml` can be run by hand with a tag to add the
wizard to an older release). CI compiles it and does a silent install + uninstall on every PR.

`install.sh` (macOS/Linux; Git Bash hands over to PowerShell) and `install.ps1` (Windows, native)
live at the repo root and are served from `main`, so they work for every release. They read the
newest release from the GitHub API (`/releases/latest` skips pre-releases), verify the archive
against `SHA256SUMS`, and animate only on a TTY. `WOT_DESKTOP=1` also installs the desktop app. The
desktop app runs the same scripts (pinned to its own version) when `wotd` is missing.

To test one without publishing, serve a directory holding the archive + `SHA256SUMS` and run
`WOT_BASE_URL=http://127.0.0.1:PORT WOT_VERSION=x.y.z sh install.sh`. CI does this for
`install.ps1` on Windows.

## CI

| Workflow | When | What |
|---|---|---|
| `ci.yml` | PRs, `main` | fmt (root + desktop), version/changelog check, clippy `-D warnings`, tests (Linux and Windows on PRs, plus a Windows daemon smoke test and an `install.ps1` run; Linux, macOS and Windows on `main`, skipping redundant Rust/macOS runs on docs-only or pure release-bump commits), generated TS bindings committed. `CI OK` is the one check to require in branch protection. |
| `desktop.yml` | changes under `apps/desktop/` | desktop tests on macOS, Linux, Windows; clippy on macOS; builds and smoke-checks the Linux AppImage (`apps/desktop/scripts/build-appimage.sh`) — skipping pure release version bumps |
| `changelog.yml` | PRs | `CHANGELOG.md` touched, unless labelled `no-changelog` (skips `release/*` and Dependabot) |
| `release.yml` | `main`, `v*` tags | the release pipeline above |

`just ci` runs the same gates locally.

## Not done yet

Code signing and notarization (macOS binaries need `xattr -d com.apple.quarantine`, Windows shows
SmartScreen), a `.app` bundle / MSI for the desktop app, Windows on ARM builds, package managers
(Homebrew, winget, apt), and a self-update command.
