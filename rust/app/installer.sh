#!/bin/sh
# Builds the Windows installer, on Windows or, with a target such as x86_64-pc-windows-gnullvm, on a Mac.
# Needs tauri-cli (`cargo tauri`), and makensis on the PATH when not on Windows.
set -eu
cd "$(dirname "$0")"
target=${1:-}
cargo build --release -p t3bot ${target:+--target "$target"}
out=${CARGO_TARGET_DIR:-../target}/${target:+$target/}release
# sherpa-onnx's build puts its DLLs next to the program. They're named here and not in tauri.windows.conf.json, which a
# build reads before they're there.
dll() { printf '"%s/%s": "%s"' "$out" "$1" "$1"; }
resources="$(dll sherpa-onnx-c-api.dll), $(dll onnxruntime.dll)"
# Tauri adds WebView2Loader.dll itself only for targets ending in -gnu; MSVC builds link it in.
case $target in *-gnullvm) resources="$resources, $(dll WebView2Loader.dll)" ;; esac
cargo tauri bundle ${target:+--target "$target"} --config "{\"bundle\": {\"resources\": {$resources}}}"
