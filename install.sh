#!/bin/sh
# sheys-wot installer for macOS, Linux and Windows (via WSL2).
#
#   curl -fsSL https://raw.githubusercontent.com/muhammad-shameel-ks/sheys-wot/main/install.sh | sh
#
# Installs `wot` (CLI) and `wotd` (daemon) into ~/.local/bin after checking the archive against the
# release's SHA256SUMS. Needs only curl (or wget), tar and a sha256 tool.
#
# Environment:
#   WOT_VERSION      version to install, e.g. 0.1.0-beta.1 (default: newest release, pre-releases included)
#   WOT_DESKTOP=1    also install the desktop app (wot-desktop)
#   WOT_INSTALL_DIR  where to put the binaries (default: ~/.local/bin)
#   WOT_REPO         owner/name on GitHub (default: muhammad-shameel-ks/sheys-wot)
#   WOT_BASE_URL     download root holding the archive + SHA256SUMS (testing/mirrors)
#   NO_COLOR=1       no colours; the animation is skipped automatically when not on a terminal
#
# POSIX sh on purpose: no bashisms, runs under dash/ash/busybox.
set -eu

REPO="${WOT_REPO:-muhammad-shameel-ks/sheys-wot}"
DEST="${WOT_INSTALL_DIR:-$HOME/.local/bin}"
WANT="${WOT_VERSION:-}"

# ---- windows: hand over to PowerShell (Git Bash / MSYS / Cygwin) ------------------------------
case "$(uname -s 2>/dev/null || echo unknown)" in
  MINGW* | MSYS* | CYGWIN*)
    if command -v powershell.exe >/dev/null 2>&1; then
      exec powershell.exe -NoProfile -ExecutionPolicy Bypass -Command \
        "irm https://raw.githubusercontent.com/$REPO/main/install.ps1 | iex"
    fi
    echo "Windows detected: run  irm https://raw.githubusercontent.com/$REPO/main/install.ps1 | iex  in PowerShell." >&2
    exit 1
    ;;
esac

# ---- terminal niceties ------------------------------------------------------------------------
if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != dumb ]; then
  FANCY=1
  B="$(printf '\033[1m')"; D="$(printf '\033[2m')"; R="$(printf '\033[0m')"
  C="$(printf '\033[36m')"; G="$(printf '\033[32m')"; Y="$(printf '\033[33m')"; E="$(printf '\033[31m')"
  CLR="$(printf '\r\033[2K')"
else
  FANCY=0; B=""; D=""; R=""; C=""; G=""; Y=""; E=""; CLR=""
fi
# The spinner needs a UTF-8 terminal; fall back to ASCII otherwise.
case "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" in
  *[Uu][Tt][Ff]-8* | *[Uu][Tt][Ff]8*) FRAMES="⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏"; OK="✔"; BAD="✘"; FULL="█"; EMPTY="░" ;;
  *) FRAMES="| / - \\"; OK="+"; BAD="x"; FULL="#"; EMPTY="-" ;;
esac

TMP=""
cleanup() {
  [ "$FANCY" = 1 ] && printf '\033[?25h'   # show cursor again
  [ -n "$TMP" ] && rm -rf "$TMP"
  return 0
}
trap cleanup EXIT
trap 'exit 130' INT TERM
[ "$FANCY" = 1 ] && printf '\033[?25l'     # hide cursor while animating

die() { printf '%s%s%s %s\n' "$CLR$E" "$BAD" "$R" "$*" >&2; exit 1; }

# Fetch a URL to stdout (quiet) or to a file.
fetch() {
  if command -v curl >/dev/null 2>&1; then
    if [ -n "${2:-}" ]; then curl -fsSL --retry 3 --connect-timeout 15 -o "$2" "$1"; else curl -fsSL --retry 3 --connect-timeout 15 "$1"; fi
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "${2:--}" "$1"
  else die "need curl or wget"; fi
}

# step "label" cmd args...  — run cmd in the background behind an animated spinner.
step() {
  label="$1"; shift
  if [ "$FANCY" != 1 ]; then
    printf '  %s ... ' "$label"
    "$@" && echo ok || { echo failed; exit 1; }
    return
  fi
  "$@" >"$TMP/step.out" 2>&1 &
  pid=$!
  i=0
  while kill -0 "$pid" 2>/dev/null; do
    for f in $FRAMES; do
      printf '%s  %s%s%s %s' "$CLR" "$C" "$f" "$R" "$label"
      sleep 0.08
      kill -0 "$pid" 2>/dev/null || break
    done
    i=$((i + 1))
  done
  if wait "$pid"; then
    printf '%s  %s%s%s %s\n' "$CLR" "$G" "$OK" "$R" "$label"
  else
    printf '%s  %s%s%s %s\n' "$CLR" "$E" "$BAD" "$R" "$label"
    sed 's/^/    /' "$TMP/step.out" >&2
    exit 1
  fi
}

# download URL FILE SIZE — progress bar driven by the growing file (SIZE bytes, 0 = unknown).
download() {
  url="$1"; out="$2"; size="$3"
  if [ "$FANCY" != 1 ]; then
    printf '  downloading %s ... ' "${url##*/}"
    fetch "$url" "$out" && echo ok || { echo failed; exit 1; }
    return
  fi
  fetch "$url" "$out" 2>"$TMP/dl.err" &
  pid=$!
  start="$(date +%s)"
  frame=0
  while kill -0 "$pid" 2>/dev/null; do
    have=0; [ -f "$out" ] && have="$(wc -c <"$out" | tr -d ' ')"
    set -- $FRAMES; n=$#; frame=$(( (frame + 1) % n )); shift "$frame"
    if [ "$size" -gt 0 ]; then
      pct=$(( have * 100 / size )); [ "$pct" -gt 100 ] && pct=100
      fill=$(( pct * 24 / 100 )); bar=""; k=0
      while [ "$k" -lt 24 ]; do
        if [ "$k" -lt "$fill" ]; then bar="$bar$FULL"; else bar="$bar$EMPTY"; fi
        k=$((k + 1))
      done
      printf '%s  %s%s%s downloading %s%s%s %s%3d%%%s  %s%s%s' "$CLR" "$C" "$1" "$R" "$G" "$bar" "$R" "$B" "$pct" "$R" "$D" "$(human "$have") / $(human "$size")" "$R"
    else
      printf '%s  %s%s%s downloading  %s%s%s' "$CLR" "$C" "$1" "$R" "$D" "$(human "$have")" "$R"
    fi
    sleep 0.06
  done
  if wait "$pid"; then
    printf '%s  %s%s%s downloaded %s(%s, %ss)%s\n' "$CLR" "$G" "$OK" "$R" "$D" "$(human "$(wc -c <"$out" | tr -d ' ')")" "$(( $(date +%s) - start ))" "$R"
  else
    printf '%s  %s%s%s download failed\n' "$CLR" "$E" "$BAD" "$R"; sed 's/^/    /' "$TMP/dl.err" >&2; exit 1
  fi
}

human() { awk -v b="$1" 'BEGIN { if (b >= 1048576) printf "%.1f MB", b/1048576; else printf "%d KB", b/1024 }'; }

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  elif command -v openssl >/dev/null 2>&1; then openssl dgst -sha256 "$1" | sed 's/^.*= //'
  else die "need sha256sum, shasum or openssl to verify the download"; fi
}

# ---- banner -----------------------------------------------------------------------------------
if [ "$FANCY" = 1 ]; then
  printf '\n  %s%s' "$B" "$C"
  for ch in s h e y s - w o t; do printf '%s' "$ch"; sleep 0.04; done
  printf '%s  %sself-hosted multi-agent daemon%s\n\n' "$R" "$D" "$R"
else
  printf '\nsheys-wot installer\n\n'
fi
TMP="$(mktemp -d "${TMPDIR:-/tmp}/wot-install.XXXXXX")"

# ---- platform ---------------------------------------------------------------------------------
case "$(uname -s)" in
  Darwin) os=apple-darwin ;;
  Linux) os=unknown-linux-gnu ;;
  *) die "unsupported OS: $(uname -s) (macOS, Linux and Windows via WSL2 are supported)" ;;
esac
case "$(uname -m)" in
  arm64 | aarch64) arch=aarch64 ;;
  x86_64 | amd64) arch=x86_64 ;;
  *) die "unsupported CPU: $(uname -m)" ;;
esac
target="$arch-$os"
# Rosetta: an x86_64 shell on Apple Silicon should still get the native build.
if [ "$os" = apple-darwin ] && [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
  target="aarch64-apple-darwin"
fi
if [ "$os" = unknown-linux-gnu ] && command -v ldd >/dev/null 2>&1 && ldd --version 2>&1 | grep -qi musl; then
  die "musl libc (Alpine) is not supported yet; the Linux builds need glibc >= 2.34"
fi
printf '  %s%s%s detected %s%s%s\n' "$G" "$OK" "$R" "$B" "$target" "$R"

# ---- version ----------------------------------------------------------------------------------
resolve_version() {
  # The "latest" release endpoint skips pre-releases, so list instead and take the newest tag.
  fetch "https://api.github.com/repos/$REPO/releases?per_page=1" |
    sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n1 >"$TMP/tag"
  [ -s "$TMP/tag" ]
}
if [ -n "$WANT" ]; then
  tag="v${WANT#v}"
elif [ -n "${WOT_BASE_URL:-}" ]; then
  die "set WOT_VERSION together with WOT_BASE_URL"
else
  step "finding the newest release" resolve_version
  tag="$(cat "$TMP/tag")"
fi
printf '  %s%s%s version %s%s%s\n' "$G" "$OK" "$R" "$B" "$tag" "$R"

# ---- download, verify, install ----------------------------------------------------------------
base="${WOT_BASE_URL:-https://github.com/$REPO/releases/download/$tag}"
fetch "$base/SHA256SUMS" "$TMP/SHA256SUMS" 2>/dev/null || die "no SHA256SUMS at $base (does release $tag exist?)"

# get_archive PREFIX BIN... — download PREFIX-$tag-$target.tar.gz, verify it, put the binaries in DEST.
get_archive() {
  prefix="$1"; shift
  name="$prefix-$tag-$target"
  expect="$(sed -n "s/^\([0-9a-f]\{64\}\)  *\**$name\.tar\.gz\$/\1/p" "$TMP/SHA256SUMS" | head -n1)"
  [ -n "$expect" ] || die "release $tag has no $prefix build for $target"
  size=0
  if command -v curl >/dev/null 2>&1; then
    size="$(curl -fsSLI "$base/$name.tar.gz" 2>/dev/null | tr -d '\r' | awk 'tolower($1)=="content-length:" {n=$2} END {print n+0}')"
  fi
  download "$base/$name.tar.gz" "$TMP/$name.tar.gz" "$size"
  verify() { [ "$(sha256_of "$TMP/$name.tar.gz")" = "$expect" ] || { echo "checksum mismatch for $name.tar.gz"; return 1; }; }
  step "verifying SHA-256" verify
  step "unpacking" tar -xzf "$TMP/$name.tar.gz" -C "$TMP"
  place() {
    mkdir -p "$DEST"
    for b in "$@"; do
      cp "$TMP/$name/$b" "$DEST/$b.new" && chmod 755 "$DEST/$b.new" && mv -f "$DEST/$b.new" "$DEST/$b" || return 1
      # Downloaded binaries carry the quarantine flag on macOS; they are unsigned for now.
      [ "$os" = apple-darwin ] && xattr -d com.apple.quarantine "$DEST/$b" 2>/dev/null || true
    done
  }
  step "installing $* to $DEST" place "$@"
}

get_archive sheys-wot wot wotd
# Optional desktop app: WOT_DESKTOP=1. (The app also installs wot + wotd itself on first launch.)
[ "${WOT_DESKTOP:-}" = 1 ] && get_archive wot-desktop wot-desktop

# ---- running daemon -> restart so it picks up the new binary ----------------------------------
if "$DEST/wot" daemon status >/dev/null 2>&1; then
  step "restarting the daemon" "$DEST/wot" daemon restart
fi

# ---- done -------------------------------------------------------------------------------------
installed="$("$DEST/wot" --version 2>/dev/null || echo wot)"
printf '\n  %s%s%s installed %s%s%s\n\n' "$G" "$OK" "$R" "$B" "$installed" "$R"
case ":$PATH:" in
  *":$DEST:"*) ;;
  *)
    shellrc='~/.profile'
    case "${SHELL:-}" in */zsh) shellrc='~/.zshrc' ;; */bash) shellrc='~/.bashrc' ;; esac
    printf '  %s!%s %s is not on your PATH. Add it:\n      %secho '"'"'export PATH="%s:$PATH"'"'"' >> %s && exec $SHELL%s\n\n' "$Y" "$R" "$DEST" "$D" "$DEST" "$shellrc" "$R"
    ;;
esac
if [ "${WOT_DESKTOP:-}" = 1 ]; then
  printf '  Next:  %swot-desktop%s   %s# the app; it walks you through setup%s\n         %swot setup%s / %swot chat "hi"%s   %s# or stay in the terminal%s\n\n' "$B" "$R" "$D" "$R" "$B" "$R" "$B" "$R" "$D" "$R"
else
  printf '  Next:  %swot setup%s   %s# API key, name your default wot%s\n         %swot chat "hi"%s\n         %sWOT_DESKTOP=1%s  re-run for the desktop app\n\n' "$B" "$R" "$D" "$R" "$B" "$R" "$D" "$R"
fi
printf '  %sThis is an early beta: expect rough edges. Issues: https://github.com/%s/issues%s\n\n' "$D" "$REPO" "$R"
