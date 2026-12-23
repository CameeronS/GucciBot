# Homes and devices

One computer is the home. It owns the bots, their chats, their rules, rounds, secrets and sign-ins, and it runs them.
Every other computer or phone is a device: a window onto the home. Nothing is copied between devices, so nothing has to
be synced. A Mac or PC with GucciBot on it is its own home until the user joins it to another.

This page is what the parts agree on. Change it in the same pull request as the code when one of them has to differ.

## Words

- **Home:** the engine in `rust/home`, wherever it runs: inside the desktop app, or as `guccibot-server` on a VM.
- **Device:** something the user looks at. The desktop app is a device of its own home, over no network at all.
- **Seat:** what the home keeps for one device: the open chat, the drafts, the call, whether the user is looking, and
  how they like things there.
- **Link:** the encrypted connection between a device and a home.
- **Relay:** a small server that passes a link along when a device can't reach the home itself. It can't read it.

## Who owns what

| The home | The seat | The device |
| --- | --- | --- |
| Bots, groups, icons, models, rules, rounds | Which chat is open, and the glance during a call | Microphone, speakers, speech models |
| Every chat's lines, its turn and what it does now | Unsent text and pictures, and whom they're for | The hotkey, tray and launch at login themselves |
| Messages waiting for a turn to end | The call and what's being said in it | Which homes it knows, and its own key |
| Questions, approvals, secrets asked for, mail cards | Its own problem line | |
| Unseen news and alerts, how fast bots talk | Whether the user is looking | |
| | Theme, app icon, hotkey, tray, pause, speaking up, keeping the microphone ready | |

- A bot has one conversation and at most one turn at a time, whoever started it. Two devices with the same chat open see
  the same lines grow. A message from the second one waits its turn, like any message sent during a reply.
- Two devices can talk to two bots at once.
- A question, approval or secret is answered once. The first answer wins, and the card goes away on every device.
- A bot's news is seen once any device shows its chat while the user looks at it.
- A reply is only spoken on the device it was asked from. News is spoken in the calls with its bot.
- What a bot asks a yes for, such as a new rule or deleting a bot, is asked per bot. So two devices with two bots can
  each have such a question open.
- Stop, Steer and the queue work on the bot's turn, from any device with its chat open. Hanging up, muting, dictating and
  opening another chat leave a turn alone that another device waits for or sees.
- Trouble with something a device asked for shows there. Trouble nobody asked for shows where that bot's chat is open, or
  else everywhere.

## The engine, for whoever holds it

`rust/home` offers this to the desktop app, to the server and to the link. Names may move a little, the shape may not.

```rust
/// The bots, wherever they run. Cheap to clone.
pub struct Home;
impl Home {
    /// Wakes the bots up. Whoever sits down first sees `notice`.
    pub fn start(setup: Setup, notice: Option<&str>) -> Home;
    /// Has a device sit down. The same id gets the seat it had, with its open chat and drafts.
    pub fn sit(&self, device: DeviceId, senses: Senses, tell: impl Fn(Change) + Send + Sync + 'static) -> Seat;
    /// Ends the bots' programs and then tells every seat `Change::Quit`.
    pub fn quit(&self);
}
pub enum DeviceId {
    /// The computer that the home is on.
    Home,
    /// Another one, by the id that the home knows it by.
    Linked(String),
}
/// The bots as one device has them: `view()`, `act()`, `attach()`, `image()`, `icon()`, `answer_secret()`, …
pub struct Seat;
```

- A `Seat`'s `View` serializes to the JSON that the page reads today, so the page doesn't know where the home is.
- The device leaves with the last clone of its `Seat`. That ends its call and what it dictates or records. Its bot's turn
  and queue go on, and its open chat and drafts are there when it comes back. When the same id sits down while it's
  still there, the new `Seat` takes over, and dropping the old one does nothing.
- `Senses` is all that the home gets from a device: its microphone and speakers, voice and ears, hotkey, clipboard and
  launch at login. `Senses::none()` is for a device that only shows the chats and types.
- `Setup` is only about the computer that the home is on.
- `sit` waits for the first view, a moment at most. Nothing else waits.
- Dropping every `Home` and `Seat` ends the engine. A server keeps its `Home`.

What a linked device has open and how its user likes things is in `settings.json` under `seats`, by its id. The home's own
device keeps the keys it always had, so an older GucciBot still finds them, and it leaves `seats` as it is. Drafts and
queues don't outlive the home, as before.

Still to come here: words that a device heard itself, and words for it to say. `Senses` has sound go in and out, which is
right for the desktop app only.

## The link

`rust/link` (`guccibot-link`) carries messages between one device and one home. It knows nothing of bots.

- Each side has a lasting X25519 key. The home keeps a list of the devices it let in. Removing one ends its link.
- **Joining.** The home shows a code of 8 characters without look-alikes, good once and for 5 minutes, and at most 5
  tries. Both sides run a password-authenticated key exchange with it (SPAKE2), so neither the relay nor anyone who
  records it can guess the code afterwards. Its result is the pre-shared key of a Noise `XXpsk3` handshake, where they
  learn each other's lasting keys and names. A QR code holds the same thing as a `guccibot://join/…` link.
- **After that** every link is Noise `KK` with the keys they know. Messages are JSON, or bytes for pictures and sound.
- **Ways there.** The device tries the home's addresses on the local network and the relay at once, and uses the first
  that finishes a handshake. It comes back by itself after sleep or a lost network.
- **The relay** (`relay/`, a Cloudflare Worker with Durable Objects, so it costs nothing to run) only lets the holder of
  a home's key take that home's place, limits tries and sizes, and keeps no messages. Its address is in one place in
  `rust/link`, and the user can give another.

```rust
/// Both ends, once joined. Dropping it hangs up.
pub struct Link { /* send, receive, who, route */ }
pub enum Frame { Json(serde_json::Value), Bytes { id: u64, what: String, data: Vec<u8> } }
```

### What goes over it

From the device: `{"hello": {"version": 1, "app": "0.9.9", "name": "…", "platform": "mac|windows|linux|ios|android"}}`,
then `{"act": Act}` as the page sends it, and `{"ask": {"id": 7, "what": "notes", …}}` for what has an answer.

From the home: `{"welcome": {"version": 1, "home": "…"}}`, `{"view": {"rev": 1, "all": View}}`, then
`{"view": {"rev": 2, "from": 1, "patch": […]}}` as a JSON Patch. A device that misses one asks for all of it again. Then
`{"answer": {"id": 7, "ok": …}}` or `{"answer": {"id": 7, "problem": "…"}}`, `{"open": "https://…"}`, `"front"` and
`"alert"`.

A device with another `version` is told in plain words which of the two to update.

Speech stays on the device. It sends the words it heard, and gets the words to say. No sound goes to the home.

## What the page is told

Which home a device looks at isn't the home's business, so it's no part of `View`. The app sends it as the event `homes`,
and answers the command `homes` with the same:

```jsonc
{
  "current": "this",            // or the id of one in `list`
  "list": [{ "id": "…", "name": "Cameron's MacBook", "kind": "mac",   // mac, windows, linux
             "standing": { "is": "connected", "route": "local" } }],  // or "relay"
             // { "is": "connecting" }, { "is": "offline", "since": "…" }, { "is": "refused", "why": "…" }
  "here": {                      // this computer as a home
    "name": "…", "isShared": false, "problem": null,
    "invite": null,              // { "code": "7KQ4-M2XP", "qr": "<svg…>", "until": "…" }
    "devices": [{ "id": "…", "name": "…", "platform": "ios", "isOn": true, "lastSeen": "…" }]
  },
  "joining": null                // { "is": "asking" }, { "is": "joined", "id": "…" }, { "is": "failed", "why": "…" }
}
```

Commands: `homes`, `invite_device`, `cancel_invite`, `join_home { code }`, `use_home { id }`, `forget_home { id }`,
`rename_here { name }`, `remove_device { id }`, `share_here { on }`.
