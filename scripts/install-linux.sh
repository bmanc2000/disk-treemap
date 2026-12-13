#!/usr/bin/env bash
# Installs the release build for the current user: the binary in ~/.local/bin and a desktop
# entry, which WSLg also adds to the Windows Start menu. Build first: task build:release
set -euo pipefail
target="${CARGO_TARGET_DIR:-$(dirname "$0")/../target}"
bin="$target/release/disk-treemap"
[ -x "$bin" ] || { echo "No release build at $bin; run: task build:release" >&2; exit 1; }

install -Dm755 "$bin" "$HOME/.local/bin/disk-treemap"
install -Dm644 "$(dirname "$0")/../assets/icon.png" \
    "$HOME/.local/share/icons/hicolor/256x256/apps/disk-treemap.png"
install -d "$HOME/.local/share/applications"
cat > "$HOME/.local/share/applications/disk-treemap.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Disk Treemap
Comment=See what is using your disk space
Exec=$HOME/.local/bin/disk-treemap %f
Icon=disk-treemap
Terminal=false
Categories=Utility;System;
DESKTOP
echo "Installed $HOME/.local/bin/disk-treemap"
