#!/bin/sh
# Builds GucciBot.app in the folder given. Only an app of its own can ask macOS for the microphone. It has the Swift
# app's identifier and signature, so macOS keeps the permission that app had and this one finds its settings.
#
# It's signed with SIGN_IDENTITY, or else with the first Apple certificate on this Mac. The Keychain knows such a build by
# its team, so Always Allow holds for the next one. Without a certificate, or with SIGN_IDENTITY=-, it's signed for this
# Mac only: the microphone permission stays, but the Keychain knows the build by its hash and asks again after each one.
#
# Usage: bundle.sh [--dev] OUT_FOLDER
#   --dev  Build with Cargo's debug profile (no LTO, incremental, fast relink).
set -eu
mode=release
if [ "${1:-}" = "--dev" ]; then
  mode=debug
  shift
fi
to=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
if [ "$mode" = "debug" ]; then
  cargo build -p guccibot
else
  cargo build --release -p guccibot
fi
program=${CARGO_TARGET_DIR:-target}/$mode/guccibot
app="$to/GucciBot.app"
if [ "$mode" = "release" ]; then
  rm -rf "$app"
fi
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$program" "$app/Contents/MacOS/GucciBot"
cp app/Info.plist "$app/Contents/Info.plist"
set_to() { plutil -replace "$1" -string "$2" "$app/Contents/Info.plist"; }
set_to CFBundleIdentifier dev.guccibot.app
set_to CFBundleName GucciBot
set_to CFBundleExecutable GucciBot
set_to CFBundlePackageType APPL
# The version lives in tauri.conf.json, which scripts/release.sh raises.
version=$(sed -n 's/.*"version": *"\([0-9.]*\)".*/\1/p' app/tauri.conf.json)
set_to CFBundleShortVersionString "$version"
set_to CFBundleVersion "$version"
set_to LSMinimumSystemVersion 15.0
set_to CFBundleIconFile AppIcon
cp app/icons/icon.icns "$app/Contents/Resources/AppIcon.icns"
if [ -z "${SIGN_IDENTITY:-}" ]; then
  SIGN_IDENTITY=$(security find-identity -v -p codesigning | awk '/"(Developer ID Application|Apple Development): /{print $2; exit}')
fi
if [ "${SIGN_IDENTITY:--}" != - ]; then
  case "$SIGN_IDENTITY" in
    "Developer ID Application:"*) set -- --options runtime --timestamp ;;
    *) set -- ;;
  esac
  codesign --force "$@" --sign "$SIGN_IDENTITY" "$app"
  # By default codesign ties an Apple Development signature to this one certificate. The team outlives it.
  team=$(codesign -dv "$app" 2>&1 | sed -n 's/^TeamIdentifier=//p')
  if [ -n "$team" ] && [ "$team" != "not set" ]; then
    identifier=$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")
    codesign --force "$@" --sign "$SIGN_IDENTITY" \
      --requirements "=designated => identifier \"$identifier\" and anchor apple generic and certificate leaf[subject.OU] = \"$team\"" \
      "$app"
  else
    echo "Warning: this signature names no Apple team, so the Keychain may ask again after each build." >&2
  fi
else
  echo "Signing for this Mac only, so the Keychain asks again after each build." >&2
  codesign --force --sign - --requirements '=designated => identifier "dev.guccibot.app"' "$app"
fi
echo "Built $app ($mode)"
