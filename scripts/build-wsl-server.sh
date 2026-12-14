#!/usr/bin/env bash
# Build disk-treemap-server for WSL distros, statically linked (musl) so one binary runs on any
# distro, and put it where the Windows app looks for it: wsl/<arch>/ next to disk-treemap.exe,
# under target\debug and target\release. Run it in WSL from the repo root (`task wsl-server` on
# Windows does that). Needs Rust in the distro; adds the musl target if it's missing.
set -euo pipefail

arch=$(uname -m)
target="$arch-unknown-linux-musl"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
rustup target list --installed | grep -qx "$target" || rustup target add "$target"

# Build outside /mnt (faster, and apart from the Windows build's target/).
case "$(pwd)" in
  /mnt/*) export CARGO_TARGET_DIR="$HOME/.cache/disk-treemap/target" ;;
esac
cargo build -p dtm-server --release --target "$target"
bin="${CARGO_TARGET_DIR:-target}/$target/release/disk-treemap-server"

for profile in debug release; do
  dest="target/$profile/wsl/$arch"
  mkdir -p "$dest"
  cp "$bin" "$dest/disk-treemap-server"
  echo "$dest/disk-treemap-server"
done
file "$bin" 2>/dev/null || true
