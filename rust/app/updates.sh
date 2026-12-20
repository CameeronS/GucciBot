#!/bin/sh
# Signs the update files in the folder given and writes the latest.json there that the app checks for a newer
# version. The tag, such as v0.3.1, must match the version in tauri.conf.json, or the installer isn't found.
# Needs tauri-cli (`cargo tauri`) and the TAURI_SIGNING_PRIVATE_KEY the app's public key belongs to.
# UPDATES_BASE points the downloads elsewhere, such as a local server for trying an update.
set -eu
cd "$1"
tag=$2
version=${tag#v}
base=${UPDATES_BASE:-https://github.com/CameeronS/t3bot/releases/download/$tag}
entry() {
  cargo tauri signer sign "$2" >/dev/null
  printf '"%s": { "signature": "%s", "url": "%s/%s" }' "$1" "$(cat "$2.sig")" "$base" "$2"
  rm "$2.sig"
}
windows=$(entry windows-x86_64 "GucciBot_${version}_x64-setup.exe")
mac=$(entry darwin-aarch64 GucciBot.app.tar.gz)
printf '{ "version": "%s", "platforms": { %s, %s } }\n' "$version" "$windows" "$mac" >latest.json
