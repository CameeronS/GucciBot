# Command approvals and permissions

Command approvals let a user review an exact shell or tool request from a local runner (Claude Code, Codex, or Antigravity) and choose `Deny`, `Always allow`, or `Allow once`.

## Sub-features

- `approval-settling` keeps `Deny`, `Always allow`, and `Allow once` disabled for 600ms after the card renders so stray clicks cannot accidentally approve a command.
- `approval-once` approves a single request and clears the card without saving a rule.
- `approval-always` approves a request, clears the card, and adds an `Allow automatically` rule to the bot's Rules.
- `approval-deny` denies the request and clears the card.

## How to get to it (user POV)

- When a local-runner bot requests a command that needs confirmation, the approval card appears above the chat composer (`<Bot> asks to use <Tool>`).

## Driving it with control-guccibot

Preconditions:

- Launch with `--scenario approval` (`Potato` on Claude Code with a pending `Bash` approval for `git status --short`).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Wait for settling guard.** Wait 700ms so the 600ms accidental-click guard clears. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs wait --run-id "$RUN_ID" --ms 700`. The `Deny`, `Always allow`, and `Allow once` buttons become enabled.
- **Approve with Always allow.** Click `Always allow`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Always allow"`. The approval card disappears and `pendingApprovals` drops to `0`.
- **Verify saved rule.** Open `Rules` to confirm the new rule is listed. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector 'button.rules-button[aria-controls="rules"]'`. `git status` appears under `Allow automatically`.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/approvals/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/approvals/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/approvals/state.json"`. `state.json` confirms `decide` with `answer: "always"` and `pendingApprovals: 0`.

## Gotchas

- Clicking `Deny`, `Always allow`, or `Allow once` within 600ms of mount fails because the buttons are intentionally disabled; always run `wait --ms 700` first.
- Publishing actions and Vault-secret commands intentionally omit `Always allow` and only offer `Deny` and `Allow once`.
- In the Chromium UI stand-in, answering an approval updates local bridge state; real process execution and model permission checks are exercised in `cargo test -p guccibot-core` and native runs.
