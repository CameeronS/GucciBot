#!/usr/bin/env bash
# What the Mac job in .github/workflows/check.yml checks: the tests, then clippy twice. Works on any Mac with Xcode 26
# and Rust; codemagic.yaml runs it too.
#
# Run by a schedule, it stops at once when the newest commit is over a day old, to save the free minutes.
set -euo pipefail
cd "$(dirname "$0")/../rust"

[ "$(uname)" = Darwin ] || { echo "This needs a Mac." >&2; exit 64; }
if [ "${CM_TRIGGER_SOURCE:-}" = schedule ] && [ $(($(date +%s) - $(git log -1 --format=%ct))) -gt 90000 ]; then
  echo "Nothing new since yesterday, so nothing was checked."
  exit
fi

# Like on GitHub, clippy still runs when a test fails, so one run shows everything.
failed=
run() { echo "+ $*"; "$@" || failed="$failed
  $*"; }
run cargo test
run cargo clippy --all-targets -- -D warnings
# The release leaves out the demos, so code can be unused or missing only there.
run cargo clippy --config profile.dev.package.guccibot.debug-assertions=false -- -D warnings
[ -z "$failed" ] || { echo "Failed:$failed" >&2; exit 1; }
echo "All Mac checks passed."
