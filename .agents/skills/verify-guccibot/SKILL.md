---
name: verify-guccibot
description: "Drive and verify GucciBot's real Preact desktop UI (rust/app/ui) and Rust core (rust/core) the way a user does — launching an isolated instance, running doctor checks, exercising mapped features, capturing screenshots/ARIA/IPC evidence, and cleaning up. Use whenever verifying GucciBot UI changes, flows, regressions, or bug fixes."
---

# Verify GucciBot

GucciBot is a desktop voice-and-chat client for T3 Code, Claude Code, Codex, and Gemini (Antigravity). Its primary implementation is the Tauri + Preact app in `rust/app/` (frontend in `rust/app/ui/`, windows and devices in `rust/app/src/`, the bots in `rust/home/`, shared domain logic in `rust/core/`), targeting macOS 15+ and Windows 10/11.

This skill drives the real `rust/app/ui/` frontend in headless Chromium over Chrome DevTools Protocol (CDP) via a stateful loopback Tauri IPC bridge (`scripts/control-guccibot.mjs`), alongside `guccibot-core` tests and the repo's existing Chromium suite (`rust/app/look/switch.test.mjs`).

> **Stand-in boundary (important):** `control-guccibot.mjs` executes the real production Preact code (`rust/app/ui/*.js` and `style.css`) through `window.__TAURI__` IPC, persists mutated state to a disposable run dir, and logs every IPC command. Because `rust/app` targets macOS/Windows native APIs (`rfd`, Keychain/Credential Manager, CoreAudio/WASAPI, global shortcuts), the Chromium+IPC harness is a stand-in for the native desktop shell. Native OS windows, global hotkeys, microphone/TTS audio, OS keychain storage, single-instance locking, and live T3 Code / Claude / Codex / Antigravity process spawning remain unverified until exercised on macOS or Windows.

## Isolation

- **Chromium UI harness (`control-guccibot.mjs`):** Fully isolated per `--run-id`. Each run gets its own `guccibot-verify-<run-id>` directory in `/tmp` (on Windows, in `%TEMP%`; `launch` prints it as `runDir`), its own Chromium `--user-data-dir`, and ephemeral loopback HTTP and CDP ports (`0`). Multiple runs can execute side by side safely.
- **Native desktop app (`cargo run -p guccibot`, macOS/Windows only):** Enforces a single-instance lock (`tauri-plugin-single-instance`) and reads/writes `~/Library/Application Support/GucciBot` (macOS) or `%APPDATA%\GucciBot` (Windows). **Never launch or double-drive the native app while the user's own GucciBot instance is running.** On Windows (or non-macOS), setting `APPDATA` to a disposable folder isolates data, but the single-instance lock still applies per desktop session.

## Launch

Start an isolated verification instance seeded from `rust/app/look/two-bots.json` (two bots: `Potato` with 3 seeded rules and 4 chat messages, and `Chef` with 0 rules):

```sh
RUN_ID="verify-$(date +%s)"
.agents/skills/verify-guccibot/scripts/control-guccibot.mjs launch --run-id "$RUN_ID"
```

Optional launch flags:
- `--native` — launch the real native Tauri desktop binary via `cargo run -p guccibot` with the debug-only loopback control bridge (`GUCCIBOT_VERIFY_FILE`, macOS/Windows only; never run while the user's own GucciBot is open). Pair with `--demo <name>` (e.g. `chat`, `settings`, `call`) to test without T3 Code.
- `--scenario <name>` — built-in Chromium scenario seed (`default`, `approval`, `mail`, `outlook`, `notion`, `notion-pages`, `plugins`, `plugins-connected`, `plugins-broken`, `call-bar`, `skills`, `background-turn`, `attachments`, `first-start`, `offered`, `devices`, `home-devices`, `home-plugins`, `elsewhere`, `away`, `no-microphone`, `account-start`, `account`; run `control-guccibot.mjs scenarios` for descriptions).
- `--page <main|bar>` — override HTML surface (`main` or `bar`).
- `--seed <path>` — alternate `View` JSON seed (defaults to `rust/app/look/two-bots.json`).
- `--width <px> --height <px>` — initial viewport size (defaults to the scenario's width × height).
- `--open <panel>` — initial panel (`settings`, `devices`, `plugins`, `plugins:<t3code|notion|gmail|outlook|elevenlabs>`, `profile`, `vault`, `rules`, `rounds`, `roundAdd`, `newBot`).
- `--runner <runner>` — initial runner (`t3Code`, `claude`, `codex`, `antigravity`).

**Readiness:** `launch` does not return until the loopback HTTP server is up, Chromium has opened the page, `window.__TAURI__.core.invoke("view")` has succeeded, and the real Preact app has rendered `.window` and `header`. On stdout it prints JSON containing `runId`, `url`, `cdpPort`, `serverPid`, `chromePid`, `runDir`, `evidenceDir`, and `gitSha`.

Set `CHROME=/path/to/chromium` if Chromium/Chrome/Edge is in a non-standard location.

**On Windows,** run the script with `node` from PowerShell: `node .agents/skills/verify-guccibot/scripts/control-guccibot.mjs launch …`. It uses Edge, which every PC has. From Git Bash, Edge started by hand quits at once. Node 20.10 or newer is enough.

### The real app

`scripts/native.mjs` runs a debug build of the real app beside the installed one, on a Mac and on Windows, and drives its page. Each copy has its own folders, identifier and secrets: on a Mac also its own home folder with its own keychain, and it leaves the hotkey, the microphone and the user's clipboard alone. `scripts/stand-in.mjs` and `stand-in-claude.mjs` play everything on the web and Claude Code. The app only takes the stand-ins (`GUCCIBOT_STAND_IN`, see `rust/home/src/stand_in.rs`) in a debug build.

**Two copies beside each other.** `scripts/walk-homes.mjs` runs a home and a laptop that joins it with a code, and drives both: a reply that grows in both, a draft, a question, pictures, a new bot, a rename and a delete, quitting the home and starting it again, removing the laptop, joining with a link, going back, and a message that waits for the home while the laptop is at its own bots. Then all bots move to the laptop and back, with a round that is due on the way, and each way once with the home quitting halfway. The relay is the real Worker, run on this computer by `wrangler dev`, so it needs no account.

```sh
(cd relay && npm ci)
(cd rust && cargo build -p guccibot)
node .agents/skills/verify-guccibot/scripts/walk-homes.mjs --exe "$PWD/rust/target/debug/guccibot" --run RUN --proof PROOF [--film] [--server COMMAND]
```

- It takes about 4.5 minutes, ends with `0` when all of it worked, and leaves `walk.json` and pictures of both windows in `PROOF`. `--only WORDS` runs the steps with these words in their name.
- `RUN` gets a folder for each copy (`studio`, `laptop`, `fresh`), which is thrown away at the start and after a run that worked. Give it an empty folder outside the repo.
- `--film` also takes pictures while the reply grows. `swift scripts/film.swift PROOF/film/story OUT.mp4` puts them side by side.
- For a test between two computers, `share-home.mjs --exe GUCCIBOT --run RUN` starts a home with the stand-ins and prints a link, and the same with `--join LINK` on the other computer joins it. Both have to be on one network or VPN, as it uses no relay. Ctrl+C ends a copy and throws its folder away.
- `--server` also joins a `guccibot-server` that nobody has set up yet, and has the first device choose the provider. The script says what it needs.
- On Windows use Node 22.19 or newer from PowerShell, add `--experimental-websocket`, and copy the DLLs next to the `.exe`, as below. Without `--models MODELS` the copies have a silent microphone and voice and only listen on this computer (`GUCCIBOT_STAND_IN_ALONE`), so the firewall asks nothing.
- On a Mac, clicks and keys go into the page and not through the system, so the user's screen, pointer and keys stay theirs. File dialogs take what's in the folder `GUCCIBOT_STAND_IN_FILE`.
- A link is opened with `open -a` for this copy. That macOS finds the app for `guccibot://` by itself isn't covered.

**Every plugin, on Windows.** `scripts/walk-plugins.mjs` runs a debug build of the real app beside the installed one and connects, uses, breaks, reconnects and disconnects every plugin. Nothing reaches a real account or the user's own GucciBot.

```sh
cargo build --manifest-path rust/Cargo.toml -p guccibot
mkdir -p RUN/app && cp rust/target/debug/guccibot.exe rust/target/debug/*.dll RUN/app
node --experimental-websocket .agents/skills/verify-guccibot/scripts/walk-plugins.mjs   --exe RUN/app/guccibot.exe --models MODELS --run RUN/data --proof RUN/proof [--ffmpeg ffmpeg.exe] [--before OLD/guccibot.exe]
```

- `MODELS` is a copy of the `models` folder in the app's data folder, about 700 MB, so nothing is downloaded.
- The screenshots, `walk.json` with each check and what every stand-in was asked, and `plugins.mp4` with `--ffmpeg` end up in `--proof`.
- `--before` takes an older debug build that has `stand_in.rs`. It connects everything its own way, and the walk checks that the new build still has all of it without a new sign-in. A build from before `GUCCIBOT_STAND_IN_NAME` needs `TAURI_CONFIG='{"identifier":"dev.guccibot.verify"}'` when it's built, or it brings the installed app forward and quits.
- Copy the DLLs next to the `.exe`. Otherwise Windows loads its own old `onnxruntime.dll`, and the app closes without a word.

## Doctor

Run this read-only check before driving a feature and whenever anything looks off:

```sh
.agents/skills/verify-guccibot/scripts/control-guccibot.mjs doctor --run-id "$RUN_ID"
```

`doctor` exits `0` only when all of the following hold:
1. Both `serverPid` and `chromePid` from the run dir's `session.json` are alive.
2. HTTP `GET /health` returns `ok: true` with the matching `runId`.
3. The running instance's `gitSha` matches the workspace's current `git rev-parse --short HEAD`.
4. The active CDP page target URL belongs to this session's loopback origin.
5. Zero uncaught UI errors have been reported through `report` IPC.

## Drive

Read the feature map in [`features/README.md`](./features/README.md) before driving a feature. Prefer accessible roles and names (`--role` + `--name`) over CSS selectors; fall back to `--selector` only when a control has no unique accessible name.

Real handles from `rust/app/ui/`:
- **Message composer:** `--role textbox --name "Message"` and `--role button --name "Send Message"` (or `press --key Enter`).
- **Bot sidebar:** `--selector 'nav button.bot:not([aria-current])'` or `--role button --name "Chef"`.
- **Header panels:** `--role button --name "Rules, 2 on"` (count reflects active rules), `--role button --name "Rounds, 0 on"`, `--role button --name "Settings"`.
- **Plugins** opens the page with every connection: `--role button --name "Connect Outlook"`, `"Manage Gmail"`, `"Reconnect Notion"`, `"Cancel Gmail"`. In its dialogs use `--selector "dialog [data-next]"`, `"dialog .default"` and `"dialog .danger"`.
- **Settings** opens app preferences including `--role combobox --name "Run bots with"`. Open `--role button --name "Bot settings"` for `--role radio --name "Bot Profile"`, `Vault`, `Rules`, and `Rounds`.
- **Rules panel:** `--role textbox --name "New rule"`, `--role button --name "Add"`, `--role button --name "Close Rules"`.
- **Rounds panel:** `--role button --name "Add Round"`, `--role button --name "Close Rounds"`.
- **Vault:** `--role button --name "Add secret"`, `--role button --name "Add destination"`.

Driving commands:

```sh
H=".agents/skills/verify-guccibot/scripts/control-guccibot.mjs"
"$H" click      --run-id "$RUN_ID" --role button --name "Settings"
"$H" fill       --run-id "$RUN_ID" --role textbox --name "Message" --value "Check the tests"
"$H" select     --run-id "$RUN_ID" --role combobox --name "Run bots with" --value "antigravity"
"$H" press      --run-id "$RUN_ID" --key "Enter"
"$H" resize     --run-id "$RUN_ID" --width 400 --height 700
"$H" next       --run-id "$RUN_ID" --ends refuse   # the next sign-in or join: fail, refuse, hold, close or work
"$H" home       --run-id "$RUN_ID" --is offline    # the home in use: connected, connecting, offline, refused or fails
"$H" home       --run-id "$RUN_ID" --is knock      # another device asks to join (or uses the code that shows: arrive; or a website opens a link to join with: offer)
```

## Evidence

Write all proof artifacts under `build/verify-guccibot/$RUN_ID/<feature>/` (which is gitignored via `build/` and survives cleanup):

```sh
EVIDENCE="build/verify-guccibot/$RUN_ID/chat-and-bots"
"$H" aria       --run-id "$RUN_ID" --out "$EVIDENCE/after.aria.txt"
"$H" screenshot --run-id "$RUN_ID" --out "$EVIDENCE/after.png"
"$H" state      --run-id "$RUN_ID" --out "$EVIDENCE/state.json"
"$H" trace      --run-id "$RUN_ID" --out "$EVIDENCE/trace.json"         # optional perf trace + CDP metrics
"$H" frames     --run-id "$RUN_ID" --out-dir "$EVIDENCE/frames" --count 5 # optional animation frame sequence
```

**Proof standards:**
- Exercise the real user path (clicks, typing, keyboard shortcuts), never internal JS setters or test-only endpoints.
- Capture both the action and the resulting state (before/after or action log + resulting screen), not only a final static screenshot.
- Verify observable side effects alongside what is visible: inspect `state.json` (which includes persisted state and `recentActions` from `actions.ndjson`) and confirm persistence across a second user-facing view (for example, switching away from a bot and switching back).
- Use synthetic Vault values in verification sessions. The Chromium bridge records `(given)` in place of every Vault value, token, secret, API key and pairing code.
- Keep mocks strictly at the production boundary (`window.__TAURI__` IPC when running the Chromium UI stand-in). Never claim native-only behavior (audio, keychain, OS window chrome, live provider CLIs) was verified by the Chromium stand-in.
- If a feature requires a precondition missing from the seed data, report a failure and record the unmet precondition in that feature's `Gotchas` section — never weaken the journey to make it pass.

## Cleanup

Always run cleanup at the end of a run — including after failed attempts — so no Chromium or Node processes are stranded:

```sh
.agents/skills/verify-guccibot/scripts/control-guccibot.mjs cleanup --run-id "$RUN_ID"
```

`cleanup` kills only the exact `chromePid` and `serverPid` recorded in the run dir's `session.json` (never by process name; on Windows also the browser's helpers whose command line names that run dir), deletes the run dir, and **leaves `build/verify-guccibot/$RUN_ID/` intact**.

## Helpers

- **`.agents/skills/verify-guccibot/scripts/control-guccibot.mjs`** — Executable Node 20.10+ CLI (zero npm dependencies). Run `--help` or `<subcommand> --help` for full usage. Subcommands: `launch` (supports `--native` on macOS/Windows), `doctor`, `click`, `fill`, `select`, `press`, `resize`, `wait`, `aria`, `screenshot`, `frames`, `trace`, `state`, `act`, `next`, `home`, `scenarios`, `cleanup` (supports `--dry-run`).
- **`rust/app/look/plugins.mjs`** — What Rust does with the plugins, for this harness and the page tests: signing in and failing. Extend it when an act or command of a plugin changes.
- **`rust/app/look/homes.mjs`** — The same for homes and devices, on the JSON of `docs/homes.md`.
- **Debug-only native control bridge (`rust/app/src/verify.rs`):** Compiled only under `#[cfg(debug_assertions)]` and activated only when `GUCCIBOT_VERIFY_FILE` is set. Binds an ephemeral `127.0.0.1` port with a per-launch bearer token for `GET /health`, `/view` and `/menu`, and `POST /act`, `/command` (a command of the page), `/page` (JavaScript in a window), `/size`, `/shot` (a picture of a page, on a Mac), `/invite` (a code to join with) and `/quit`.
- **Repo UI regression test suite (cross-platform):**
  ```sh
  CHROME=/usr/bin/chromium node --test rust/app/look/switch.test.mjs
  ```
- **Rust core domain tests (cross-platform):**
  ```sh
  cd rust && cargo test -p guccibot-core
  ```
- **Native desktop demo screens (macOS/Windows only):**
  ```sh
  cd rust && cargo run -p guccibot -- --demo chat
  ```
- **Visual parity screenshots against Swift (macOS only):**
  ```sh
  ./rust/app/look/look.sh build/look
  ```
