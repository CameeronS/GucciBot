# Homes and devices

One computer is the home. It owns the bots, their chats, their rules, rounds, secrets and sign-ins, and it runs them.
Every other computer or phone is a device: a window onto the home. Nothing is copied between devices, so nothing has to
be synced. A Mac or PC with GucciBot on it is its own home until the user joins it to another.

This page is what the parts agree on. Change it in the same pull request as the code when one of them has to differ.

## Words

- **Home:** the engine in `rust/home`, wherever it runs: inside the desktop app, or as `guccibot-server` on a VM.
- **Device:** something the user looks at. The desktop app is a device of its own home, over no network at all.
- **Seat:** what the home keeps for one device: the open chat, the drafts, the call, whether the user is looking.
- **Link:** the encrypted connection between a device and a home.
- **Relay:** a small server that passes a link along when a device can't reach the home itself. It can't read it.

## Who owns what

| The home | The seat | The device |
| --- | --- | --- |
| Bots, groups, icons, models, rules, rounds | Which chat is open, and the glance during a call | Hotkey, tray, launch at login, theme, app icon |
| Every chat's lines, its turn and what it does now | Unsent text and pictures, and whom they're for | Microphone, speakers, speech models |
| Messages waiting for a turn to end | The call and what's being said in it | Which homes it knows, and its own key |
| Questions, approvals, secrets asked for, mail cards | Its own problem line | |
| Unseen news and alerts | Whether the user is looking | |

- A bot has one conversation and at most one turn at a time, whoever started it. Two devices with the same chat open see
  the same lines grow. A message from the second one waits its turn, like any message sent during a reply.
- Two devices can talk to two bots at once.
- A question, approval or secret is answered once. The first answer wins, and the card goes away on every device.
- A bot's news is seen once any device shows its chat while the user looks at it.
- A reply is only spoken on the device it was asked from.

## The engine, for whoever holds it

`rust/home` offers this to the desktop app, to the server and to the link. Names may move a little, the shape may not.

```rust
/// The bots, wherever they run. Cheap to clone.
pub struct Home;
impl Home {
    pub fn start(setup: Setup, notice: Option<&str>) -> Home;
    /// Opens a device's seat. The same id gets the seat it had, with its open chat and drafts.
    pub fn sit(&self, device: DeviceId, senses: Senses, tell: impl Fn(Change) + Send + Sync + 'static) -> Seat;
}
/// What `Bot` is today, for one device: `view()`, `act()`, `attach()`, `image()`, `icon()`, `answer_secret()`, …
pub struct Seat;
```

A `Seat`'s `View` serializes to the JSON that the page reads today, so the page doesn't know where the home is.

## The link

`rust/link` (`guccibot-link`) carries messages between one device and one home. It knows nothing of bots.

- Each side has a lasting X25519 key, and a home also an Ed25519 key for the relay. The home keeps a list of the devices
  it let in. Removing one ends its link at once, and the device is told. The holder saves the keys and the list.
- **Joining.** The home shows a code of 8 characters without look-alikes, good once and for 5 minutes, and at most 5
  tries. Both sides run a password-authenticated key exchange with it (SPAKE2), so neither the relay nor anyone who
  records it can guess the code afterwards. Its result is the pre-shared key of a Noise `XXpsk0+psk3` handshake, where
  they learn each other's lasting keys and names. With `psk3` alone, someone without the code would get the home's
  lasting key first and fail after. `psk0` makes the first message fail already.
- **The code has two parts.** The first 3 characters name the room where both meet at the relay. They're no secret. The
  other 5 are one of 33,554,432. A hash of the whole code would give it away, as all codes can be tried in minutes. So
  the relay itself, or anyone else, can only try to join, and 5 tries are a chance of 1 in 6.7 million for each code
  that's shown. A relay that wants to pass for the home gets one more try each time the user types a code.
- **A QR code** holds a `guccibot://join/…` link with the code, the home's addresses on its networks and its relay. So it
  also works without a relay, on the same network, and a typed code doesn't. Any website can open such a link, so the
  app asks before it joins with one that the user didn't scan or paste.
- **After that** every link is Noise `KK` with the keys they know. Messages are JSON, or bytes for pictures and sound, of
  up to 16 MB. Nobody can tell from outside which device it is.
- **Ways there.** The device tries the home's addresses on the local network and the relay at once, and uses the first
  that finishes a handshake. It comes back by itself after sleep or a lost network, at once when the app says that
  something changed (`wake`), and moves to the local way within 30 seconds of when that works. Each move is a new
  `Link`: say hello again. What was sent on the one before still arrives, unless that takes longer than 5 seconds.
- **The home's port** is picked at random at its first start, and kept, so devices find it after a restart without a
  relay. It says nothing to anyone without a key or the code.
- **The relay** (`relay/`, a Cloudflare Worker with Durable Objects, so it costs nothing to run) only lets the holder of
  a home's key take that home's place, limits tries and sizes, and keeps no messages. Its address is in one place in
  `rust/link`, and the user can give another. It knows which addresses talk to which home, when and how much.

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

What the page counts on:

- **No home of its own.** On a phone `here` is `null`. Then `current` is `null` until a home is joined.
- **`view` can be `null`.** The command `view` answers `null` while the device has nothing from the current home yet, and
  the page says which home it's waiting for. The page asks for `view` again each time `current` changes.
- **`connected` comes last.** It's only told after the `view` that the home sent on this connection. The page then sends
  the draft that was typed meanwhile, as `type`, and the message that waited, as `submit`.
- **`refused`** can say what helps: `{ "is": "refused", "why": "…", "fix": "join" }`, or `"updateHere"` or `"updateHome"`
  for a different `version`. `why` is a whole sentence for the user. Without `fix` the page only shows `why`.
- **Joining.** `join_home` takes `7KQ4-M2XP`, or a whole `guccibot://join/…` link when there's more than a code in it. The
  page tidies up what was typed. Each try starts with `asking`, also after a failed one. It only joins: the page then sends
  `use_home`. How it ended stays in `joining` until the next try.
- **`use_home { "id": "this" }`** goes back to this computer. Forgetting the current home does the same.
- **An invite** goes back to `null` when it was used, cancelled, tried too often or too old. The page sends `share_here`
  before `invite_device` when this computer isn't shared yet.
- Times are ISO 8601. A command that fails does so with a sentence for the user.

The line to paste on a server is `serverLine` in `rust/app/ui/first-start.js`, the same as in home-server.md. It ends by
showing a code like the one of an invite.
