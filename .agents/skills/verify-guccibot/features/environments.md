# Environments and cross-machine sync

Environments lets a user configure a Connect directory URL, generate a 6-character pairing code, link remote machines (by pairing code or direct URL + secret), unlink machines, and assign each bot's Home environment in Bot Profile.

## Sub-features

- `env-connect-url` saves a Connect server URL in Settings → General → Environments.
- `env-pair-code` generates and dismisses a 6-character pairing code card via `Pair this machine`.
- `env-link-machine` links a remote machine by pairing code or direct URL + secret and shows its online dot, latency pill, and runner badges.
- `env-bot-home` assigns a bot's `Home environment` in Settings → Bot Profile and persists it across tab switches.
- `env-unlink-machine` unlinks a machine and returns any bot homed on it back to `This machine`.

## How to get to it (user POV)

- Open **Settings → General** and scroll to **Environments**.
- Open **Settings → Bot Profile** and choose **Home environment**.

## Driving it with control-guccibot

Preconditions:

- An isolated session is running with `two-bots.json`.
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Open Settings.** Click `Settings`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Settings"`. The `Environments` section appears with `This machine` (`Online`).
- **Save Connect server URL.** Fill `Connect server` and click `Save`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --selector 'input[name="connectUrl"]' --value "https://guccibot-connect.example.workers.dev"` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.env-connect-row button'`. `state.json` records `setConnectUrl`.
- **Generate a pairing code.** Click `Pair this machine`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Pair this machine"`. The pairing code card appears with `Copy` and `Dismiss`.
- **Link a machine via pairing code.** Open `Link machine`, enter a 6-character code, and submit. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Link machine"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --selector '.env-link-form input[name="code"]' --value "U68MPS"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.env-link-form button.primary'`. The new linked environment row appears with a green online dot, latency pill, and runner badges.
- **Assign Bot Home environment.** Switch to `Bot Profile` and choose the linked environment under `Home environment`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector '.settings [aria-label="Settings"] label:nth-child(2)'` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs select --run-id "$RUN_ID" --role combobox --name "Home environment" --value "env-1"`. `state.json` records `setBotHome` and `home: "env-1"` on the active bot.
- **Capture proof.** Save ARIA, screenshot, and persisted state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/environments/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/environments/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/environments/state.json"`.

## Gotchas

- The Chromium IPC stand-in mocks `createPairingCode`, `linkEnvironment`, and `setBotHome` in memory without opening a real `cloudflared` tunnel or calling the live Cloudflare Worker; end-to-end tunnel + Worker auth is covered by `connect/test/directory.test.mjs`, `rust/core/tests/remote.rs`, and `rust/node/tests/node.rs`.
- Unlinking an environment resets `home` to `null` (`This machine`) for any bot assigned to it.
