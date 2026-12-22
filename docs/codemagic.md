# Mac checks on Codemagic

GitHub often has no Mac free: a job waits up to an hour or is dropped after 15 minutes. [Codemagic](https://codemagic.io)
gives a personal account 250 free minutes a month on a Mac mini M2, so it can run the same checks. `codemagic.yaml` has two
workflows:

| Workflow | What it does | Runs |
|---|---|---|
| Mac checks | `scripts/check-mac.sh`: the tests and both clippy runs of GitHub's Mac job | by hand or on a schedule |
| Mac app, unsigned | builds `GucciBot.app` and packs it with `scripts/pack-mac-app.sh`, for trying | by hand |

GitHub still runs its own checks, "Checks passed" is still what `main` requires, and GitHub still builds and publishes
releases.

## When a pull request is stuck without a Mac

Only pull requests that touch Mac code need a Mac. When GitHub drops that job without ever starting it, a pass on Codemagic
counts instead:

1. Merge `main` into the branch and push, so the commit is what would be merged.
2. On Codemagic, start **Mac checks (Codemagic)** for that branch. It takes about 9 of the free minutes.
3. "Checks passed" accepts it by itself if Codemagic is done before GitHub gives up on its Mac, after about 15 minutes.
   Otherwise open the run on GitHub and re-run only the **Checks passed** job.

`.github/mac-from-codemagic.sh` decides, and says why when it refuses. A Mac that did start on GitHub always counts, so this
can't hide a failing test. A new commit needs a new run. A pull request that changes `codemagic.yaml` or
`scripts/check-mac.sh` can't use this.

## Connect it, once

Only the owner of the repository can do this.

1. Sign up at [codemagic.io](https://codemagic.io/signup) with GitHub. Stay on the **personal account**: a team has no free
   minutes. **Don't enable billing.**
2. **Add application**, choose GitHub, then **Install GitHub App** for **only** `CameeronS/GucciBot`.
3. Pick the repository and finish. Codemagic finds `codemagic.yaml` by itself.
4. **Start new build**, choose the branch and **Mac checks (Codemagic)**.

The first pass was on e796070, in 8 min 41 s.

## Stay within the free minutes

- Nothing starts by itself. After a few runs show what one costs, a schedule under **Scheduled builds** can run
  `main` once a day. Schedule only `main`: with nothing new for a day, a scheduled run passes at once without testing.
  Starting the machine may still count. At 9 minutes a run, 250 minutes is about 27 runs, so leave room for the ones by
  hand.
- Don't add `triggering` for every push: `main` can get 20 or more merges a day.
- Don't add it for pull requests either before Codemagic has confirmed what a fork's pull request may do. Its
  documentation doesn't say.
- `max_build_duration` stops a build that hangs.

## Not done: releases

A release could use a Mac app from Codemagic, but doesn't yet. What it has to keep:

- **One publisher.** The `release` job in `build.yml` makes the release once, with every file in it. Codemagic must never
  write to GitHub Releases: two writers could publish a `latest.json` without one of the platforms.
- **The same names**, `GucciBot-mac.zip` and `GucciBot.app.tar.gz`. `rust/app/updates.sh` signs the second one and writes
  `latest.json`, with download addresses under the repository's old name, `CameeronS/t3bot`, as now. Installed apps look for
  `latest.json` at the old or the new address, and GitHub forwards the old one.
- **The same signatures.** The app needs the same Apple team, or every Mac asks for each saved secret again. The updater's key,
  `TAURI_SIGNING_PRIVATE_KEY`, stays on GitHub alone.

So Codemagic would only build, sign with Apple's certificate and pack. `pack-mac-app.sh` already checks the result, with
`TEAM_ID` also the Apple team, and writes the commit, version and checksums to `mac-app.json`. The `mac` job in `build.yml`
would then start that build for its own commit, wait for that build's ID, compare `mac-app.json` with the commit, the tag
and the files, and hand them to `release` as the `GucciBot-mac` artifact. `release` stays as it is, and without
a matching app nothing is published.

Before that, the owner has to decide or do three things:

1. Whether Apple's signing certificate may be kept at Codemagic too, as secret variables.
2. Make a Codemagic API token and save it as a secret on GitHub.
3. Whether the minutes are enough: a release build took 8 to 14 minutes on GitHub's Macs.
