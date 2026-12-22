#!/usr/bin/env bash
# Tries mac-from-codemagic.sh on made-up pull requests, with a stand-in for gh. Needs git and jq.
set -euo pipefail
script=$(cd "$(dirname "$0")" && pwd)/mac-from-codemagic.sh
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
mkdir "$dir/bin" "$dir/repo"
cat >"$dir/bin/gh" <<'GH'
#!/usr/bin/env bash
# Answers with the file for the address, through the --jq it was given.
for it in "$@"; do case $it in */jobs*) file=jobs ;; */check-runs) file=checks ;; esac; done
while [ "$1" != --jq ]; do shift; done
jq -c "$2" "$ANSWERS/$file"
GH
chmod +x "$dir/bin/gh"
export PATH="$dir/bin:$PATH" ANSWERS=$dir REPO=o/r RUN_ID=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t

cd "$dir/repo"
git init -q -b main
mkdir scripts
touch codemagic.yaml scripts/check-mac.sh app
save() { git add -A; git commit -qm "$1"; }
save start
git checkout -qb fresh; echo 1 >app; save change
git checkout -qb own-checks; echo true >scripts/check-mac.sh; save weaker
git checkout -q main; git checkout -qb behind; echo 2 >app; save change
git checkout -q main
git checkout -qb moved; echo 3 >other; save more
# As GitHub checks out a pull request: main first, then the branch.
merge() { git checkout -q --detach "$1"; git merge -q --no-ff -m merge "$2"; HEAD_SHA=$(git rev-parse "$2"); export HEAD_SHA; }

never='{"name":"Mac","conclusion":"cancelled","runner_id":0,"steps":[]}'
jobs() { echo "{\"jobs\":[{\"name\":\"Linux\",\"conclusion\":\"$1\"},{\"name\":\"Windows\",\"conclusion\":\"$2\"}${3:+,$3}]}" >"$dir/jobs"; }
check() { # conclusion, time, app, commit, status, name
  echo "{\"name\":\"${6:-Mac checks (Codemagic)}\",\"app\":{\"id\":${3:-34548}},\"head_sha\":\"${4:-$HEAD_SHA}\",\"status\":\"${5:-completed}\",\"conclusion\":$1,\"completed_at\":$2,\"details_url\":\"https://codemagic.io/x\"}"
}
checks() { local IFS=,; echo "{\"check_runs\":[$*]}" >"$dir/checks"; }

failed=0
expect() { # yes or what it says, name
  if said=$("$script" 2>&1); then got=yes; else got=no; fi
  if { [ "$1" = yes ] && [ $got = yes ]; } || { [ "$1" != yes ] && [ $got = no ] && grep -qF -- "$1" <<<"$said"; }; then
    echo "ok: $2"
  else
    echo "FAILED: $2 ($got: $said)"; failed=1
  fi
}
good() { merge main fresh; jobs success success "$never"; checks "$(check '"success"' '"2026-01-01T00:10:00Z"')"; }

good; expect yes "no Mac at GitHub, and a pass on Codemagic"
good; checks "$(check '"success"' '"2026-01-01T00:10:00Z"')" "$(check null null '' '' in_progress)"
expect yes "Codemagic also leaves an unfinished copy of a check behind"

good; checks; expect "hasn't passed" "no run on Codemagic"
good; checks "$(check null null '' '' in_progress)"; expect "hasn't passed" "still running on Codemagic"
good; checks "$(check '"failure"' '"2026-01-01T00:10:00Z"')"; expect "hasn't passed" "failed on Codemagic"
good; checks "$(check '"success"' '"2026-01-01T00:10:00Z"')" "$(check '"failure"' '"2026-01-01T00:20:00Z"')"
expect "hasn't passed" "passed, then failed on Codemagic"
good; checks "$(check '"success"' '"2026-01-01T00:10:00Z"' 15368)"; expect "hasn't passed" "another app uses the name"
good; checks "$(check '"success"' '"2026-01-01T00:10:00Z"' '' "$(git rev-parse main)")"
expect "hasn't passed" "passed for another commit"
good; checks "$(check '"success"' '"2026-01-01T00:10:00Z"' '' '' '' 'Mac app, unsigned (Codemagic)')"
expect "hasn't passed" "only the app was built on Codemagic"

ran='"runner_id":7,"steps":[{"name":"Set up job"}]'
good; jobs success success "{\"name\":\"Mac\",\"conclusion\":\"failure\",$ran}"; expect "did start" "the tests failed on GitHub's Mac"
good; jobs success success "{\"name\":\"Mac\",\"conclusion\":\"cancelled\",$ran}"; expect "did start" "GitHub's Mac was stopped halfway"
good; jobs success success; expect "did start" "there's no Mac job"
good; jobs failure success "$never"; expect "Linux didn't pass" "Linux failed too"
good; jobs success cancelled "$never"; expect "Windows didn't pass" "Windows didn't finish"

good; merge moved behind; checks "$(check '"success"' '"2026-01-01T00:10:00Z"')"; expect "Main has moved on" "the branch lacks something from main"
good; merge main own-checks; checks "$(check '"success"' '"2026-01-01T00:10:00Z"')"
expect "changes what Codemagic runs" "the pull request changes the checks"
good; HEAD_SHA=$(git rev-parse main); expect "isn't the merge" "the checkout is of something else"
exit $failed
