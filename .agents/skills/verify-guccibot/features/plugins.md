# Plugins

Plugins is one page for everything outside GucciBot that bots can use: T3 Code, Notion, Gmail, Outlook and ElevenLabs. Each has a card with its status and one main button, a step-by-step dialog to connect it, and a page of its own to manage it.

## Sub-features

- `plugins-open` opens the page from the sidebar, the command palette, App settings or a bot's profile, and closes it with Escape.
- `plugins-connect` walks through each plugin's steps to a success step that says who it's connected as and what to try.
- `plugins-error` shows what went wrong on the step that can fix it, and recovers from there.
- `plugins-wait` keeps a sign-in going when its dialog is closed: the card shows it, with `Cancel` and `Show steps`.
- `plugins-halfway` comes back to the same step after closing the steps, with the Outlook ID or voice, but never a token or key.
- `plugins-reconnect` signs in again from a broken card without asking for a file, ID or token it still has.
- `plugins-manage` shows the account, access per bot, options, new-mail watches and linked computers.
- `plugins-disconnect` asks first, and says what stops and what stays.

## How to get to it (user POV)

- Click `Plugins` above `Settings` in the sidebar.
- Press `Ctrl+K` (`Cmd+K`) and type `Plugins`, or a plugin's name.
- Open **Settings → Plugins → Open Plugins**. In a narrow window this is the way there.
- Open **Bot settings → Bot Profile → Plugins** and click `Manage` beside one.

## Driving it with control-guccibot

Preconditions:

- `H=".agents/skills/verify-guccibot/scripts/control-guccibot.mjs"`. On Windows, start it with `node`.
- Launch with `--scenario plugins` (nothing connected), `plugins-connected` or `plugins-broken`. `--open plugins:outlook` opens one plugin's page.
- `doctor --run-id "$RUN_ID"` exits `0`.

- **Open the page.** From another scenario, run `"$H" click --run-id "$RUN_ID" --role button --name "Plugins"`. Five cards appear.
- **Register an Outlook app.** Run `"$H" click --run-id "$RUN_ID" --role button --name "Connect Outlook"`. `Step 1 of 4` lists what to fill in, with `Copy` buttons. Run `"$H" click --run-id "$RUN_ID" --role button --name "I have an app"`.
- **Check an ID.** Run `"$H" fill --run-id "$RUN_ID" --selector 'dialog input[name="client"]' --value "nope!"`. It says `That isn’t an ID` and `Next` stays off. Fill `1b2c3d4e-5f60-7a8b-9c0d-1e2f3a4b5c6d` and run `"$H" click --run-id "$RUN_ID" --selector 'dialog [data-next]'`.
- **Have Microsoft refuse once.** Run `"$H" next --run-id "$RUN_ID" --ends refuse`, `"$H" click --run-id "$RUN_ID" --role button --name "Sign in with Microsoft"` and `"$H" wait --run-id "$RUN_ID" --selector "dialog .trouble-note"`. The error is on `Step 3 of 4`.
- **Connect.** Click `Sign in with Microsoft` again and run `"$H" wait --run-id "$RUN_ID" --selector "dialog .finish"`. It says `Outlook is connected`, the address and something to try. `state` shows `outlook.account.is: "connected"`.
- **Manage and disconnect.** Run `"$H" click --run-id "$RUN_ID" --role button --name "Manage"`, `"$H" click --run-id "$RUN_ID" --selector '.plugin-bot [aria-label="Chef"]'` and `"$H" click --run-id "$RUN_ID" --role button --name "Disconnect…"`. The question says what stops and what stays. Run `"$H" click --run-id "$RUN_ID" --selector "dialog .danger"`. `state` shows `letBotUseMail` and `disconnectMail`.
- **Close while waiting.** Run `"$H" next --run-id "$RUN_ID" --ends hold`, connect Gmail with `I have the client file` and `Choose file…`, and run `"$H" click --run-id "$RUN_ID" --selector 'dialog [aria-label="Close"]'`. The Gmail card says `Finish signing in with Google in your browser.` with `Cancel`.
- **Reconnect (in `--scenario plugins-broken`).** Run `"$H" click --run-id "$RUN_ID" --role button --name "Reconnect Gmail"`. No dialog opens, and after about a second the card shows `you@example.com`.
- **Capture proof.** Run `"$H" aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/plugins/after.aria.txt"`, `"$H" screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/plugins/after.png"` and `"$H" state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/plugins/state.json"`.

## Gotchas

- `rust/app/look/plugins.mjs` stands in for Rust here and in `switch.test.mjs`. Google, Microsoft, Notion, T3 Code, ElevenLabs, the file picker and the vault aren't reached. Those need a native build, with its own stand-ins (`rust/home/src/stand_in.rs`).
- `next` counts for one sign-in, link, send or add. `hold` waits until it's cancelled in the UI, `close` is the user closing the file picker, and `work` takes it back.
- `actions.ndjson` has `(given)` for a token, secret, key or pairing code, never the value. Still use made-up ones.
- With a dialog open, a `--role` locator also finds what's behind it. Use `dialog …` selectors where a name is on both. `Close` is also the window's own button.
- What had the focus can go away with the click, such as `Disconnect`. The focus then goes to the page's heading, the dialog's title or the card in chat, never to `body`.
- `Manage` is a page inside Plugins, so Escape closes all of it. `All plugins` goes back one step.
