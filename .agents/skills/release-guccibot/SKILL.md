---
name: release-guccibot
description: Release a new version of GucciBot. Raises the version, tags it and pushes, so GitHub builds the Windows installer and the Mac app and publishes them. Use when the user asks to release, ship or publish GucciBot.
disable-model-invocation: true
---

Merging into `main` releases nothing. A release happens only when a version tag such as `v0.3.1` is pushed: then `.github/workflows/build.yml` builds the Windows installer and the Mac app and publishes both on the repo's Releases page. `scripts/release.sh` does the tagging and holds every check, so the job is: dry run, release, watch.

Run it from the repo root with `bash`. On Windows, use Git Bash's `bash` (normally `C:\Program Files\Git\bin\bash.exe`).

## Steps

1. **Dry run.** `bash scripts/release.sh <kind> --dry-run`, where `<kind>` is `patch` (the default: fixes), `minor` (new features), `major`, or an exact version such as `1.0.0`. Use what the user asked for; if they said nothing, use `patch`. It changes nothing and prints the new version and the commits going into it.
   - If it prints `Not released:`, tell the user why in one sentence and what would fix it (for example, uncommitted changes, or this checkout not being on an up-to-date `main`). Pulling `main` you may do yourself. Committing, stashing or discarding someone's changes is the user's call, so ask. Then dry-run again.

2. **Release.** Run the same command without `--dry-run`. It commits `Release vX.Y.Z` on `main`, tags it, pushes both at once, and prints the build's address and the command to watch it.

3. **Watch the build** with `gh run watch <id> --exit-status`, in the background if your tools allow it. It takes about 10 to 20 minutes, mostly waiting for one of GitHub's Mac machines. Don't start other workflow runs meanwhile: they compete for the same machines.

4. **Check the release**: `gh release view vX.Y.Z --json url,assets`. It should have `GucciBot_X.Y.Z_x64-setup.exe`, `GucciBot-mac.zip`, `GucciBot.app.tar.gz` and `latest.json`, the last two for the app's Update button. For a home on Linux it should have `install-home.sh`, `guccibot-server-linux-x86_64` and `guccibot-server-linux-arm64`, each of the two with a `.sha256`.

5. **Report** in a few plain sentences: the version, the release's address, how long the build took, and anything that failed.

## If the build fails

Read the failed step with `gh run view <id> --log-failed`, find the cause, fix it on `main` the usual way (commit, push), and say what broke. The tag still points at the broken commit and has no release yet, so the version can be reused: delete the tag (`git push origin :refs/tags/vX.Y.Z` and `git tag -d vX.Y.Z`), move it to the fixed commit (`git tag vX.Y.Z` on up-to-date `main`) and push it again (`git push origin vX.Y.Z`). Never move a tag that already has a published release; release the next version instead.
