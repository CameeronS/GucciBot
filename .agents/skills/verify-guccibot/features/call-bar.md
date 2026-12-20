# Floating hands-free call bar

The floating call bar (`bar.html`) stays above other windows during a hands-free call or while the main window is minimized, letting the user mute/unmute, end a call, switch bots, open chat or settings, or hide the bar.

## Sub-features

- `bar-render` renders the compact `376x62` call bar with the active bot face, name, waveform, and controls.
- `bar-mute` toggles microphone mute state and updates the status label between `Listening` and `Muted`.
- `bar-hangup` ends the hands-free call and returns the bar to idle controls (`Talk` + `Start Hands-free`).
- `bar-nav` invokes `open_window` for `Open Chat` / `Settings` and `close_bar` for `Hide Bar`.

## How to get to it (user POV)

- Start a hands-free call from the main window or minimize the main window to reveal the floating bar.
- Click the mute button, red end-call button, `Open Chat`, `Settings`, or `Hide Bar` on the bar.

## Driving it with control-guccibot

Preconditions:

- Launch with `--scenario call-bar` (opens `bar.html` at `376x62` with `Potato` in an active hands-free call).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Toggle mute.** Click `Mute Microphone`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Mute Microphone"`. `state` shows `isMuted: true` and the button updates to `Unmute Microphone`.
- **End hands-free call.** Click `End Call`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "End Call"`. `state` shows `isHandsFree: false` and the bar switches to `Talk` and `Start Hands-free`.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/call-bar/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/call-bar/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/call-bar/state.json"`.

## Gotchas

- `bar.js` intercepts clicks after a `>= 4px` pointer drag to support dragging the floating bar; programmatic `click` works cleanly without triggering drag suppression.
- Always-on-top window behavior, Space/full-screen persistence, and real microphone audio levels are native-only and not exercised in the Chromium stand-in.
