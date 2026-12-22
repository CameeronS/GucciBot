#!/usr/bin/env bash
# Decides whether a real Codemagic pass can stand in for this pull request's Mac job. For check.yml's "Checks passed",
# when GitHub had no Mac. It only reads. It says yes only when all of this is true:
#
# - GitHub never gave the Mac job a machine. A Mac that did start, and failed, always counts.
# - Linux and Windows passed.
# - Codemagic's own GitHub app says "Mac checks (Codemagic)" passed on exactly the pull request's last commit.
# - That commit has all of main, so what Codemagic tested is what would be merged.
# - The pull request doesn't change what Codemagic runs.
#
# Needs a checkout of the merge with its two parents, and GH_TOKEN, REPO, RUN_ID and HEAD_SHA.
set -euo pipefail

CODEMAGIC_APP=34548
CHECK='Mac checks (Codemagic)'

stop() { echo "::error title=No Mac check::$*"; exit 1; }

jobs=$(gh api --paginate "repos/$REPO/actions/runs/$RUN_ID/jobs?filter=latest&per_page=100" --jq '.jobs[]' | jq -s .)
passed() { jq -e --arg name "$1" '[.[] | select(.name == $name)] | length == 1 and .[0].conclusion == "success"' <<<"$jobs" >/dev/null; }
passed Linux || stop "Linux didn't pass. That has to be fixed first."
passed Windows || stop "Windows didn't pass. That has to be fixed first."
# A job that got a machine has its ID and at least one step.
jq -e '[.[] | select(.name == "Mac")] | length == 1 and
  (.[0] | .conclusion == "cancelled" and (.runner_id // 0) == 0 and (.steps | length) == 0)' <<<"$jobs" >/dev/null ||
  stop "The Mac job did start on GitHub, so its own result counts."

[ "$(git rev-parse HEAD^2)" = "$HEAD_SHA" ] || stop "This checkout isn't the merge of $HEAD_SHA."
git diff --quiet HEAD^1 HEAD -- codemagic.yaml scripts/check-mac.sh ||
  stop "This pull request changes what Codemagic runs, so it can't vouch for itself. It needs one of GitHub's Macs."
[ "$(git rev-parse 'HEAD^{tree}')" = "$(git rev-parse 'HEAD^2^{tree}')" ] ||
  stop "Main has moved on. Merge main into this branch, push, and run the Mac checks on Codemagic for that commit."

found=$(gh api --paginate --method GET "repos/$REPO/commits/$HEAD_SHA/check-runs" \
  -f check_name="$CHECK" -F app_id=$CODEMAGIC_APP -f filter=all -F per_page=100 --jq '.check_runs[]' | jq -s \
  --arg name "$CHECK" --arg sha "$HEAD_SHA" --argjson app $CODEMAGIC_APP '
  [.[] | select(.name == $name and .app.id == $app and .head_sha == $sha and .status == "completed")] | max_by(.completed_at)')
if ! jq -e '.conclusion == "success"' <<<"$found" >/dev/null; then
  stop "GitHub had no Mac, and Codemagic hasn't passed on $HEAD_SHA. Start \"$CHECK\" there for this branch. Once it passes, re-run only the \"Checks passed\" job."
fi
echo "GitHub had no Mac. Codemagic passed on exactly this commit: $(jq -r .details_url <<<"$found")"
