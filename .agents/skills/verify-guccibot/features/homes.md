# Homes and devices

Bots live on one computer, their home, and every other device shows the same ones. The first start asks where that is, Settings has a Devices page for adding and removing devices and for changing homes, and the chat says so while its home can't be reached. The state and its commands are in `docs/homes.md`.

## Sub-features

- `homes-first-start` asks where the bots live: on this computer, on another one, or on a server. Someone who has bots isn't asked.
- `homes-join` takes a code or a `guccibot://join/…` link in any case, with or without the dash, and goes to that home.
- `homes-devices` names and shares this computer, adds a device with a code and a QR code, and removes one after asking.
- `homes-switch` goes to another home, says which one it waits for, and forgets one after asking.
- `homes-away` shows a line after two seconds without the home, keeps the chat readable and holds what's sent until it's back.
- `homes-phone` fits all of it on 390 pixels, with everything to press 44 pixels tall.

## How to get to it (user POV)

- Open GucciBot for the first time.
- Open **Settings → Devices → Open Devices**, or press `Ctrl+K` (`Cmd+K`) and type `Devices`.
- Click the name of the home at the end of the sidebar, while another computer is in use.

## Driving it with control-guccibot

Preconditions:

- `H=".agents/skills/verify-guccibot/scripts/control-guccibot.mjs"`. On Windows, start it with `node`.
- Launch with `--scenario first-start`, `devices`, `elsewhere`, `away`, `phone-start` or `phone`.
- `doctor --run-id "$RUN_ID"` exits `0`.

- **Join at the first start (`first-start`).** Run `"$H" click --run-id "$RUN_ID" --role button --name "On another computer of mine"`, `"$H" fill --run-id "$RUN_ID" --selector '[name="joinCode"]' --value "7kq4m2xp"` and `"$H" click --run-id "$RUN_ID" --role button --name "Connect"`. After about two seconds Chef's chat of `Cameron’s MacBook` shows. `state` has `homes.current: "studio"`.
- **Have the code refused.** Run `"$H" next --run-id "$RUN_ID" --ends refuse` first. The field stays, with `That code is wrong or ran out.` under it.
- **Add a device (`devices`).** Run `"$H" click --run-id "$RUN_ID" --role button --name "Add a device"`. The code, the QR code and the time left show. Run `"$H" home --run-id "$RUN_ID" --is arrive`. `Kitchen iPad was added.` shows.
- **Remove it.** Run `"$H" click --run-id "$RUN_ID" --role button --name "Remove Kitchen iPad"`. The question says what it means. Run `"$H" click --run-id "$RUN_ID" --selector "dialog .danger"`.
- **Lose the home (`elsewhere`).** Run `"$H" home --run-id "$RUN_ID" --is offline` and `"$H" wait --run-id "$RUN_ID" --ms 2300`. The line shows over the chat. Fill `--role textbox --name "Message"` and click `Send Message`: it says `Sends when Cameron’s MacBook is back.` Run `"$H" home --run-id "$RUN_ID" --is connected`. The message and its answer are in the chat.
- **Be refused.** Run `"$H" home --run-id "$RUN_ID" --is refused --why "This device was removed there." --fix join`. The line has `Join again…`, which opens Devices.
- **Capture proof.** Run `"$H" aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/homes/after.aria.txt"`, `"$H" screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/homes/after.png"` and `"$H" state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/homes/state.json"`.

## Gotchas

- `rust/app/look/homes.mjs` stands in for Rust here and in `switch.test.mjs`. No other computer, network or QR code is real.
- `actions.ndjson` has `(given)` for a code, never the code.
- A window of Edge doesn't get narrower than 500 pixels, so `phone` is only a phone with emulated device sizes, or as in `switch.test.mjs`, in a frame.
- `view` answers `null` while a home hasn't shown anything yet. The page then says which one it waits for.
