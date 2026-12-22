# Chat and bot switching

Chat and bot switching let a user write and send messages to the active bot, switch to another bot from the sidebar or narrow-window picker, and return to confirm each bot keeps its own conversation history.

## Sub-features

- `chat-send` sends a typed message and displays both the user message and bot reply in the transcript.
- `chat-switch-sidebar` switches to another bot from the wide-window sidebar and shows that bot's chat.
- `chat-switch-picker` switches to another bot from the header bot picker in a narrow window (`<= 581px`).
- `chat-persistence` preserves the first bot's new messages after switching away and returning.
- `chat-working` shows a bot at work in its chat with the same words as its sidebar row, also when the chat didn't start the turn.
- `chat-history` starts a fresh chat, confirms a selected deletion and switches automatic rotation on or off for one bot.

## How to get to it (user POV)

- Open **Chat History** beside **Rules** in the header.
- Type into the `Message` box at the bottom of the main window and press `Enter` or click `Send Message`.
- Click a bot row in the left sidebar (wide window).
- Click the bot name picker button in the top header and pick another bot (narrow or wide window).

## Driving it with control-guccibot

Preconditions:

- An isolated session is running at default `900x700` width with `two-bots.json` (`Potato` selected, `Chef` in the sidebar).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Type a message.** Focus and fill the composer. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --role textbox --name "Message" --value "Summarize open PRs"`. The `Send Message` button becomes enabled.
- **Send the message.** Click `Send Message`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Send Message"`. The composer clears and both `Summarize open PRs` and Potato's reply appear in the transcript.
- **Switch to Chef via sidebar.** Click `Chef` in the sidebar. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector 'nav button.bot:not([aria-current])'`. The active bot changes to `Chef` and Potato's messages are no longer shown.
- **Switch back to Potato via narrow picker.** Resize to `480x700`, open the header picker, and choose `Potato`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs resize --run-id "$RUN_ID" --width 480 --height 700`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector "button.picker"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.bot-menu button:not([aria-current]):not(.new)'`. Potato's chat returns with `Summarize open PRs` still present.
- **Capture proof.** Save ARIA, screenshot, and persisted state/IPC log. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/chat-and-bots/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/chat-and-bots/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/chat-and-bots/state.json"`. The artifacts show `Potato`, `Summarize open PRs`, and recorded `submit` and `switchTo` actions.

- **See a bot work on another bot's message.** Launch a second session with `--scenario background-turn`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector ".tool-activity button"`. Potato's sidebar row, the header and the row under its last message all say `Running a command`, the face in that row moves, and the steps open to one that succeeded and one that runs. Click `Chef` in the sidebar. Chef's chat has no working row. Click `Potato` and the row is there again.

- **Manage disposable history.** In a fresh Chromium fixture, set `H=.agents/skills/verify-guccibot/scripts/control-guccibot.mjs`.
  Run `"$H" click --run-id "$RUN_ID" --role button --name "Chat History"`, then
  `"$H" click --run-id "$RUN_ID" --role switch --name "Agent Starts New Chats"` and
  `"$H" click --run-id "$RUN_ID" --role button --name "New Chat"`. Send a new message.
  Reopen Chat History and run `"$H" click --run-id "$RUN_ID" --role button --name "Delete History"`.
  Run `"$H" select --run-id "$RUN_ID" --role combobox --name Chat --value "What’s running right now?"`.
  Check the selected title and bot. Repeat the Delete History click to confirm. The new message stays.
  Switch to Chef and back. In the state output, only Potato has automatic rotation enabled and its archive is empty.

## Gotchas

- The `background-turn` seed never ends. `rust/home/src/bot/tests/teams.rs` covers how the row clears when a turn ends or fails, and `tests/direct.rs` when it's stopped.
- Use disposable fixtures only for deletion. The Chromium bridge models selection and counts. Rust tests verify storage, retrieval and automatic rotation.

- The sidebar hides automatically at viewports `<= 581px`; use `button.picker` in compact widths instead of `nav button.bot`.
- Pressing `Shift+Enter` inserts a newline rather than submitting; use `Enter` or the `Send Message` button.
- In the Chromium UI stand-in, bot replies are synthetic acknowledgements from the local IPC bridge; live T3 Code, Claude Code, Codex, or Antigravity model replies require a native run or `cargo test -p guccibot-core`.
