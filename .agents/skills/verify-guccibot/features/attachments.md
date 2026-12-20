# Image attachments

Image attachments let a user preview attached images in the composer or transcript, remove an image from the draft before sending, and see clear guidance when T3 Code is disconnected or targeting a remote thread.

## Sub-features

- `attach-preview` opens the full-size image preview dialog when clicking a draft or transcript thumbnail (`Preview <name>`).
- `attach-remove` removes a draft image when clicking `Remove <name>` (`act("removeImage", { id })`).
- `attach-limit` disables `Attach Images` once 8 images are in the draft.

## How to get to it (user POV)

- Click the paperclip (`Attach Images`) button in the composer, press `Ctrl+O` / `Cmd+O`, paste an image, or drag image files into the window.
- Click a thumbnail to preview it in a dialog, or click its `×` (`Remove <name>`) button to remove it.

## Driving it with control-guccibot

Preconditions:

- Launch with `--scenario attachments` (`Potato` with 1 attached draft image `Reference.png`).
- `control-guccibot.mjs doctor --run-id "$RUN_ID"` exits `0`.

- **Preview attached image.** Click the thumbnail preview button. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Preview Reference.png"`. A dialog named `Reference.png` opens showing the image.
- **Close preview and remove image.** Press `Escape`, then click `Remove Reference.png`. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs press --run-id "$RUN_ID" --key "Escape"` and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs click --run-id "$RUN_ID" --role button --name "Remove Reference.png"`. The thumbnail disappears and `removeImage` is recorded.
- **Capture proof.** Save ARIA, screenshot, and state. Run `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs aria --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/attachments/after.aria.txt"`, `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs screenshot --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/attachments/after.png"`, and `.agents/skills/verify-guccibot/scripts/control-guccibot.mjs state --run-id "$RUN_ID" --out "build/verify-guccibot/$RUN_ID/attachments/state.json"`.

## Gotchas

- Clicking `Attach Images` invokes `pick_images` (a native OS file dialog via `rfd`), which is not interactive in the Chromium stand-in; use `--scenario attachments` to test preview and removal, or native macOS/Windows runs to test OS file picking.
- Images cannot be sent to remote T3 Code threads (`contact.thread.environment != null`) or when disconnected on the T3 Code runner; the composer shows a tip banner and disables `Send Message`.
