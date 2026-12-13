#!/usr/bin/env bash
# Prepares Ubuntu 24.04 or 26.04 (including under WSL2) to build and run Disk Treemap:
# system libraries, Rust (rustup) and Task (https://taskfile.dev). Safe to run again.
set -euo pipefail

if ! command -v apt-get >/dev/null; then
    echo "This script is for Ubuntu (apt)." >&2
    exit 1
fi
sudo=""
[ "$(id -u)" -ne 0 ] && sudo="sudo"

echo "==> System packages"
$sudo apt-get update -qq
# Build tools; the libraries winit and wgpu load at run time (Wayland, X11, OpenGL/EGL,
# Vulkan); the desktop portal rfd's folder picker talks to; xdg-utils for "Show in folder".
$sudo apt-get install -y -qq \
    build-essential pkg-config curl ca-certificates git \
    libxkbcommon-x11-0 libwayland-client0 libwayland-cursor0 libwayland-egl1 \
    libx11-6 libxcursor1 libxrandr2 libxi6 libgl1 libegl1 libvulkan1 mesa-vulkan-drivers \
    xdg-desktop-portal xdg-desktop-portal-gtk xdg-utils fonts-dejavu-core

echo "==> Rust"
if ! command -v cargo >/dev/null && [ ! -x "$HOME/.cargo/bin/cargo" ]; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
# shellcheck disable=SC1091
. "$HOME/.cargo/env"
rustup component add rustfmt clippy >/dev/null
# For `task deb`.
if ! command -v cargo-deb >/dev/null; then
    cargo install cargo-deb --locked --quiet
fi

echo "==> Task"
if ! command -v task >/dev/null; then
    arch="$(dpkg --print-architecture)"
    tmp="$(mktemp -d)"
    curl -fsSL "https://github.com/go-task/task/releases/latest/download/task_linux_${arch}.tar.gz" |
        tar -xz -C "$tmp" task
    $sudo install -m755 "$tmp/task" /usr/local/bin/task
    rm -rf "$tmp"
fi

echo
echo "Done: $(cargo --version), $(task --version)."
echo "Open a new shell (or run: . ~/.cargo/env), then: task --list"
