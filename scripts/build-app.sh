#!/bin/sh
# Builds build/GucciBot.app from the Rust app in rust/.
# scripts/build-swift-app.sh builds the Swift app there instead.
set -eu
cd "$(dirname "$0")/.."
mkdir -p build
rust/app/bundle.sh build
