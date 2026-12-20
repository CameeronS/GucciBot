#!/bin/sh
# Builds GucciBot.app in the folder given. Only an app of its own can ask macOS for the microphone. It has the Swift
# app's identifier and signature, so macOS keeps the permission that app had and this one finds its settings. Set
# SIGN_IDENTITY to sign with a certificate; otherwise it's signed for this Mac only, under a fixed name so macOS
# remembers the permission from one build to the next.
set -eu
to=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
cargo build --release -p guccibot
program=${CARGO_TARGET_DIR:-target}/release/guccibot
app="$to/GucciBot.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$program" "$app/Contents/MacOS/GucciBot"
cp app/Info.plist "$app/Contents/Info.plist"
set_to() { plutil -replace "$1" -string "$2" "$app/Contents/Info.plist"; }
set_to CFBundleIdentifier dev.t3bot.app
set_to CFBundleName GucciBot
set_to CFBundleExecutable GucciBot
set_to CFBundlePackageType APPL
# The version lives in tauri.conf.json, which scripts/release.sh raises.
version=$(sed -n 's/.*"version": *"\([0-9.]*\)".*/\1/p' app/tauri.conf.json)
set_to CFBundleShortVersionString "$version"
set_to CFBundleVersion "$version"
set_to LSMinimumSystemVersion 15.0
set_to CFBundleIconFile AppIcon
icons=$(mktemp -d)/AppIcon.iconset
mkdir "$icons"
for size in 16 32 128 256 512; do
  sips -z $size $size app/icons/icon.png --out "$icons/icon_${size}x$size.png" >/dev/null
done
# Twice as sharp for Retina screens, as far as the 512-pixel icon goes.
for size in 16 32 128 256; do
  sips -z $((size * 2)) $((size * 2)) app/icons/icon.png --out "$icons/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/AppIcon.icns"
if [ -n "${SIGN_IDENTITY:-}" ]; then
  codesign --force --sign "$SIGN_IDENTITY" "$app"
else
  codesign --force --sign - --requirements '=designated => identifier "dev.t3bot.app"' "$app"
fi
echo "Built $app"
