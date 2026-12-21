#!/usr/bin/env bash
# Versioning, changelog and release helper. One source of truth for both local use (`just ...`)
# and CI (.github/workflows/*.yml). Bash + perl only, works on macOS and Linux.
#
#   release.sh version                 print the workspace version (Cargo.toml [workspace.package])
#   release.sh check                   versions in sync + CHANGELOG.md well-formed (CI gate)
#   release.sh notes <version>         print that version's CHANGELOG section (release notes)
#   release.sh is-bump [--releasable] [BASE [HEAD]]
#                                      exit 0 if diff BASE..HEAD only bumps versions (+ CHANGELOG)
#   release.sh draft                   list PRs merged since the last tag (to write Unreleased)
#   release.sh prepare <ver|major|minor|patch>
#                                      on a new release/v<ver> branch: bump versions, roll the
#                                      Unreleased changelog into <ver>, refresh lockfiles, commit
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
CHANGELOG=CHANGELOG.md
DESKTOP=apps/desktop/Cargo.toml
SEMVER='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$'

die() { echo "release: $*" >&2; exit 1; }

workspace_version() {
  perl -ne 'if (/^\[workspace\.package\]/) { $in = 1; next } $in = 0 if /^\[/; if ($in && /^version\s*=\s*"([^"]+)"/) { print $1; exit }' Cargo.toml
}

desktop_version() {
  perl -ne 'if (/^\[package\]/) { $in = 1; next } $in = 0 if /^\[/; if ($in && /^version\s*=\s*"([^"]+)"/) { print $1; exit }' "$DESKTOP"
}

# Body of "## [<name>]" up to the next "## [" heading, blank edges trimmed.
section() {
  NAME="$1" perl -e '
    my $want = quotemeta $ENV{NAME}; my ($in, @out) = (0);
    while (<>) {
      if (/^## \[/) { last if $in; $in = 1 if /^## \[$want\]/; next }
      last if $in && /^\[[^\]]+\]: /;   # link references at the bottom of the file
      push @out, $_ if $in;
    }
    my $s = join "", @out; $s =~ s/^\s+//; $s =~ s/\s+$//; print $s, ($s eq "" ? "" : "\n");
  ' "$CHANGELOG"
}

has_section() { grep -q "^## \[$(printf '%s' "$1" | sed 's/[.]/\\./g')\]" "$CHANGELOG"; }

# Returns 0 if $1 > $2 (SemVer 2.0.0 precedence).
version_gt() {
  local a="$1" b="$2" ca cb pa pb
  ca="${a%%-*}"; cb="${b%%-*}"
  pa=""; pb=""; [[ "$a" == *-* ]] && pa="${a#*-}"; [[ "$b" == *-* ]] && pb="${b#*-}"
  IFS=. read -r a1 a2 a3 <<<"$ca"; IFS=. read -r b1 b2 b3 <<<"$cb"
  for i in 1 2 3; do
    local x y; eval "x=\$a$i; y=\$b$i"
    (( x > y )) && return 0
    (( x < y )) && return 1
  done
  [[ -z "$pa" && -n "$pb" ]] && return 0
  [[ -n "$pa" && -z "$pb" ]] && return 1
  [[ -z "$pa" && -z "$pb" ]] && return 1
  local -a ap bp
  IFS=. read -ra ap <<<"$pa"; IFS=. read -ra bp <<<"$pb"
  local i max=${#ap[@]}
  (( ${#bp[@]} > max )) && max=${#bp[@]}
  for (( i = 0; i < max; i++ )); do
    local x="${ap[i]:-}" y="${bp[i]:-}"
    [[ -z "$x" && -n "$y" ]] && return 1
    [[ -n "$x" && -z "$y" ]] && return 0
    if [[ "$x" =~ ^[0-9]+$ && "$y" =~ ^[0-9]+$ ]]; then
      (( 10#$x > 10#$y )) && return 0
      (( 10#$x < 10#$y )) && return 1
    elif [[ "$x" =~ ^[0-9]+$ ]]; then
      return 1
    elif [[ "$y" =~ ^[0-9]+$ ]]; then
      return 0
    else
      [[ "$x" > "$y" ]] && return 0
      [[ "$x" < "$y" ]] && return 1
    fi
  done
  return 1
}

last_tag() { git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true; }

cmd_check() {
  local ws dv; ws="$(workspace_version)"; dv="$(desktop_version)"
  [[ "$ws" =~ $SEMVER ]] || die "workspace version '$ws' is not SemVer"
  [[ "$ws" == "$dv" ]] || die "version mismatch: Cargo.toml $ws vs $DESKTOP $dv (run: scripts/release.sh prepare)"
  [[ -f "$CHANGELOG" ]] || die "$CHANGELOG missing"
  grep -q '^## \[Unreleased\]' "$CHANGELOG" || die "$CHANGELOG has no '## [Unreleased]' section"
  grep -q '^\[Unreleased\]: ' "$CHANGELOG" || die "$CHANGELOG has no '[Unreleased]: <compare url>' link"
  # Every released heading must look like "## [x.y.z] - YYYY-MM-DD".
  local bad; bad="$(grep '^## \[' "$CHANGELOG" | grep -v '^## \[Unreleased\]$' \
    | grep -Ev '^## \[[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?\] - [0-9]{4}-[0-9]{2}-[0-9]{2}$' || true)"
  [[ -z "$bad" ]] || die "malformed CHANGELOG heading(s):"$'\n'"$bad"
  echo "ok: version $ws, changelog well-formed"
}

cmd_notes() {
  local v="${1:?usage: release.sh notes <version>}" body
  has_section "$v" || die "no '## [$v]' section in $CHANGELOG"
  body="$(section "$v")"
  [[ -n "$body" ]] || die "'## [$v]' section in $CHANGELOG is empty"
  printf '%s\n' "$body"
}

cmd_is_bump() {
  local releasable=0
  if [[ "${1:-}" == "--releasable" ]]; then
    releasable=1
    shift
  fi
  local base="${1:-HEAD^1}" head="${2:-HEAD}"
  git rev-parse --verify -q "$base" >/dev/null || return 1
  git rev-parse --verify -q "$head" >/dev/null || return 1

  local files f
  files="$(git diff --name-only "$base" "$head")"
  [[ -n "$files" ]] || return 1
  while IFS= read -r f; do
    case "$f" in
      CHANGELOG.md | Cargo.toml | Cargo.lock | apps/desktop/Cargo.toml | apps/desktop/Cargo.lock) ;;
      *) return 1 ;;
    esac
  done <<<"$files"

  # Ensure only version lines changed in manifests/lockfiles (never deps, features or profiles).
  local bad
  bad="$(git diff -U0 "$base" "$head" -- Cargo.toml Cargo.lock apps/desktop/Cargo.toml apps/desktop/Cargo.lock \
    | grep -E '^[+-]' | grep -Ev '^(---|\+\+\+) ' \
    | grep -Ev '^[+-]version *= *"[^"]+"$' || true)"
  [[ -z "$bad" ]] || return 1

  cmd_check >/dev/null 2>&1 || return 1
  if (( releasable )); then
    local ws; ws="$(workspace_version)"
    has_section "$ws" || return 1
    cmd_notes "$ws" >/dev/null 2>&1 || return 1
  fi
}

cmd_draft() {
  local since range; since="$(last_tag)"
  range="${since:+$since..}HEAD"
  echo "# PRs merged into main since ${since:-the beginning} (copy what users would notice into [Unreleased])"
  git log --first-parent --merges --format='%s%x1f%b%x1e' "$range" | perl -0x1e -ne '
    chomp; my ($s, $b) = split /\x1f/, $_, 2; next unless defined $s;
    next unless $s =~ /Merge pull request #(\d+)/; my $n = $1;
    my ($t) = grep { /\S/ } split /\n/, ($b // ""); $t //= $s; $t =~ s/^\s+|\s+$//g;
    print "- $t (#$n)\n";'
  echo
  echo "# Direct commits on main (not via PR)"
  git log --first-parent --no-merges --format='- %s (%h)' "$range"
}

cmd_prepare() {
  local arg="${1:?usage: release.sh prepare <version|major|minor|patch>}" cur new prev today base
  cur="$(workspace_version)"
  [[ "$cur" =~ $SEMVER ]] || die "current version '$cur' is not SemVer"
  IFS=. read -r M m p <<<"${cur%%-*}"
  case "$arg" in
    major) new="$((M + 1)).0.0" ;;
    minor) new="$M.$((m + 1)).0" ;;
    patch) new="$M.$m.$((p + 1))" ;;
    *) new="${arg#v}" ;;
  esac
  [[ "$new" =~ $SEMVER ]] || die "'$new' is not a SemVer version (x.y.z or x.y.z-rc.1)"
  git rev-parse -q --verify "refs/tags/v$new" >/dev/null && die "tag v$new already exists"
  has_section "$new" && die "$CHANGELOG already has a [$new] section"
  # The current version may be released only if it was never tagged (first release).
  # Exception: with no tags yet, the placeholder version may be released as its own pre-release.
  if [[ "$new" != "$cur" ]] && ! version_gt "$new" "$cur" \
      && ! { [[ -z "$(last_tag)" ]] && [[ "${new%%-*}" == "${cur%%-*}" ]]; }; then
    die "$new is not greater than $cur"
  fi
  if [[ "$new" == "$cur" ]] && [[ -n "$(git tag -l "v$cur")" ]]; then die "v$cur already released"; fi
  [[ -z "$(git status --porcelain)" ]] || die "working tree not clean"
  [[ "$(git branch --show-current)" == main ]] || die "run from main (releases are cut from main)"
  if git remote get-url origin >/dev/null 2>&1; then
    git fetch -q origin main --tags
    [[ "$(git rev-parse HEAD)" == "$(git rev-parse origin/main)" ]] || die "main is not in sync with origin/main (git pull first)"
  fi
  section Unreleased | grep -q '^- ' || die "[Unreleased] in $CHANGELOG has no entries; write them first (see: just changelog-draft)"

  prev="$(last_tag)"; today="$(date -u +%Y-%m-%d)"
  base="$(sed -n 's/^\[Unreleased\]: \(.*\)\/compare\/.*/\1/p' "$CHANGELOG")"
  [[ -n "$base" ]] || die "cannot read repo URL from the [Unreleased] link in $CHANGELOG"

  git switch -c "release/v$new"

  # Versions: workspace (all crates inherit) + the desktop app's own workspace.
  NEW="$new" perl -pi -e 'if (/^\[workspace\.package\]/) { $in = 1 } elsif (/^\[/) { $in = 0 } s/^version\s*=\s*"[^"]+"/version = "$ENV{NEW}"/ if $in' Cargo.toml
  NEW="$new" perl -pi -e 'if (/^\[package\]/) { $in = 1 } elsif (/^\[/) { $in = 0 } s/^version\s*=\s*"[^"]+"/version = "$ENV{NEW}"/ if $in' "$DESKTOP"

  # Changelog: Unreleased -> [new] - date, fresh empty Unreleased, compare links.
  NEW="$new" PREV="$prev" TODAY="$today" BASE="$base" perl -0pi -e '
    my ($n, $p, $d, $b) = @ENV{qw(NEW PREV TODAY BASE)};
    s/^## \[Unreleased\]\n/## [Unreleased]\n\n## [$n] - $d\n/m;
    my $link = $p ne "" ? "$b/compare/$p...v$n" : "$b/releases/tag/v$n";
    s/^\[Unreleased\]: .*\n/[Unreleased]: $b\/compare\/v$n...HEAD\n[$n]: $link\n/m;
  ' "$CHANGELOG"

  # Lockfiles record workspace member versions; refresh just those entries (offline first).
  cargo update --workspace --offline --quiet 2>/dev/null || cargo update --workspace --quiet
  cargo update --workspace --offline --quiet --manifest-path "$DESKTOP" 2>/dev/null \
    || cargo update --workspace --quiet --manifest-path "$DESKTOP"

  cmd_check >/dev/null
  git add Cargo.toml Cargo.lock "$DESKTOP" apps/desktop/Cargo.lock "$CHANGELOG"
  git commit -q -m "Release v$new"
  echo "Prepared v$new on branch release/v$new (previous: ${prev:-none})."
  echo "Release notes:"; echo; cmd_notes "$new" | sed 's/^/    /'
}

case "${1:-}" in
  version) workspace_version; echo ;;
  check) cmd_check ;;
  notes) shift; cmd_notes "$@" ;;
  is-bump) shift; cmd_is_bump "$@" ;;
  draft) cmd_draft ;;
  prepare) shift; cmd_prepare "$@" ;;
  *) sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
