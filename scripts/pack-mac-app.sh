#!/usr/bin/env bash
# Packs build/GucciBot.app the way a release has it, into the folder given: GucciBot-mac.zip for the first install and
# GucciBot.app.tar.gz for the updater. Unpacks both again to check them, and writes mac-app.json, which says which
# commit and version they are, who signed them and their checksums. The folder only gets files that passed.
#
# With TEAM_ID, it fails unless that Apple team signed the app: the Keychain and the microphone permission go by it.
set -euo pipefail
cd "$(dirname "$0")/.."
stop() { echo "Not packed: $*" >&2; exit 1; }

[ $# = 1 ] || { echo "Usage: $0 OUT_FOLDER" >&2; exit 64; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
app=build/GucciBot.app
[ -d "$app" ] || stop "there's no $app. Run scripts/build-app.sh first."
version=$(sed -n 's/.*"version": *"\([0-9.]*\)".*/\1/p' rust/app/tauri.conf.json)

rm -f "$out/GucciBot-mac.zip" "$out/GucciBot.app.tar.gz" "$out/mac-app.json"
unpacked=$(mktemp -d)
trap 'rm -rf "$unpacked"' EXIT
packed=$unpacked/packed
mkdir "$packed" "$unpacked/zip" "$unpacked/tar"
ditto -c -k --keepParent "$app" "$packed/GucciBot-mac.zip"
tar -czf "$packed/GucciBot.app.tar.gz" -C build GucciBot.app
ditto -x -k "$packed/GucciBot-mac.zip" "$unpacked/zip"
tar -xzf "$packed/GucciBot.app.tar.gz" -C "$unpacked/tar"
for it in "$unpacked/zip/GucciBot.app" "$unpacked/tar/GucciBot.app"; do
  read_plist() { plutil -extract "$1" raw "$it/Contents/Info.plist"; }
  [ "$(read_plist CFBundleIdentifier)" = dev.guccibot.app ] || stop "the identifier is $(read_plist CFBundleIdentifier)."
  [ "$(read_plist CFBundleShortVersionString)" = "$version" ] || stop "the app is $(read_plist CFBundleShortVersionString), not $version."
  [ "$(lipo -archs "$it/Contents/MacOS/GucciBot")" = arm64 ] || stop "the program isn't for Apple silicon alone."
  codesign --verify --strict --deep "$it" || stop "the signature is broken."
  team=$(codesign -dv "$it" 2>&1 | sed -n 's/^TeamIdentifier=//p')
  [ "$team" != "not set" ] || team=
  if [ -n "${TEAM_ID:-}" ]; then
    [ "$team" = "$TEAM_ID" ] || stop "it's signed by ${team:-nobody}, not $TEAM_ID."
    codesign -d -r- "$it" 2>/dev/null | grep -qF 'certificate leaf[subject.OU]' || stop "the signature doesn't go by the team."
  fi
done

sum() { shasum -a 256 "$packed/$1" | cut -d' ' -f1; }
cat >"$packed/mac-app.json" <<JSON
{
  "commit": "$(git rev-parse HEAD)",
  "version": "$version",
  "team": "$team",
  "sha256": {
    "GucciBot-mac.zip": "$(sum GucciBot-mac.zip)",
    "GucciBot.app.tar.gz": "$(sum GucciBot.app.tar.gz)"
  }
}
JSON
mv "$packed"/* "$out/"
cat "$out/mac-app.json"
