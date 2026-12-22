# Settings and runner selection

App settings covers voice, notifications, runners, and computer permissions, and has a way to [Plugins](./plugins.md). Each bot has a separate panel for its profile, Vault, Rules, and Rounds.

## Sub-features

- `settings-open` opens Settings from the header gear button, sidebar Settings button, or keyboard shortcut (`Ctrl+,` / `Cmd+,`).
- `settings-tabs` checks that Bot Profile, Vault, Rules, and Rounds fit the bot panel and stay separate from app settings at compact and wide widths.
- `settings-runner` changes `Run bots with` (for example to `Gemini (Antigravity)`) and updates the permission help text.
- `settings-plugins` opens Plugins from the `Plugins` section, and ElevenLabs from its row under `Speech`.
- `settings-workspace-folders` shows attached folders under Bot Profile. Workspace-only access uses those folders alongside the bot’s workspace.
- `settings-close` closes Settings with `Close Settings` or `Escape` and restores focus to chat.

## How to get to it (user POV)

- Click `Bot settings` in the chat header to open the current bot’s profile.
- Click the `Settings` button at the bottom of the left sidebar (wide window).
- Press `Ctrl+,` (Windows/Linux) or `Cmd+,` (macOS).

## Driving it with control-guccibot

Preconditions:

- An isolated session is running with `two-bots.json`.
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Open app settings.** Run `click --run-id "$RUN_ID" --role button --name "Settings"`. Check for the `App settings` heading and the absence of bot tabs.
- **Select Gemini (Antigravity) runner.** Choose `antigravity` in `Run bots with`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs select --run-id "$RUN_ID" --role combobox --name "Run bots with" --value "antigravity"`. The combobox shows `Gemini (Antigravity)` and the help text notes Antigravity uses its own permissions.
- **Go to Plugins.** Run `click --run-id "$RUN_ID" --role button --name "Open Plugins"`. The Plugins page takes the place of App settings. Go back with `--role button --name "Settings"`.
- **Switch bot tabs at narrow width.** Close app settings with Escape and run `resize --run-id "$RUN_ID" --width 400 --height 700`. Open `--role button --name "Bot settings"` and check the profile. Select `--role radio --name "Vault"` and verify that Secrets opens.
- **Open the folder picker.** In **Bot Profile → Attached folders**, run `click --run-id "$RUN_ID" --role button --name "Add folder…"`. The Chromium IPC log records `pick_bot_folder`. Selecting a folder requires the native macOS or Windows folder picker.
- **Close Settings with Escape.** Press `Escape`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs press --run-id "$RUN_ID" --key "Escape"`. Settings closes and the chat composer regains focus.
- **Capture proof.** Save ARIA, screenshot, and persisted state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/settings/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/settings/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/settings/state.json"`. `state.json` confirms `runner: "antigravity"` and the `runWith` action.

## Gotchas

- The sidebar Settings button toggles the app page. The header gear opens the same page when the sidebar is hidden.
- The tab `<input type="radio">` elements are visually styled via their parent `<label>`; clicking the `<label>` is the reliable user path.
- Switching `Run bots with` while a bot is busy is blocked (`switchBlocked: true`) and shows an alert banner instead of changing runners.
