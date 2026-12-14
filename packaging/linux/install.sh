#!/usr/bin/env bash
# Installs perf-mon from this release folder for the current user:
# the binary to ~/.local/bin, plus icons and a launcher entry.
# Uninstall with: ./install.sh --uninstall
set -euo pipefail
cd "$(dirname "$0")"

BIN="$HOME/.local/bin"
SHARE="${XDG_DATA_HOME:-$HOME/.local/share}"
SIZES="32 64 128 256 512"

if [[ "${1:-}" == "--uninstall" ]]; then
  rm -f "$BIN/perf-mon" "$SHARE/applications/perf-mon.desktop" \
    "$SHARE/icons/hicolor/scalable/apps/perf-mon.svg"
  for size in $SIZES; do
    rm -f "$SHARE/icons/hicolor/${size}x${size}/apps/perf-mon.png"
  done
  echo "perf-mon removed."
  exit 0
fi

install -Dm755 perf-mon "$BIN/perf-mon"
for size in $SIZES; do
  install -Dm644 "icons/perf-mon-$size.png" "$SHARE/icons/hicolor/${size}x${size}/apps/perf-mon.png"
done
install -Dm644 icons/perf-mon.svg "$SHARE/icons/hicolor/scalable/apps/perf-mon.svg"
sed "s|^Exec=.*|Exec=$BIN/perf-mon|" perf-mon.desktop > "$SHARE/applications/perf-mon.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$SHARE/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$SHARE/icons/hicolor" || true

echo "Installed perf-mon to $BIN/perf-mon. Find it in your app launcher, or run 'perf-mon'."
case ":$PATH:" in *":$BIN:"*) ;; *) echo "Note: $BIN is not on your PATH." ;; esac
