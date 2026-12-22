# Environments and cross-machine sync

A bot can live on another computer. The page of T3 Code under Plugins links computers with a pairing code or an address and secret, tries one again, and unlinks it. Bot Profile picks each bot's Home environment.

## Sub-features

- `env-link-machine` links a computer by pairing code or address + secret in a short dialog, with errors inline.
- `env-connect-url` asks for the Connect server address where a code needs it, and keeps it under `Advanced`.
- `env-pair-code` shows a 6-character code for this computer with its expiry, via `Pair this computer`.
- `env-trouble` says whether a computer can't be reached (`Try again`) or refused the link (`Link again…`).
- `env-bot-home` assigns a bot's `Home environment` in Bot settings → Bot Profile and persists it across tab switches.
- `env-unlink-machine` asks first, names the bots that live there, and returns them to `This computer`.

## How to get to it (user POV)

- Open **Plugins** and click `Manage` on the T3 Code card. It doesn't have to be connected.
- Open **Bot settings → Bot Profile** and choose **Home environment**.

## Driving it with control-guccibot

Preconditions:

- Launch with `--scenario plugins-connected --open plugins:t3code`. `Mac Studio` is reachable and home to `Chef`, and `Linux Box` can't be reached.
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Try a computer again.** Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Try again"`. After about a second `Linux Box` shows `31 ms`, and `state.json` records `retryEnvironment`.
- **Pair this computer.** Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Pair this computer"`. The code card shows `U68MPS`, how long it works, `Copy` and `Dismiss`.
- **Link with a wrong code.** Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs next --run-id "$RUN_ID" --ends refuse`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Link a computer…"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs fill --run-id "$RUN_ID" --selector 'dialog input[name="code"]' --value "000000"` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --selector "dialog .default"`. The dialog stays open and says the code is wrong or has run out.
- **Link it.** Click `dialog .default` again and run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs wait --run-id "$RUN_ID" --selector "dialog .finish"`. It says `Workstation is linked`.
- **Unlink.** Click `Done`, then run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Unlink Mac Studio"`. The question says `Chef lives there and moves back to this computer.` Click `dialog .danger`. `state.json` shows `homeByBot.Chef: null`.
- **Assign Bot Home environment.** Close Plugins with Escape. Run `click --run-id "$RUN_ID" --role button --name "Bot settings"` and `select --run-id "$RUN_ID" --role combobox --name "Home environment" --value "linux"`. Check `state.json` for `setBotHome` and `home: "linux"` on the active bot.
- **Capture proof.** Save ARIA, screenshot, and persisted state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/environments/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/environments/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/environments/state.json"`.

## Gotchas

- `rust/app/look/plugins.mjs` answers `createPairingCode`, `retryEnvironment`, `setBotHome` and the `link_environment` command in memory without opening a real `cloudflared` tunnel or calling the live Cloudflare Worker; end-to-end tunnel + Worker auth is covered by `connect/test/directory.test.mjs`, `rust/core/tests/remote.rs`, and `rust/node/tests/node.rs`.
- Without a Connect server, `Pair this computer` opens `Advanced` with the cursor in its field, and `Link a computer…` asks for the address in the dialog. `--scenario plugins` has none.
- The secret is a password field, and `actions.ndjson` only says that one was given.
