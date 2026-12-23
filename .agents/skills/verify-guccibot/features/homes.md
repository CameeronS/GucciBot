# Homes and devices

Bots live on one computer, their home, and every other device shows the same ones. The first start asks where that is, Settings has a Devices page for adding and removing devices and for changing homes, and the chat says so while its home can't be reached. The state and its commands are in `docs/homes.md`.

## Sub-features

- `homes-first-start` asks where the bots live: on this computer, on another one, or on a server. Someone who has bots isn't asked.
- `homes-join` takes a code or a `guccibot://join/…` link in any case, with or without the dash, and goes to that home.
- `homes-offered` opens the page with the field when something outside GucciBot opens a `guccibot://join/…` link, fills it in and says so. Joining takes the user's own press.
- `homes-devices` names and shares this computer, adds a device with a code and a QR code, and removes one after asking.
- `homes-devices-there` does the same for the home in use on another computer, apart from this computer's own devices.
- `homes-switch` goes to another home, says which one it waits for, and forgets one after asking.
- `homes-away` shows a line after two seconds without the home, keeps the chat readable and holds what's sent until it's back.
- `homes-fails` says so where the user did something that didn't work, in the words the app gives, and keeps what they typed.
- `homes-only-there` says which computer to use for what can't be connected from a device: T3 Code, Gmail, Outlook and all of Notion. A folder is typed in place of picked.
- `homes-account` signs in with a mailed code, lists the account's homes, asks one to join, signs out and deletes the account. Without a way to sign in, nothing mentions it.
- `homes-asks` shows who wants to join over the chat and on every page of the settings, with the code to enter there, and turns down or blocks them.
- `homes-cant-talk` has the voice buttons off while a home elsewhere is in use, and says why there.
- `homes-server` asks the first device that joins a new server for its provider.
- `homes-only-shows` leaves out calls, dictation, and the settings for the hotkey, tray, launch at login, updates and microphone on a phone, and on a computer without a microphone that uses another home.
- `homes-scan` has `Scan code` next to the field where the app has a camera, and joins with what it reads.
- `homes-phone` fits all of it on 390 pixels, with everything to press 44 pixels tall.

## How to get to it (user POV)

- Open GucciBot for the first time.
- Open **Settings → Devices → Open Devices**, or press `Ctrl+K` (`Cmd+K`) and type `Devices`.
- Click the name of the home at the end of the sidebar, while another computer is in use.

## Driving it with control-guccibot

Preconditions:

- `H=".agents/skills/verify-guccibot/scripts/control-guccibot.mjs"`. On Windows, start it with `node`.
- Launch with `--scenario first-start`, `offered`, `devices`, `home-devices`, `home-plugins`, `elsewhere`, `away`, `no-microphone`, `phone-start`, `phone`, `account-start` or `account`.
- `doctor --run-id "$RUN_ID"` exits `0`.

- **Join at the first start (`first-start`).** Run `"$H" click --run-id "$RUN_ID" --role button --name "On another computer of mine"`, `"$H" fill --run-id "$RUN_ID" --selector '[name="joinCode"]' --value "7kq4m2xp"` and `"$H" click --run-id "$RUN_ID" --role button --name "Connect"`. After about two seconds Chef's chat of `Cameron’s MacBook` shows. `state` has `homes.current: "studio"`.
- **Have the code refused.** Run `"$H" next --run-id "$RUN_ID" --ends refuse` first. The field stays, with `That code is wrong or ran out.` under it.
- **Get a code from outside (`offered`).** Devices is open with the link in the field and `Something outside GucciBot … filled this in.` over it. Nothing joins until `"$H" click --run-id "$RUN_ID" --role button --name "Join"`. In any other scenario, `"$H" home --run-id "$RUN_ID" --is offer` does the same.
- **Add a device (`devices`).** Run `"$H" click --run-id "$RUN_ID" --role button --name "Add a device"`. The code, the QR code and the time left show. Run `"$H" home --run-id "$RUN_ID" --is arrive`. `Kitchen iPad was added.` shows.
- **Remove it.** Run `"$H" click --run-id "$RUN_ID" --role button --name "Remove Kitchen iPad"`. The question says what it means. Run `"$H" click --run-id "$RUN_ID" --selector "dialog .danger"`.
- **Add a device to a home elsewhere (`home-devices`).** The first `Add a device` is under `Devices that joined Cameron’s MacBook`: `"$H" click --run-id "$RUN_ID" --selector 'section[aria-label="Devices that joined Cameron’s MacBook"] .add-device button'`. `state` has the code in `homes.list[0].invite`, and `homes.here.invite` stays `null`. `home --is arrive` and `Remove Kitchen iPad` work as above.
- **Lose the home (`elsewhere`).** Run `"$H" home --run-id "$RUN_ID" --is offline` and `"$H" wait --run-id "$RUN_ID" --ms 2300`. The line shows over the chat. Fill `--role textbox --name "Message"` and click `Send Message`: it says `Sends when Cameron’s MacBook is back.` Run `"$H" home --run-id "$RUN_ID" --is connected`. The message and its answer are in the chat.
- **Have something fail (`elsewhere`).** Run `"$H" home --run-id "$RUN_ID" --is fails`. Whatever you do next says `Can’t reach Cameron’s MacBook now, so nothing was changed.` right there: over the message box after `Send Message`, under the field after adding a rule, in the card of a setting. What you typed is still there, and a switch goes back. After `--is connected` the same works.
- **See what only works there (`home-plugins`).** `Connect T3 Code`, `Connect Gmail` and `Connect Outlook` are off, with `You can only connect Gmail on Cameron’s MacBook, where your bots live.` on the card. `Connect Notion` works for selected pages, and `Whole Notion` is off with the same words.
- **Only show the bots (`phone`, `no-microphone`).** The message box has no microphone or call button, and App settings begins with `Speech`.
- **Scan a code (`phone-start`).** Click `Scan code`. It joins at once. After `next --ends close` nothing happens, and after `next --ends refuse` it says that it isn't a code.
- **Be refused.** Run `"$H" home --run-id "$RUN_ID" --is refused --why "This device was removed there." --fix join`. The line has `Join again…`, which opens Devices.
- **Sign in (`account-start`).** Click `Sign in`, run `"$H" fill --run-id "$RUN_ID" --selector '[name="email"]' --value "cameron@example.com"`, click `Send code`, fill `[name="mailCode"]` with `123456` and click `Sign in`. `Your computers` lists two. Any other code says it's wrong.
- **Ask to join.** Click `Ask to join Cameron’s MacBook`. About a second later it says that a code shows there. Fill `[name="joinCode"]` with `7kq4m2xp` and click `Connect`.
- **Be asked (`account`).** Run `"$H" home --run-id "$RUN_ID" --is knock`. `Cameron’s new iPhone wants to join this computer` shows with a code, also after `Close Devices`. Click `Turn down`, or `Block Cameron’s new iPhone` and then `"$H" click --run-id "$RUN_ID" --selector "dialog .danger"`.
- **Capture proof.** Run `"$H" aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/homes/after.aria.txt"`, `"$H" screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/homes/after.png"` and `"$H" state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/homes/state.json"`.

## Gotchas

- `rust/app/look/homes.mjs` stands in for Rust here and in `switch.test.mjs`. No other computer, network, mail or QR code is real. For two real apps, a real relay and a real server, run `walk-homes.mjs` (see `SKILL.md`, "The real app").
- `actions.ndjson` has `(given)` for a code, never the code.
- A window of Edge doesn't get narrower than 500 pixels, so `phone` is only a phone with emulated device sizes, or as in `switch.test.mjs`, in a frame.
- `view` answers `null` while a home hasn't shown anything yet. The page then says which one it waits for.
