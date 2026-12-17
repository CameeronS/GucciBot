#!/bin/sh
# Records what the Swift code answers into golden.json, for the Rust tests to compare with.
# Rerun it after the Swift logic changes: whatever then fails in Rust is what still has to be carried over.
#   record.sh [file] [cases]    A large number of cases makes a one-off deep check; point T3BOT_GOLDEN at the file.
set -e
here=$(cd "$(dirname "$0")" && pwd)
file=${1:-$here/golden.json}
case $file in /*) ;; *) file=$PWD/$file ;; esac
work=${T3BOT_PARITY_BUILD:-${TMPDIR:-/tmp}/t3bot-parity}
# A small package of its own, so this doesn't have to build the app and its speech models.
mkdir -p "$work/Sources" "$work/Tests/ParityTests"
ln -sfn "$here/../../Sources/T3BotCore" "$work/Sources/T3BotCore"
ln -sfn "$here/Record.swift" "$work/Tests/ParityTests/Record.swift"
cat > "$work/Package.swift" <<'SWIFT'
// swift-tools-version: 6.2
import PackageDescription
let package = Package(
    name: "Parity", platforms: [.macOS(.v15)],
    targets: [.target(name: "T3BotCore"), .testTarget(name: "ParityTests", dependencies: ["T3BotCore"])],
    swiftLanguageModes: [.v5])
SWIFT
T3BOT_GOLDEN=$file T3BOT_GOLDEN_COUNT=${2:-30} swift test --package-path "$work" --quiet
ls -l "$file"
