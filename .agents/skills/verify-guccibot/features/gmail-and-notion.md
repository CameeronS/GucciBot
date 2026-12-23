# Gmail, Outlook and Notion cards

Cards in chat let a user read plain-text answers from their mail and calendar, explicitly confirm sending an email or adding an event, and approve or cancel proposed Notion edits. Connecting these services is in [Plugins](./plugins.md).

## Sub-features

- `gmail-answer` displays a plain-text summary of mail read by the bot with an expandable `emails read` disclosure.
- `gmail-draft-send` enforces both the 600ms settling guard and full visibility of recipients, subject, and body before enabling `Send`.
- `gmail-dismiss` discards an unsent draft or closes a lookup card.
- `outlook-answer` names Outlook and lists the emails and events it read, folded away.
- `outlook-event-add` shows title, time, place, guests and notes, and enables `Add` under the same guards as `Send`.
- `notion-approve` shows the proposed Notion preview and records `Approve once` or `Cancel`.

## How to get to it (user POV)

- Ask a bot to check Gmail or Outlook, or to draft an email; answer and draft cards appear above the composer.
- Ask a bot to put something in your Outlook calendar; the `Add this to your calendar?` card appears there.
- Ask a bot to edit a Notion page; the `Notion change` approval card appears above the composer.

## Driving it with control-guccibot

Preconditions:

- Launch with `--scenario mail` for Gmail cards, `--scenario outlook` for an Outlook answer and event, or `--scenario notion` for Notion approval.
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Wait for Gmail card settling.** Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs wait --run-id "$RUN_ID" --ms 700`. Both `Discard` and `Send` become enabled once the envelope and body end are in view.
- **Send the drafted email.** Click `Send`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Send"`. The card heading changes from `Send this email?` to `Email sent` and `sendMail` is recorded.
- **Add an event (in `--scenario outlook`).** Wait 700 ms, then run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Add"`. The heading changes to `Added to your calendar` and one `addEvent` is recorded. With `next --ends fail` before the click it says `This event may have been added` and to look in Outlook first.
- **Approve a Notion change (in `--scenario notion`).** Click `Approve once`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Approve once"`. The `Notion change` card clears and `decideNotion` with `approve: true` is recorded.
- **Choose between Notion pages with the same title (in `--scenario notion-pages`).** Click `Home / 2026`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Home / 2026 · edited 2026-03-01 https://www.notion.so/22222222222242228222222222222222"`. `chooseNotionPage` is recorded, and the `Notion change` card for that page replaces the choice. Nothing is approved until `Approve once`.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/gmail-and-notion/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/gmail-and-notion/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/gmail-and-notion/state.json"`.

## Gotchas

- If a draft body is taller than the mail container, `Send` stays disabled (`Scroll through all of it to send`) until the bottom `.end` marker has been scrolled into view.
- `Add` stays disabled the same way for an event with long notes, and the second click of a double click does nothing. `click` sends a plain click, so `switch.test.mjs` covers that one.
- All text from Gmail and Outlook is rendered as plain text (never Markdown or clickable links) by design.
- In the Chromium UI stand-in, `Send` and `Approve once` update local bridge state and log IPC actions; live Google, Microsoft and Notion calls require a native build.
