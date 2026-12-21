# Vault secrets and destinations

Vault lets a user store named secrets (such as API keys) without ever displaying their values back, link them to a private bot, approve exact HTTPS GET destinations for a team bot after an explicit review step, revoke destinations, and forget secrets.

## Sub-features

- `vault-add-secret` saves a secret by uppercase name (`[A-Z][A-Z0-9_]{0,63}`) and shows only the name, never the value.
- `vault-link` links or unlinks a saved secret for one private bot in chat and Rounds. Full access can use linked secrets without a prompt.
- `vault-grant-review` requires confirming a review dialog (`Always allow <Bot>?`) before a destination URL is granted.
- `vault-revoke` revokes an approved destination immediately from the bot's list.
- `vault-forget` removes a secret after an alert-dialog confirmation and revokes its destinations across all bots.

## How to get to it (user POV)

- Open `Settings` (gear button, sidebar button, or `Ctrl+,`/`Cmd+,`) and choose the `Vault` tab.
- For a team bot, open **Settings → Vault → Read-only requests → Add destination**.
- For a private bot with a pending secret request, use the password card in chat or **Enter secret** on its running Round. See [Scheduled rounds](./rounds.md).

## Driving it with control-guccibot

Preconditions:

- An isolated session is running with `two-bots.json` (`Potato` selected, empty Vault).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Open Settings → Vault.** Open Settings and click the `Vault` tab. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Settings"` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.settings [aria-label="Settings"] label:nth-child(3)'`. The Vault pane shows `No secrets yet` and `Add secret`.
- **Add a secret.** Open the form, enter a name and secret value, and save. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Add secret"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --selector '.vault input[placeholder="Such as GITHUB_TOKEN"]' --value "GITHUB_TOKEN"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --selector '.vault input[type="password"]' --value "ghp_verify_placeholder_not_real"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Save securely"`. `GITHUB_TOKEN` appears in the Secrets list with `Replace` and `Forget…`, and the value is absent from the DOM and `state.json`.
- **Link a saved secret.** Click `Link to Potato` and check for `Linked to Potato` and `Unlink`. There is no read-only requests section or URL form for a new private bot. Click `Unlink` to remove access. Verify `linksByBot` in the session state after each step.
- **Approve a destination with review.** For the remaining steps launch a fresh session with a team seed. Create it with `TEAM_SEED=$(mktemp)` and `jq '.groups = [{id:"news", name:"News", isTeam:true}] | .bots[].group = "news"' rust/app/look/two-bots.json > "$TEAM_SEED"`, pass `--seed "$TEAM_SEED" --open vault` at launch, then repeat the Add a secret step. Click `Add destination`, enter an exact HTTPS URL, submit to open the review dialog, and confirm. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Add destination"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --selector '.vault form input[type="url"], .vault form input:not([type="password"])' --value "https://api.github.com/repos/example/mobile/issues"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.vault form .primary'`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.grant-review .primary'`. The destination `GET https://api.github.com/repos/example/mobile/issues` appears under `Read-only requests` with a `Revoke` button.
- **Revoke destination.** Click `Revoke`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Revoke"`. The request disappears from the list.
- **Forget a secret.** Click **Forget…** next to its name and confirm with **Forget** in the alert dialog. Verify the name and its bot links disappear from `state.json`.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/vault/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/vault/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/vault/state.json"`. Capture the grant and revoke states before forgetting the secret. After revoking, confirm that `GITHUB_TOKEN` still appears in `secretNames` and the grant list is empty. After forgetting, verify that the name is gone. The state and IPC evidence omit the password value.

## Gotchas

- Destination URLs must be lowercase `https://` with a domain name (no IP literals, ports, credentials, or `#` fragments).
- In the Chromium UI stand-in, secret names are stored in `/tmp/guccibot-verify-$RUN_ID/state.json` (without persisting the secret value); real macOS Keychain / Windows Credential Manager storage is only exercised in the native desktop app.
- Forgetting or replacing a secret revokes every bot's links and destinations that reference it.
