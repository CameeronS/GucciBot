# Bot rules

Bot rules let a user inspect a bot's Remember, Ask first, and Allow automatically rules, add a new rule, toggle rules on or off, copy rules to another bot, and return to chat.

## Sub-features

- `rules-open` opens the current bot's Rules panel over the conversation and marks the chat inert.
- `rules-add` appends a new rule under `Remember` and updates the header badge count.
- `rules-toggle` switches an existing rule off or on and updates the active count.
- `rules-copy` copies a rule to another bot via the `Copy Rules` dialog and shows a status confirmation.

## How to get to it (user POV)

- Click the `Rules` button in the chat header (accessible name `Rules, <N> on`).
- Close with the `Close Rules` button, `Escape`, or by picking another bot in the sidebar or bot menu.

## Driving it with control-guccibot

Preconditions:

- An isolated session is running with `two-bots.json` (`Potato` selected with 2 rules on and 1 off; `Chef` has 0 rules).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Open Rules.** Click the header `Rules` button. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector 'button.rules-button[aria-controls="rules"]'`. The `Potato’s rules` panel appears and the `New rule` textbox is focused.
- **Add a rule.** Enter a new rule and submit. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --role textbox --name "New rule" --value "Always include test output."` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Add"`. The rule appears under `Remember` and the header button updates to `Rules, 3 on`.
- **Copy rule to Chef.** Open the copy dialog on the new rule, select `Chef`, and confirm. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Copy to other bots: Always include test output."`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector 'dialog ul.to input[type="checkbox"]'`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Copy"`. The status reads `Copied to Chef.` and `state` shows the rule on both `Potato` and `Chef`.
- **Close Rules.** Press `Escape` or click `Close Rules`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Close Rules"`. The chat conversation becomes active again.
- **Capture proof.** Save ARIA, screenshot, and persisted state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/rules/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/rules/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/rules/state.json"`. `state.json` confirms the new rule exists on both `Potato` and `Chef`.

## Gotchas

- The `Rules` button accessible name includes the live count (`Rules, 2 on` → `Rules, 3 on`), so use `--selector 'button.rules-button[aria-controls="rules"]'` if the count varies across seeds.
- The `Copy to other bots` button is hidden when there is only one bot in the roster.
- Switching bots while Rules is open must dismiss Rules and show the newly selected bot's chat.
- At `<= 480px` the header has no `Rules` button. Open it with `--role button --name "Bot settings"`, then `--role radio --name "Rules"`.
