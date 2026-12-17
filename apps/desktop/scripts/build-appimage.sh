#!/usr/bin/env bash
# Package a prebuilt wot-desktop Linux binary as a type-2 AppImage.
#
# linuxdeploy bundles the app's non-base shared libraries (fontconfig, xkbcommon, ...)
# and leaves glibc, the X11/Wayland client libraries, GPU drivers and the Vulkan loader
# to the host, so one file runs on Arch, Fedora, Debian and other glibc distros. Build it
# on the oldest Ubuntu you support (CI uses 22.04: glibc >= 2.35, Debian 12+ / Ubuntu 22.04+).
#
# Usage: apps/desktop/scripts/build-appimage.sh <wot-desktop-binary> <output.AppImage> [version]
#   LINUXDEPLOY         path to a linuxdeploy-<arch>.AppImage (default: download to cache)
#   WOT_APPIMAGE_CACHE  directory for the cached linuxdeploy download
set -euo pipefail

if [[ $# -lt 2 || $# -gt 3 ]]; then
  echo "usage: $0 <wot-desktop-binary> <output.AppImage> [version]" >&2
  exit 2
fi
bin="$1"
out="$2"
desktop="$(cd "$(dirname "$0")/.." && pwd)"
version="${3:-$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$desktop/Cargo.toml" | head -n1)}"

[[ "$(uname -s)" == Linux ]] || { echo "AppImages must be built on Linux" >&2; exit 1; }
[[ -x "$bin" ]] || { echo "missing executable $bin (build first)" >&2; exit 1; }
bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"

case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) echo "unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac

out_dir="$(dirname "$out")"
mkdir -p "$out_dir"
out_dir="$(cd "$out_dir" && pwd)"
out="$out_dir/$(basename "$out")"

cache="${WOT_APPIMAGE_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/wot-appimage}"
ld="${LINUXDEPLOY:-$cache/linuxdeploy-$arch.AppImage}"
if [[ ! -x "$ld" ]]; then
  mkdir -p "$(dirname "$ld")"
  echo "downloading linuxdeploy ($arch)" >&2
  curl -fsSL --retry 3 --retry-delay 2 -o "$ld.part" \
    "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$arch.AppImage"
  chmod +x "$ld.part"
  mv -f "$ld.part" "$ld"
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/wot-appimage.XXXXXX")"
trap 'rm -rf "$work"' EXIT

appdir="$work/AppDir"
mkdir -p "$appdir"
cp "$desktop/assets/logo/wot-512.png" "$work/wot.png"
cat >"$work/wot.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Wot
Comment=Your team of wots
Exec=wot-desktop
Icon=wot
Terminal=false
Categories=Utility;Development;
StartupWMClass=wot-desktop
DESKTOP

# No FUSE inside CI containers: let the AppImage runtime extract itself to run.
export APPIMAGE_EXTRACT_AND_RUN=1
export ARCH="$arch"
export LINUXDEPLOY_OUTPUT_VERSION="${version#v}"
ldai_output="$(basename "$out")"
export LDAI_OUTPUT="$ldai_output"
export OUTPUT="$ldai_output"
(
  cd "$out_dir"
  "$ld" --appdir "$appdir" \
    --executable "$bin" \
    --desktop-file "$work/wot.desktop" \
    --icon-file "$work/wot.png" \
    --output appimage
)

[[ -s "$out" ]] || { echo "expected AppImage was not created: $out" >&2; exit 1; }
chmod +x "$out"
echo "built $out"
