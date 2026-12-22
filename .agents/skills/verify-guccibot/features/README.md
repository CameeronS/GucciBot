# GucciBot verification map

This directory is the maintained source for verifying the user-facing behavior of GucciBot. Read this index before driving the app, then follow the matching feature file as the recipe.

## Baseline preconditions

- Launch an isolated verification session with `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs launch --run-id "$RUN_ID"` (seeded by default from `rust/app/look/two-bots.json` with two bots: `Potato` and `Chef`).
- Confirm `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0` with matching `gitSha`, live server and Chromium PIDs, and zero UI errors.
- Store all proof artifacts under `build/verify-guccibot/$RUN_ID/<feature>/` so they survive cleanup and stay gitignored.
- Never drive a native GucciBot desktop instance that was not started by this verification run.

## Driving conventions

- Start every recipe from the baseline state unless its preconditions specify launch flags (such as `--runner antigravity` or `--width 400`).
- Prefer `--role` and `--name` handles over CSS selectors; use `--selector` only when a control has no unique accessible name.
- Treat every command as literal and keep quoted names and flags unchanged.
- Verify mutations through both the UI (ARIA snapshot + screenshot) and a second user-facing view or persisted `state.json` + `actions.ndjson`.
- Always run `cleanup --run-id "$RUN_ID"` after a run (including failed runs); never remove `build/verify-guccibot/$RUN_ID/`.

## Proof and skip reporting

- Capture both the user action and the resulting state, not only a final screenshot.
- UI proof includes an ARIA snapshot (`aria --out ...`), a PNG screenshot (`screenshot --out ...`), and backend state/IPC log (`state --out ...`).
- Record which feature ID and entry point were exercised alongside the artifact paths.
- Report any unreachable path with the attempted command and unmet precondition; never report a skipped entry point as verified through another path.
- When running in the Chromium UI stand-in, explicitly note that native-only behaviors (global hotkeys, microphone/TTS, Keychain/Credential Manager, single-instance lock, live CLI runners) were not exercised.

## Feature entry contract

Each feature file starts with an H1 title and one paragraph describing the user-visible behavior, followed by exactly four H2 sections in this order:

1. `Sub-features` lists short IDs with one line for each behavior.
2. `How to get to it (user POV)` lists every user entry point.
3. `Driving it with control-guccibot` starts with `Preconditions:` and uses labeled bullets pairing each user action with an exact command and observable result.
4. `Gotchas` lists traps that can waste or invalidate a verification run.

## Features

- [Chat and bot switching](./chat-and-bots.md) covers sending messages, per-bot conversation isolation, sidebar switching, and narrow-window bot picker switching.
- [Bot rules](./rules.md) covers opening Rules, adding a rule, toggling a rule on/off, copying rules to another bot, and closing Rules.
- [Scheduled rounds](./rounds.md) covers opening Rounds, creating a read-only Round and an unattended task Round with runner consent, separate-thread scheduling, pending Vault prompts, and pausing or running a Round.
- [Settings and runner selection](./settings.md) covers app preferences, bot tabs across narrow and wide viewports, runner selection, and the attached-folder picker.
- [Vault secrets and destinations](./vault.md) covers adding a secret without exposing its value, reviewing and approving a destination URL, revoking a destination, and forgetting a secret.
- [Command approvals and permissions](./approvals.md) covers local-runner command approval cards (`Deny`, `Always allow`, `Allow once`), the 600ms settling guard, and rule creation.
- [Plugins](./plugins.md) covers connecting, managing, reconnecting and disconnecting T3 Code, Notion, Gmail, Outlook and ElevenLabs on one page.
- [Gmail, Outlook and Notion cards](./gmail-and-notion.md) covers plain-text answers from mail and calendar, email drafts and events (settling + scroll-to-read guard) and Notion change approval cards.
- [Floating hands-free call bar](./call-bar.md) covers `bar.html` (`376x62`), mute/unmute, ending hands-free calls, and bar navigation controls.
- [Skills and slash picker](./skills.md) covers Bot Profile → Skills skill toggles and the `/` slash-command picker in the composer.
- [Bots, groups, and teams](./bots-and-teams.md) covers creating new bots, duplicate-name validation, groups/teams, and deletion confirmation.
- [Image attachments](./attachments.md) covers draft thumbnail preview dialogs, image removal, and attachment limits/tips.
- [Homes and devices](./homes.md) covers the first start, joining another computer, the Devices page, switching homes, and what shows while a home can't be reached.
- [Environments and cross-machine sync](./environments.md) covers linking other computers on T3 Code's page, pairing codes, retrying and unlinking them, and assigning a bot's Home environment.
