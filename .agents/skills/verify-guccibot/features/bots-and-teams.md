# Bots, groups, and teams

Bots, groups, and teams let a user create a new bot (custom or from a template), prevent duplicate bot names, organize bots into groups or teams, and delete bots with confirmation.

## Sub-features

- `bot-create-open` opens the `New Bot` form from the sidebar button, bot menu, or `Ctrl+Shift+N` / `Cmd+Shift+N`.
- `bot-create-duplicate` blocks creation with an alert (`You already have a bot with that name.`) if the name collides with an existing bot.
- `bot-create-submit` creates a new bot with name, optional role/voice, and appearance, then switches to its chat.
- `group-create` creates a new bot group from the sidebar `New Group` button.

## How to get to it (user POV)

- Click `New Bot` in the left sidebar (or in the header bot menu, or press `Ctrl+Shift+N` / `Cmd+Shift+N`).
- Click `New Group` in the sidebar header to create a group.
- Right-click a bot or group row in the sidebar to rename, tag, convert between Group/Team, or delete.

## Driving it with control-guccibot

Preconditions:

- An isolated session is running at `900x700` with `two-bots.json` (`Potato` and `Chef`).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Open New Bot form.** Click `New Bot`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "New Bot"`. The `New Bot` form appears with `Name` focused and `Create Bot` disabled.
- **Verify duplicate-name validation.** Type `Potato` into `Name`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --role textbox --name "Name" --value "Potato"`. Alert text `You already have a bot with that name.` appears and `Create Bot` stays disabled.
- **Create a new bot.** Enter `Scout`, expand `Role & voice` (only there when the form is narrower than 680px; skip its click at 1040x720), add a job, and submit. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --role textbox --name "Name" --value "Scout"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Role & voice"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --selector 'form.setup textarea' --value "Review pull requests"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Create Bot"`. `Scout` appears in the sidebar and becomes the active bot.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/bots-and-teams/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/bots-and-teams/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/bots-and-teams/state.json"`. `state.json` confirms `currentBot: "Scout"` and the `make` action.

## Gotchas

- Bot names are normalized case- and accent-insensitively (`plain(tidy(name))`), so `potato` collides with `Potato`.
- Pressing `Escape` while `New Bot` is open cancels creation and returns to the active bot's chat.
- Deleting the last remaining bot is disallowed by the backend; always keep at least one bot in the roster.
