#!/usr/bin/env bash
# Releases GucciBot: sets the new version, commits it on main, tags it and pushes both. GitHub then builds the Windows
# installer, the Mac app and the home for Linux and publishes them as a release (.github/workflows/build.yml).
#
#   scripts/release.sh [patch | minor | major | 1.2.3] [--dry-run]
#
# patch is the default. --dry-run checks everything and says what it would do, and changes nothing.
# Works on a Mac and in Git Bash on Windows. Needs git with push access; gh only to find the build afterwards.
set -euo pipefail

bump=patch dry=
for arg in "$@"; do
  case $arg in
    --dry-run) dry=1 ;;
    patch | minor | major) bump=$arg ;;
    v[0-9]* | [0-9]*) bump=${arg#v} ;;
    *) echo "Usage: $0 [patch | minor | major | 1.2.3] [--dry-run]" >&2; exit 64 ;;
  esac
done

stop() { echo "Not released: $*" >&2; exit 1; }

cd "$(git rev-parse --show-toplevel)"
conf=rust/app/tauri.conf.json

[ "$(git branch --show-current)" = main ] || stop "this checkout is on $(git branch --show-current), not main."
[ -z "$(git status --porcelain)" ] || stop "there are uncommitted changes. Commit or stash them first."
git fetch --quiet --tags origin main
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] ||
  stop "main here isn't the same as on GitHub. Pull, or push your commits, first."

[ "$(grep -c '"version":' "$conf")" = 1 ] || stop "expected exactly one \"version\" in $conf."
current=$(sed -n 's/.*"version": *"\([0-9]*\.[0-9]*\.[0-9]*\)".*/\1/p' "$conf")
[ -n "$current" ] || stop "couldn't read the version in $conf."
IFS=. read -r major minor patch <<<"$current"
case $bump in
  patch) new=$major.$minor.$((patch + 1)) ;;
  minor) new=$major.$((minor + 1)).0 ;;
  major) new=$((major + 1)).0.0 ;;
  *) new=$bump ;;
esac
[[ $new =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || stop "$new isn't a version like 1.2.3."
newest=$(printf '%s\n%s\n' "$current" "$new" | sort -t. -k1,1n -k2,2n -k3,3n | tail -1)
[ "$new" != "$current" ] && [ "$newest" = "$new" ] || stop "$new isn't newer than the current $current."

tag=v$new
git rev-parse -q --verify "refs/tags/$tag" >/dev/null && stop "the tag $tag already exists here."
[ -z "$(git ls-remote --tags origin "refs/tags/$tag")" ] || stop "the tag $tag already exists on GitHub."

last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)
changes=$(git log --oneline --no-merges ${last:+"$last"..HEAD})
[ -n "$changes" ] || stop "nothing changed since $last."

echo "Version: $current -> $new"
echo "Changes since ${last:-the start}:"
echo "$changes" | sed 's/^/  /'
if [ -n "$dry" ]; then
  echo "Dry run: would commit \"Release $tag\" on main, tag it $tag and push both."
  exit 0
fi

sed -i.bak "s/\"version\": *\"$current\"/\"version\": \"$new\"/" "$conf"
rm -f "$conf.bak"
git add "$conf"
git commit --quiet -m "Release $tag"
git tag "$tag"
# Both or neither, so GitHub never has the tag without the commit it points at.
if ! git push --quiet --atomic origin main "$tag"; then
  git tag -d "$tag" >/dev/null
  git reset --quiet --hard HEAD~1
  stop "the push failed, so the version commit and the tag were taken back."
fi
echo "Pushed $tag."

if command -v gh >/dev/null; then
  for _ in $(seq 1 12); do
    run=$(gh run list --workflow build.yml --branch "$tag" --limit 1 --json databaseId,url \
      -q '.[] | "\(.databaseId) \(.url)"' 2>/dev/null) || break
    [ -n "$run" ] && break
    sleep 5
  done
  if [ -n "$run" ]; then
    echo "Build: ${run#* }"
    echo "Watch it with: gh run watch ${run%% *} --exit-status"
    exit 0
  fi
fi
echo "Find the build under Actions on GitHub."
