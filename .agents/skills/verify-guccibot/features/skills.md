# Skills and slash picker

Skills let a user type `/` at the start of a chat message or Round task to pick an enabled skill, and manage a bot's owned and shared private skills under Settings → Bot Profile → Connect apps.

## Sub-features

- `skills-connect-list` expands `Skills for <Bot>` under `Settings → Bot Profile → Connect apps` and shows owned and private skills.
- `skills-toggle` enables or disables a shared private skill for the current bot via its switch control.
- `skills-slash-picker` opens the `Skills` listbox (`id="skills"`) when typing `/` at the start of the `Message` composer and inserts `/<skill> ` when selected.

## How to get to it (user POV)

- Type `/` at the beginning of the `Message` box in chat (or in `Rounds → Add Round → Task or skill → Instructions`) when using a supported runner.
- Open `Settings → Bot Profile → Connect apps` and click `<N> connected` beside `Skills for <Bot>`.

## Driving it with control-guccibot

Preconditions:

- Launch with `--scenario skills` (`Potato` on Claude Code with 1 owned skill `release-check` and 1 private skill `lint-fix`).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Open Connect apps in Bot Profile.** Open Settings, switch to `Bot Profile`, and expand `Skills for Potato`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Settings"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.settings [aria-label="Settings"] label:nth-child(2)'`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '#settings-apps + .row button'`. Both `Only Potato` (`/release-check`) and `Private skills` (`/lint-fix`) appear.
- **Enable a private skill.** Toggle the `/lint-fix` switch on. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role switch --name "/lint-fix"`. The switch becomes checked and the button count increments from `1 connected` to `2 connected`.
- **Use `/` picker in chat.** Close Settings, type `/` in `Message`, and click `/lint-fix` in the `Skills` listbox. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs press --run-id "$RUN_ID" --key "Escape"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --role textbox --name "Message" --value "/"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '#skills button[role="option"]'`. The skill command is inserted into the composer and the listbox closes.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/skills/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/skills/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/skills/state.json"`.

## Gotchas

- The `/` picker only opens when `/` is at the start of the message (`^\s*\/[\w-]*(?=\s|$)`) and no thread contact is selected.
- `Import SKILL.md…` opens a native OS file dialog (`rfd::AsyncFileDialog`), which is not interactive in the Chromium stand-in.
- In the Chromium stand-in, `skill_connections` and `round_skills` are served from local bridge state; live filesystem discovery of `SKILL.md` files is exercised in `cargo test -p guccibot` on macOS/Windows.
