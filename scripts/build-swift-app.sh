#!/bin/sh
# Builds build/GucciBot.app from the older Swift app, in place of the Rust one.
# Set SIGN_IDENTITY to sign with a certificate; otherwise the app is
# signed for this Mac only, under a fixed name so macOS remembers the microphone permission
# from one build to the next.
set -eu
cd "$(dirname "$0")/.."
swift build -c release --arch arm64
bin=$(swift build -c release --arch arm64 --show-bin-path)
app=build/GucciBot.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin/GucciBot" "$app/Contents/MacOS/"
cp scripts/Info.plist "$app/Contents/Info.plist"
for bundle in "$bin"/*.bundle; do [ -e "$bundle" ] && cp -R "$bundle" "$app/Contents/Resources/"; done
iconset=$(mktemp -d)/AppIcon.iconset
"$app/Contents/MacOS/GucciBot" --make-icon "$iconset"
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
if [ -n "${SIGN_IDENTITY:-}" ]; then
  codesign --force --sign "$SIGN_IDENTITY" "$app"
else
  codesign --force --sign - --requirements '=designated => identifier "dev.guccibot.app"' "$app"
fi
echo "Built $PWD/$app"
