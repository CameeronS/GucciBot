# Scheduled rounds

Scheduled rounds let a user create recurring read-only checks or unattended tasks and skills for a bot, choose where a task runs, pause or resume a Round, and trigger a manual run from the Rounds panel.

## Sub-features

- `rounds-open` opens the current bot's Rounds panel over chat.
- `rounds-add-readonly` creates a read-only check round with a name, source, and cadence.
- `rounds-add-task-consent` schedules a task with the local runner chosen under **Run with**.
- `rounds-separate-thread` schedules a task in a separate thread and preserves the choice when editing.
- `rounds-secret-prompt` opens the chat Vault prompt from a running Round that needs a secret.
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
- **Open Add Round dialog.** Click `Add Round`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Add Round"`. The `Add Round` dialog opens with `Task or skill` selected.
- **Create a read-only round.** Choose **Read-only check** with `click --run-id "$RUN_ID" --selector '[aria-label="Round type"] label:nth-child(2)'`. Keep the default **Recent activity** check, enter a name, and submit. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --role textbox --name "Name" --value "Morning PR check"` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.round-editor button.default'`. The dialog closes and a round card titled `Morning PR check` appears with `Daily at 9:00 AM` and `Run Now`.
- **Run now and pause.** Trigger `Run Now`, then pause the round. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Run Now"` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role switch --name "Active, Morning PR check"`. The card shows `Last run` and status `Paused`.
- **Schedule a task in a separate thread.** In a session with `--runner antigravity`, open **Add Round** and keep **Task or skill** selected. Fill the **Name** and **Instructions** textboxes, then run `click --run-id "$RUN_ID" --role switch --name "Run in a separate thread"` and click **Schedule Round**. The resulting card says `Antigravity · Separate thread`. The `saveRound` action contains `consent: "Antigravity"` and `runIn: "thread"`. Reopen the editor and confirm the switch stays on. Turn it off and click **Save Changes** to verify the card updates and the saved value becomes `"chat"`.
- **Find a pending Vault prompt.** For a running Round seeded with a pending secret, launch with `--seed "$PROMPT_SEED" --runner claude --open rounds` and click **Enter secret** with `click --run-id "$RUN_ID" --role button --name "Enter secret"`. The panel closes and chat displays the bot’s named password field. The seeded Chromium session can verify this navigation and the outgoing IPC action. Saving to the OS Vault and resuming the Round require the native app and an active local runner.

  Create the pending-prompt fixture from the repository root and remove the temporary seed after launch.

  ```sh
  PROMPT_SEED=$(mktemp)
  jq '.current as $bot
    | .secret = {bot:$bot, name:"VERIFY_SAMPLE", why:"A synthetic Round requests a test secret."}
    | .runningRounds = ["verify-round"]
    | (.bots[] | select(.id == $bot)).rounds = [{
        id:"verify-round", name:"Daily summary", source:{task:"Summarize the synthetic transcript"},
        minutes:60, paused:false, runIn:"thread", runner:"Claude Code", next:1766300000000
      }]' rust/app/look/two-bots.json > "$PROMPT_SEED"
  ```

- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/rounds/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/rounds/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/rounds/state.json"`. `state.json` records `saveRound`, `runRound`, and `switchRound`.

## Gotchas

- A task round keeps the runner chosen under **Run with** and runs there whatever `Run bots with` says. New rounds start with the runner in use. With the default `t3Code` runner, `Schedule Round` stays disabled until you choose one.
- Task Rounds use the bot’s model, reasoning, permissions, Vault, and attached folders. Manage those in Settings and Rules.
- In the Chromium UI stand-in, `Run Now` records a synthetic completion; real scheduled execution, separate-thread activity, and timer wakeups require the native app and the appropriate runner.
- At `<= 480px` the header has no `Rounds` button. Open it with `--role button --name "Bot settings"`, then `--role radio --name "Rounds"`.
