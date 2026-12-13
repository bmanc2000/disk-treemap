#!/usr/bin/env bash
# Removes what install-linux.sh installed. Settings in ~/.config/DiskTreemap stay.
set -euo pipefail
rm -f "$HOME/.local/bin/disk-treemap" "$HOME/.local/share/applications/disk-treemap.desktop"
echo "Removed Disk Treemap."
