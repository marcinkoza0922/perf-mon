#!/usr/bin/env bash
# Installs perf-mon for the current user: release binary, icons and a desktop
# entry so it shows up in the application launcher with its icon.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release
install -Dm755 target/release/perf-mon "$HOME/.local/bin/perf-mon"

for size in 32 64 128 256 512; do
  install -Dm644 "assets/icons/perf-mon-$size.png" \
    "$HOME/.local/share/icons/hicolor/${size}x${size}/apps/perf-mon.png"
done
install -Dm644 assets/icons/perf-mon.svg \
  "$HOME/.local/share/icons/hicolor/scalable/apps/perf-mon.svg"
install -Dm644 assets/perf-mon.desktop "$HOME/.local/share/applications/perf-mon.desktop"

command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$HOME/.local/share/icons/hicolor" || true
echo "Installed. Make sure ~/.local/bin is on your PATH."
