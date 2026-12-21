#!/bin/sh
# Fast local dev build of build/GucciBot.app (debug profile, no LTO, incremental, shared Swift cache).
# Pass --open to launch build/GucciBot.app right after building.
set -eu
cd "$(dirname "$0")/.."
open_after=0
if [ "${1:-}" = "--open" ]; then
  open_after=1
fi
export GUCCIBOT_SWIFT_CACHE="${GUCCIBOT_SWIFT_CACHE:-$HOME/.cache/guccibot/swift}"
mkdir -p build
rust/app/bundle.sh --dev build
if [ "$open_after" -eq 1 ]; then
  open build/GucciBot.app
fi
