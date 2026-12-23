# One home, two real apps and a server

Two debug builds of the real Mac app beside each other, driven by
`.agents/skills/verify-guccibot/scripts/walk-homes.mjs` on `feat/shared-home-mac-2`: all of its checks passed. 16 to 20 are from
an earlier run, on `feat/app-homes` at `b4490f9`, with a `guccibot-server` in a Linux VM. The bots are stand-ins, the codes were
used or cancelled, and the relay ran on the same Mac.

`story.mp4` shows a reply that grows in both windows at once.

| | |
| --- | --- |
| 01 to 03 | The home shows a code, the laptop joined with a link, and is in a call that the home isn't in |
| 04, 05 | The same reply while it grows, and at its end |
| 06 | Each has another bot open, with a draft of its own |
| 07, 08 | A question, and gone on both after the laptop answered it |
| 09, 10 | A picture, and a new bot with a name, a picture and a skill from the laptop |
| 11, 12 | The home quit, a message waits, and it's sent after the home started again |
| 13 | The laptop is back at its own bot, which finished its answer meanwhile |
| 14, 15 | The home removed the laptop, and it joined again with a typed code |
| 16 to 20 | A new computer joins a new server, chooses the provider, talks to a bot there and is removed |

## A message that waits

`waits-1` to `waits-4`: Studio quit, and the laptop wrote to Potato there. The laptop's own bot, which has the same id, never
gets it. It arrives once, when Studio is back.

## Two computers

`two-computers-*.png` are from a test copy on a Windows PC that joined one on a Mac over the local network.

## Moving the bots

`moving-01` to `moving-10`, all from the same run. Pictures of both windows have Studio on the left.

| | |
| --- | --- |
| 01, 02 | Potato's rule, round, picture and skill, and what the user reads before the move |
| 03, 04 | On the way, and Studio quit halfway: nothing has changed |
| 05 to 07 | They live on the laptop. The round that was due on the way ran once, and Studio has a copy that says where they are |
| 08, 09 | On the way back Studio quit again, and they stay on the laptop |
| 10 | Back on Studio, with the laptop's own bot |
