# Scheduled rounds

Scheduled rounds let a user create recurring read-only checks or unattended tasks/skills for a bot, pause or resume a round, and trigger a manual run from the Rounds panel.

## Sub-features

- `rounds-open` opens the current bot's Rounds panel over chat.
- `rounds-add-readonly` creates a read-only check round with a name, source, and cadence.
- `rounds-add-task-consent` requires explicit local-runner consent before enabling `Add Round` for an unattended task.
- `rounds-pause-and-run` pauses/resumes a round or triggers `Run Now` and records its last run result.

## How to get to it (user POV)

- Click the `Rounds` button in the chat header (accessible name `Rounds, <N> on`).
- Inside Rounds, click `Add Round` to open the editor dialog.
- Close Rounds with `Close Rounds`, `Escape`, or by picking another bot.

## Driving it with control-guccibot

Preconditions:

- An isolated session is running with `two-bots.json` (`Potato` selected, 0 rounds).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Open Rounds.** Click the header `Rounds` button. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector 'button.rules-button[aria-controls="rounds"]'`. The `Potato’s rounds` panel opens showing `No rounds yet` and `Add Round`.
- **Open Add Round dialog.** Click `Add Round`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Add Round"`. The `Add Round` dialog opens with `Read-only check` selected.
- **Create a read-only round.** Enter a name and submit. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --selector '.round-editor input[placeholder="Morning check"]' --value "Morning PR check"` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.round-editor button.default'`. The dialog closes and a round card titled `Morning PR check` appears with `Every hour` and `Run Now`.
- **Run now and pause.** Trigger `Run Now`, then pause the round. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Run Now"` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Pause Morning PR check"`. The card shows `Last run` and status `Paused`.
- **Verify task consent with local runner.** Launch or switch runner to `antigravity`, open `Add Round`, switch to `Task or skill`, and verify the consent checkbox text names `Allow unattended runs with local Antigravity`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Add Round"` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.round-editor [aria-label="Round type"] label:last-child'`. Without a local runner selected, the dialog prompts the user to choose Claude Code, Codex, or Gemini (Antigravity) in Settings.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/rounds/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/rounds/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/rounds/state.json"`. `state.json` records `saveRound`, `runRound`, and `switchRound`.

## Gotchas

- Task or skill rounds require `Run bots with` to be set to `claude`, `codex`, or `antigravity`; with the default `t3Code` runner, the `Add Round` submit button remains disabled for tasks and shows a `Settings` button instead of a consent checkbox.
- Changing any field in the `Add Round` task form resets the consent checkbox; consent must be checked last.
- In the Chromium UI stand-in, `Run Now` records a synthetic completion; real scheduled execution and timer wakeups are only exercised in `cargo test -p guccibot-core` and the native app.
