# Gmail and Notion cards

Gmail and Notion cards let a user inspect plain-text email lookups, explicitly confirm sending an email draft, and approve or cancel proposed Notion edits right inside chat.

## Sub-features

- `gmail-answer` displays a plain-text summary of mail read by the bot with an expandable `emails read` disclosure.
- `gmail-draft-send` enforces both the 600ms settling guard and full visibility of recipients, subject, and body before enabling `Send`.
- `gmail-dismiss` discards an unsent draft or closes a lookup card.
- `notion-approve` shows the proposed Notion preview and records `Approve once` or `Cancel`.

## How to get to it (user POV)

- Ask a bot to check Gmail or draft an email; answer and draft cards appear above the composer.
- Ask a bot to edit a Notion page; the `Notion change` approval card appears above the composer.

## Driving it with control-guccibot

Preconditions:

- Launch with `--scenario mail` for Gmail cards, or `--scenario notion` for Notion approval.
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Wait for Gmail card settling.** Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs wait --run-id "$RUN_ID" --ms 700`. Both `Discard` and `Send` become enabled once the envelope and body end are in view.
- **Send the drafted email.** Click `Send`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Send"`. The card heading changes from `Send this email?` to `Email sent` and `sendMail` is recorded.
- **Approve a Notion change (in `--scenario notion`).** Click `Approve once`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Approve once"`. The `Notion change` card clears and `decideNotion` with `approve: true` is recorded.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/gmail-and-notion/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/gmail-and-notion/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/gmail-and-notion/state.json"`.

## Gotchas

- If a draft body is taller than the mail container, `Send` stays disabled (`Scroll through all of it to send`) until the bottom `.end` marker has been scrolled into view.
- All Gmail text is rendered as plain text (never Markdown or clickable links) by design.
- In the Chromium UI stand-in, `Send` and `Approve once` update local bridge state and log IPC actions; live Google OAuth / Gmail API and Notion API calls require a native build.
