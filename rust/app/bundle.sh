#!/bin/sh
# Builds "T3Bot Preview.app" in the folder given. Only an app of its own can ask macOS for the microphone. It's signed
# for this Mac only, under a fixed name so macOS remembers the permission from one build to the next.
set -eu
to=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
cargo build --release -p t3bot
program=${CARGO_TARGET_DIR:-target}/release/t3bot
app="$to/T3Bot Preview.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$program" "$app/Contents/MacOS/t3bot"
cp app/Info.plist "$app/Contents/Info.plist"
set_to() { plutil -replace "$1" -string "$2" "$app/Contents/Info.plist"; }
set_to CFBundleIdentifier dev.t3bot.preview
set_to CFBundleName "T3Bot Preview"
set_to CFBundleExecutable t3bot
set_to CFBundlePackageType APPL
set_to CFBundleShortVersionString 0.1.0
set_to CFBundleVersion 1
set_to LSMinimumSystemVersion 15.0
set_to CFBundleIconFile AppIcon
icons=$(mktemp -d)/AppIcon.iconset
mkdir "$icons"
for size in 16 32 128 256 512; do
  sips -z $size $size app/icons/icon.png --out "$icons/icon_${size}x$size.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/AppIcon.icns"
codesign --force --sign - --requirements '=designated => identifier "dev.t3bot.preview"' "$app"
echo "Built $app"
