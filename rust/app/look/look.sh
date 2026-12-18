#!/bin/sh
# Draws every screen in its demo states, without opening the app.
#   look.sh OUT_FOLDER [REFERENCE_FOLDER] [NAME…]
# With pictures of the Swift screens (`swift run T3Bot --snapshot FOLDER`) it also makes a NAME-compared.png
# for each: the Swift screen, the web one, and where they differ. Needs a Mac. T3BOT_DIRECT=1 adds the screens for
# running the bots outside T3 Code.
set -e
here=$(cd "$(dirname "$0")" && pwd)
out=$1; shift
mkdir -p "$out"
[ "$out/Look" -nt "$here/Look.swift" ] || swiftc -O -swift-version 5 "$here/Look.swift" -o "$out/Look"
cargo run -q --manifest-path "$here/../Cargo.toml" ${T3BOT_DIRECT:+--features direct} -- --demos "$out/shots.json"
"$out/Look" "$here/../ui" "$out/shots.json" "$out" "$@"
