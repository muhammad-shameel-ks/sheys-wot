#!/usr/bin/env bash
# Build wot-desktop (release) and install it as a launchable app with its logo.
#   macOS: ~/Applications/Wot.app (Dock/Finder/Spotlight icon from AppIcon.icns)
#   Linux: ~/.local/bin/wot-desktop + wot.desktop launcher + hicolor icons
# Usage: apps/desktop/scripts/install-app.sh [--no-build]
# Logo source: apps/desktop/assets/logo/wot.svg (AppIcon.icns and the PNGs are
# rendered from it with rsvg-convert + iconutil).
set -euo pipefail

desktop="$(cd "$(dirname "$0")/.." && pwd)"
logo="$desktop/assets/logo"
bin="$desktop/target/release/wot-desktop"

if [[ "${1:-}" != "--no-build" ]]; then
    cargo build --release --manifest-path "$desktop/Cargo.toml"
fi
[[ -x "$bin" ]] || { echo "missing $bin (build first)" >&2; exit 1; }

case "$(uname -s)" in
Darwin)
    app="$HOME/Applications/Wot.app"
    mkdir -p "$HOME/Applications"
    # Replace only our own bundle.
    [[ "$app" == *"/Wot.app" ]] && rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$bin" "$app/Contents/MacOS/wot-desktop"
    cp "$logo/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
    version="$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$desktop/Cargo.toml" | head -1)"
    cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Wot</string>
    <key>CFBundleDisplayName</key><string>Wot</string>
    <key>CFBundleIdentifier</key><string>dev.sheys.wot</string>
    <key>CFBundleExecutable</key><string>wot-desktop</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>${version:-0.1.0}</string>
    <key>CFBundleShortVersionString</key><string>${version:-0.1.0}</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
    # Ad-hoc sign so Gatekeeper treats the copied binary as one app.
    codesign --force --sign - "$app" >/dev/null 2>&1 || true
    touch "$app"
    echo "installed $app  (open it with: open \"$app\")"
    ;;
Linux)
    data="${XDG_DATA_HOME:-$HOME/.local/share}"
    bindir="$HOME/.local/bin"
    mkdir -p "$bindir" "$data/applications"
    install -m 755 "$bin" "$bindir/wot-desktop"
    for size in 256 512; do
        dir="$data/icons/hicolor/${size}x${size}/apps"
        mkdir -p "$dir"
        install -m 644 "$logo/wot-$size.png" "$dir/wot.png"
    done
    mkdir -p "$data/icons/hicolor/scalable/apps"
    install -m 644 "$logo/wot.svg" "$data/icons/hicolor/scalable/apps/wot.svg"
    cat >"$data/applications/wot.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Wot
Comment=Your team of wots
Exec=$bindir/wot-desktop
Icon=wot
Terminal=false
Categories=Utility;Development;
StartupWMClass=wot-desktop
DESKTOP
    command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
    command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$data/icons/hicolor" || true
    echo "installed $bindir/wot-desktop and $data/applications/wot.desktop"
    ;;
*)
    echo "unsupported OS: $(uname -s)" >&2
    exit 1
    ;;
esac
