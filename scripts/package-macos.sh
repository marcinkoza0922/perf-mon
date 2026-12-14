#!/usr/bin/env bash
# Builds a universal (Apple Silicon + Intel) perf-mon.app and wraps it in a
# .dmg. Run on macOS with both rust targets installed:
#   rustup target add aarch64-apple-darwin x86_64-apple-darwin
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${VERSION:-$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')}"
OUT="${OUT:-dist}"

cargo build --release --target aarch64-apple-darwin
cargo build --release --target x86_64-apple-darwin

APP="$OUT/perf-mon.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/perf-mon" \
  target/aarch64-apple-darwin/release/perf-mon \
  target/x86_64-apple-darwin/release/perf-mon
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"

# App icon: an .iconset from the PNGs, compiled by iconutil.
ICONSET="$(mktemp -d)/perf-mon.iconset"
mkdir -p "$ICONSET"
for size in 32 64 128 256 512; do
  cp "assets/icons/perf-mon-$size.png" "$ICONSET/icon_${size}x${size}.png"
done
cp assets/icons/perf-mon-32.png "$ICONSET/icon_16x16@2x.png"
cp assets/icons/perf-mon-64.png "$ICONSET/icon_32x32@2x.png"
cp assets/icons/perf-mon-256.png "$ICONSET/icon_128x128@2x.png"
cp assets/icons/perf-mon-512.png "$ICONSET/icon_256x256@2x.png"
sips -z 16 16 assets/icons/perf-mon-32.png --out "$ICONSET/icon_16x16.png" >/dev/null
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/perf-mon.icns"

# Ad-hoc signature, so Apple Silicon will run it (it is not notarized).
codesign --force --deep --sign - "$APP"

DMG="$OUT/perf-mon-macos-universal.dmg"
rm -f "$DMG"
STAGE="$(mktemp -d)"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "perf-mon" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
echo "$DMG"
