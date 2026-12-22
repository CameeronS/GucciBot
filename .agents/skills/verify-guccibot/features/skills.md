# Skills and slash picker

Skills let a user type `/` anywhere a word starts in a chat message, or at the start of a Round task, to pick an enabled skill, and manage a bot's owned and shared private skills under Bot settings → Bot Profile → Skills.

## Sub-features

- `skills-connect-list` expands `Skills for <Bot>` under `Bot settings → Bot Profile → Skills` and shows owned and private skills.
- `skills-toggle` enables or disables bot-owned and shared private skills for the current bot.
- `skills-slash-picker` opens the `Skills` listbox (`id="skills"`) when typing `/` at the start of a word in the `Message` composer and puts `/<skill> ` there when selected.
- `skills-chips` draws every enabled skill named in the draft as a chip with its own `Remove /<skill>` button. The bot gets the instructions of each.

## How to get to it (user POV)

- Type `/` at the beginning of the `Message` box in chat, or after a space or line break in it (or at the beginning in `Rounds → Add Round → Task or skill → Instructions`) when using a supported runner.
- Open `Bot settings → Bot Profile → Skills` and click `<N> connected` beside `Skills for <Bot>`.

## Driving it with control-guccibot

Preconditions:

- Launch with `--scenario skills` (`Potato` on Claude Code with 1 owned skill `release-check` and 1 private skill `lint-fix`).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Open Skills in Bot Profile.** Run `click --run-id "$RUN_ID" --role button --name "Bot settings"`, then `click --run-id "$RUN_ID" --selector '#settings-apps + .row button'`. Both `Only Potato` (`/release-check`) and `Private skills` (`/lint-fix`) appear.
- **Turn off a bot-owned skill.** Run `click --run-id "$RUN_ID" --role switch --name "/release-check"`. Check that the count drops to zero, the skill stays under Local, and Enabled is empty. Close the panel and verify that chat and Round pickers show no enabled skills. Reopen Skills and toggle it back on.
- **Enable a private skill.** Toggle the `/lint-fix` switch on. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role switch --name "/lint-fix"`. The switch becomes checked and the button count increments from `1 connected` to `2 connected`.
- **Use `/` picker in chat.** Close Skills and Settings, type `/` in `Message`, and click `/lint-fix` in the `Skills` listbox. Run `click --run-id "$RUN_ID" --role button --name "Close Skills"`, `press --run-id "$RUN_ID" --key "Escape"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --role textbox --name "Message" --value "/"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role option --name "/lint-fix"`. The skill command is inserted into the composer and the listbox closes.
- **Use `/` picker inside a sentence.** Run `fill --run-id "$RUN_ID" --role textbox --name "Message" --value "Its task is to run /"`, then `click --run-id "$RUN_ID" --role option --name "/release-check"`. The message reads `Its task is to run /release-check ` with a `Remove /release-check` button in it. Press Enter. The user line in `state.json` has the same text.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/skills/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/skills/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/skills/state.json"`.

## Gotchas

- The `/` picker only opens when `/` starts a word and no thread contact is selected. Paths, links and dates such as `/usr/bin`, `https://x.com/y` and `1/2` don't open it. In a Round it only opens at the start of the task.
- Past the start of the message, only typing `/` (or Undo, a click or an arrow key next to one) opens the picker. Pasted text and typing on after Escape don't, and it hides when no skill matches.
- Only a skill at the start of the message is run right away. The bot uses one named further on the way the message asks.
- `Import SKILL.md…` opens a native OS file dialog (`rfd::AsyncFileDialog`), which is not interactive in the Chromium stand-in.
- In the Chromium stand-in, `skill_connections` and `round_skills` are served from local bridge state; live filesystem discovery of `SKILL.md` files is exercised in `cargo test -p guccibot` on macOS/Windows.
