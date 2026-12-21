# Settings and runner selection

Settings lets a user configure voice, notifications, bot runner (`T3 Code`, `Claude Code`, `Codex`, `Gemini (Antigravity)`), computer permissions, bot profile, and Vault across both compact (`400px`) and wide viewports.

## Sub-features

- `settings-open` opens Settings from the header gear button, sidebar Settings button, or keyboard shortcut (`Ctrl+,` / `Cmd+,`).
- `settings-tabs` switches cleanly between `General`, `Bot Profile`, and `Vault` without tab wrapping or horizontal overflow at `400px`, `640px`, and `1180px`.
- `settings-runner` changes `Run bots with` (for example to `Gemini (Antigravity)`) and updates the permission help text.
- `settings-workspace-folders` shows attached folders under Bot Profile. Workspace-only access uses those folders alongside the bot’s workspace.
- `settings-close` closes Settings with `Close Settings` or `Escape` and restores focus to chat.

## How to get to it (user POV)

- Click `Bot settings` in the chat header to open the current bot’s profile. Select `General` for app settings.
- Click the `Settings` button at the bottom of the left sidebar (wide window).
- Press `Ctrl+,` (Windows/Linux) or `Cmd+,` (macOS).

## Driving it with control-guccibot

Preconditions:

- An isolated session is running with `two-bots.json`.
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Open Settings via header button.** Click `Settings`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Settings"`. The `App settings` heading and `General`, `Bot Profile`, `Vault`, `Rules`, and `Rounds` tabs appear.
- **Select Gemini (Antigravity) runner.** Choose `antigravity` in `Run bots with`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs select --run-id "$RUN_ID" --role combobox --name "Run bots with" --value "antigravity"`. The combobox shows `Gemini (Antigravity)` and the help text notes Antigravity uses its own permissions.
- **Switch tabs at narrow width.** Resize to `400x700` and visit `Bot Profile`, `Vault`, and `General`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs resize --run-id "$RUN_ID" --width 400 --height 700`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.settings [aria-label="Settings"] label:nth-child(2)'`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.settings [aria-label="Settings"] label:nth-child(3)'`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.settings [aria-label="Settings"] label:nth-child(1)'`. Each tab opens its page (`Identity`, `Secrets`, `Voice input`) cleanly.
- **Open the folder picker.** In **Bot Profile → Attached folders**, run `click --run-id "$RUN_ID" --role button --name "Add folder…"`. The Chromium IPC log records `pick_bot_folder`. Selecting a folder requires the native macOS or Windows folder picker.
- **Close Settings with Escape.** Press `Escape`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs press --run-id "$RUN_ID" --key "Escape"`. Settings closes and the chat composer regains focus.
- **Capture proof.** Save ARIA, screenshot, and persisted state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/settings/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/settings/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/settings/state.json"`. `state.json` confirms `runner: "antigravity"` and the `runWith` action.

## Gotchas

- `Settings` also exists as a button in the sidebar at wide widths; both buttons open the same Settings view, and clicking the sidebar button while Settings is open toggles it closed.
- The tab `<input type="radio">` elements are visually styled via their parent `<label>`; clicking the `<label>` is the reliable user path.
- Switching `Run bots with` while a bot is busy is blocked (`switchBlocked: true`) and shows an alert banner instead of changing runners.
