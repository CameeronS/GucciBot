# Homes and devices

One computer is the home. It owns the bots, their chats, their rules, rounds, secrets and sign-ins, and it runs them.
Every other computer is a device: a window onto the home. Nothing is copied between devices, so nothing has to be
synced. A Mac or PC with GucciBot on it is its own home until the user joins it to another.

Up to 0.9.8, computers copied each other's bots instead. Those copies stay where they are, and each says which computer its own
chat is on, so that the user can join that one. [The developer README](../rust/README.md#bots-that-were-copies) has the rules.

This page is what the parts agree on. Change it in the same pull request as the code when one of them has to differ.

## Words

- **Home:** the engine in `rust/home`, wherever it runs: inside the desktop app, or as `guccibot-server` on a VM.
- **Device:** something the user looks at. The desktop app is a device of its own home, over no network at all.
- **Seat:** what the home keeps for one device: the open chat, the drafts, the call, whether the user is looking, and
  how they like things there.
- **Link:** the encrypted connection between a device and a home.
- **Relay:** a small server that passes a link along when a device can't reach the home itself. It can't read it.
- **Account:** an email address and a list of homes, so that a new device finds them. Optional, and it opens none of them.
- **Ask:** a signed-in device's request to a home to show a code.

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
  the same lines grow. A message from the second one waits its turn, like any message sent during a reply. When its turn
  comes while whoever sent it talks to the bot, it waits until the bot has answered what they say.
- Two devices can talk to two bots at once.
- A question, approval or secret is answered once. The first answer wins, and the card goes away on every device. Each has
  an `id` that's never used again, and the answer names it. So an answer that comes late never counts for what the bot asks
  next. Typed words can answer what the bot asked when they were sent (`asked` in the view, in `submit` and in `steer`).
  Spoken words can answer what was last asked aloud on that device, or what it showed when the user began to talk.
- A bot's news is seen once any device shows its chat while the user looks at it.
- A reply is only spoken on the device it was asked from. Once its user went on to another bot, it's only shown, also when
  someone else is in a call with the bot that replies. Whoever answers a bot's card has asked for what comes of it. News is
  spoken in the calls with its bot.
- What a bot has yet to hear, such as the user's answer on a card, reaches it once, however many devices have its chat
  open and also once none has. If the user talks over the reply before it makes a sound, it comes up again on that
  device, but never while they still talk there.
- What a bot asks a yes for, such as a new rule or deleting a bot, is asked per bot. So are secrets and changes to Notion.
  Two devices with two bots can each have one open. When a bot asks for several secrets, their cards come one after the
  other. Only a question with answers to pick from is one at a time for all bots, and a second one is refused.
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
    /// Forgets what the devices had that aren't among these any more.
    pub fn keep_only(&self, devices: Vec<String>);
    /// How the bots are, for a server, which has no window to see it in.
    pub async fn status(&self) -> Option<Status>;
    /// Ends the bots' programs and then tells every seat `Change::Quit`. It can be waited for.
    pub fn quit(&self) -> impl Future<Output = ()>;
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
- A device on another computer hears and speaks by itself, and only words go to its seat and back. It sits down with
  `Senses::none()`. `Seat::speech(say)` then connects its sound, see [Talking](#talking).
- `Setup` is only about the computer that the home is on.
- `sit` waits for the first view, a moment at most. Nothing else waits.
- Dropping every `Home` and `Seat` ends the engine. A server keeps its `Home`.

What a linked device has open and how its user likes things is in `settings.json` under `seats`, by its id. The home's own
device keeps the keys it always had, so an older GucciBot still finds them, and it leaves `seats` as it is. The entry of a
device goes when it's removed. Drafts and queues don't outlive the home, as before.

What handles sound is apart from what decides. `rust/home/src/speech.rs` is the line between the two. Below it are the
microphone, the turns in a call, the ears, the voice, the speakers and ElevenLabs, and none of it knows a bot. Above it,
the seat decides what the words mean, when to answer and when to stop. An `Order` goes down and a `Report` comes up, both
at the level of words. The desktop app has nothing in between.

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
- **The link** `guccibot://join/…` has the code, the home's addresses on its networks and its relay. The user copies it
  there and pastes it here. So it also works without a relay or the internet, on the same network, and a typed code
  doesn't. Any website can open such a link, so the app asks before it joins with one that the user didn't paste.
- **After that** every link is Noise `KK` with the keys they know. Messages are JSON, or bytes for pictures and files, of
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

### The account

Someone who signs in on a new device sees their homes there, without a code yet. The account is in the same Worker as
the relay, and `rust/link/src/account.rs` is the client for it.

- **It opens nothing.** Whoever runs the account server, breaks into it or reads the user's mail could sign in a device
  of their own. So all that signing in gives is the list of homes, and a way to ask one of them. The home, and every
  device that joined it, then shows "… wants to join" with an ordinary code. The user types it on the new device, which
  joins exactly as above. The server passes the question on, and neither the code nor a word about it goes through it.
- **What it keeps:** the address, each home's id, name, kind and relay, and each signed-in device's name, platform and
  when it was last used. No chats and no keys. Its tokens and the codes it mails are random and only kept as hashes.
- **Signing in:** a code of 6 digits comes by mail. It's good once, for 10 minutes and 5 tries, and only on the device
  that asked for it. The answer is the same whether there's an account or not.
- **A home listens** only for the account it was added to. Adding it takes a ticket from a signed-in device, good once,
  and the home's signature. The home itself also counts the asks (5 an hour) and keeps whom the user blocked, since it
  doesn't trust the server with either. A block is on one sign-in. Someone who reads the user's mail can sign in again
  and ask again, but still doesn't get the code.
- **Signing out** ends a device's token at once, from any signed-in device. **Deleting** the account ends all of them and
  removes all of it. Neither ends a link: devices that joined a home stay joined until they're removed there.
- **Whoever holds it** saves an `Account` (a device) and a `Membership` (a home) with the other secrets.

### What goes over it

`rust/homes` (`guccibot-homes`) speaks this on both sides. The computer with the bots is a `Host`. Whatever shows the
pages keeps `Homes`. The desktop app has both, a server only the first.

It knows the bots only by its traits `Engine` and `Seat`. `rust/home/src/engine.rs` implements them for the real `Home`,
and the app and the server both use that.

From the device:

```jsonc
{ "hello": { "version": 1, "app": "0.9.9", "name": "…", "platform": "mac",    // windows, linux, other
             "run": 1234, "sits": true } }
{ "act": { "id": 8, "with": { "do": "submit", … } } }           // an `Act`, as the page sends it
{ "ask": { "id": 9, "what": "bot_notes", "with": { … } } }      // what has an answer, with the page's arguments
{ "saw": 12 }                                                   // the last view it has
"again"                                                         // a patch didn't fit: it needs the whole view
{ "voice": { "talk": 1, "n": 0, "with": … } }                   // see Talking, also for the next one
{ "over": 1 }
```

A file is a frame of bytes with its own `id`, and `{ "what": "paste_image", "name": "cat.png", "with": { … } }` as text in
front. It has a name and never a path. A skill is named after its folder, so `import_skill` has that as `name` in `with`.

From the home:

```jsonc
{ "welcome": { "version": 1, "home": "…", "knows": true } }
{ "view": { "rev": 1, "all": View } }
{ "view": { "rev": 2, "from": 1, "patch": […] } }               // a JSON Patch, or `all` again when that's smaller
{ "answer": { "id": 9, "ok": … } }                              // or "problem": "…", also for acts and files
{ "home": { "invite": null, "devices": […], "asks": […] } }     // the home itself, as in `here` and `asks` below
{ "open": "https://…" }                                         // for the user's browser
{ "copy": "…" }                                                 // for the user's clipboard, after `exportBundle`
"front"
"alert"
{ "voice": { "talk": 1, "n": 0, "with": … } }
{ "over": 1 }
```

The answer to `image` and `icon` is a frame of bytes with the ask's `id` and the picture's type in front.

- **Hello** is said on every new link, and again when the user goes to this home or leaves it. A device stays connected to
  every home it knows, so that `standing` is true for each. Only where it `sits` does it have a seat and get views.
- **`version`** is read before anything else in `hello` and `welcome`, so that the rest can change. A device that finds
  another one tells which of the two to update. It keeps the link, and goes on by itself after the update.
- **Views** go out at most 30 times a second, and at most 4 are on their way without a `saw`. A slow device so gets the
  newest view, not all of them.
- **What a device can ask for** is one table in code, `TABLE` in `rust/homes/src/table.rs`. A home refuses the rest before
  the bots hear of it, whatever the device is. A test compares the table with the acts in `rust/home`, the commands of
  the app and what the pages call, so a new command fails the test until someone decides where it goes.
- **`turn`** in a view is the number of what the bot does now, or of what goes on at this device alone, such as a voice
  it tries. No other turn gets the same one while the home runs. What's about this moment names it: `stop { bot, turn }`,
  `steer { bot, id, turn }` for a message that waits, and `submit` for one that's to go into the reply. It can arrive a turn
  too late, after the link broke. The home then leaves the other turn alone, and the message waits for its turn like any
  other.
- **`submit { bot, text, revision, turn }`** carries the message itself. The home can lack the user's last edit, and never
  sends an older draft in its place. `revision` is that of the draft in the view that the user saw. Once the draft has
  another one, the message has gone out already, so pressing Enter twice on a slow link sends it once.
- **A frame can have 16 MB**, and a picture or file 15 MB. What's bigger fails at once with a sentence, also while the
  home is out of reach. So does an answer of the home, and `exportBundle`. A view that's too big has only the start of its
  longest texts, each with a sentence that says so. The draft in it is whole or empty, and then `draft.problem` says why.
- **Only so much waits**, on both sides, however slow the link is or whatever the other side does:
  - A device has up to 48 MB of acts, asks and files open. What doesn't fit any more fails at once with "That's too much at
    once. Wait a moment and try again.". The home counts the same for itself, and does up to 64 things for a device at
    once. An act counts until the bots have done it.
  - While the home has yet to answer an edit of a draft, only the last one after it waits, and a newer one takes its
    place. The older one is answered as if it had arrived. Whatever else the user does goes after the last edit.
  - The home doesn't listen on a link while more than 32 MB wait for it, and sends no views then. It hangs up at 80 MB. The
    device connects again, and gets what it missed as after any lost connection.
  - A device has up to 3 links at a time. The oldest ends when it opens another.
  - Of the answers that may have to be given again, the home keeps the last 256, and up to 16 MB of them.

#### When the connection breaks

`run` is a random number for as long as the device's app runs, and it counts its acts, asks and files in one row from
there. The home remembers the row, so it never begins one twice, and gives the answer again when it was lost. When it
doesn't have that answer any more, the device gets the sentence that says to look whether it worked. After a restart it
doesn't remember (`knows` is `false`).

| What | While the home is out of reach | Sent, but no answer came |
| --- | --- | --- |
| Most acts, asks that change something, files | Waits up to 10 seconds, then fails and was not done | The same answer after connecting again. If the home restarted, or it takes over 10 seconds, it fails with a sentence that says to look whether it worked |
| Asks that only read, pictures | Waits up to 10 seconds, then fails | Asked again |
| `stop` | Fails at once: later there's nothing left to stop | As the first. The reply it was for can be over by then, and it does nothing to another |
| `look` | Only the last one counts. Each connection begins with it, and it never fails | Told again |
| Acts to talk, such as `startCall` | Fails at once, and the microphone stays closed | They have no answer from the home. The call or recording ends on both sides |

Nothing is lost silently, as each has an answer or a problem. Messages that wait longer than 10 seconds are the page's to
keep: it sends them once it's `connected`.

#### What a joined device can't do

The page gets a sentence that says so. It doesn't let it come to that: the button is off, and next to it is which computer
to use. Letting bots send or add with Outlook signs in once more, so that choice (`chooseMailAccess` with `write`) is off
too.

| Left out | Why |
| --- | --- |
| `connect`, `connectOutlook`, `reconnectMail`, `pick_gmail_client`, and `notion_connect` for all of Notion | The sign-in page comes back to 127.0.0.1, which has to be the computer with the bots |
| `pick_bot_folder` | The folder is on the home. Typing its path works (`addBotFolder`) |

These stay on the device, which has its own: windows and menus, updates, the hotkey, the tray, launch at login, theme and
app icon, the clipboard, file dialogs, the microphone, speech and the ElevenLabs key. The `View` of a home has fields for
some of them (`theme`, `appIcon`, `shortcut`, `launchAtLogin`, `showsInTray`, `keepsReady`, `hasHotkey`, `hasMicrophone`),
and the app puts its own values there before the page gets it.

#### Talking

The user can hold the hotkey, dictate and have a call on a joined device, as on the home itself. No sound goes over the
link. The device sends the words it heard, and gets the words to say.

- **The user opens the microphone, and nothing else does.** These acts are `Way::Voice` in `TABLE`: `talk`,
  `sendRecording`, `cancelRecording`, `startDictation`, `finishDictation`, `cancelDictation`, `startCall`, `hangUp` and
  `toggleMute`. The device does them at once and then tells the home. The home has no message that opens a microphone,
  and it refuses these when they come as an `act`. When it can't use a recording, it has the device close it again.
- **The bot goes quiet on the device.** When the user talks over it or presses the key, the device stops at once and
  tells the home how much was heard.
- **Voices are the device's own**, and so are the models and the ElevenLabs key. The home names the bot's voice. A
  device without that voice uses the one that sounds most like it, and doesn't mention it. `previewVoice` is an ordinary
  act, and the home then has the device say something.
- **How loud it is** and the sound of being heard don't leave the device. Its app shows and plays them itself.

`rust/homes` carries this, and doesn't look at the words:

```rust
/// What the app gives to `Homes` as `HomesSetup::sound`. `JoinedSound` in `rust/home` is one.
pub trait Sound { fn begin(&self, say: Say) -> Box<dyn Talk>; }
pub trait Talk {
    fn hear(&self, word: Value);                 // from the home
    fn act(&self, act: Value) -> Outcome<()>;    // one of the acts above
}
/// What the engine's `Seat` has for it. `None` where the bots can't talk.
/// What it returns takes the device's messages. When it doesn't take one, the talk is over.
fn speech(&self, say: Say) -> Option<Hears>;
```

A talk begins each time the device is connected to the home it uses, and the device picks its number. In a talk each
side counts its messages from 0. The first one from each side is empty (`"with": null`) and says that it's there. Until
the home's arrives, the acts fail with a sentence.

When the device moves to another link, messages can come on both for a while, so each side puts them back in order. After
each `hello` in a talk both send an empty message, which shows a gap if there is one. A message is lost when an earlier
one is missing and no older link is left that could bring it. Whoever finds that says `over`, and the device begins
another talk. The home does the same when more than 4 MB of words wait for the bots, which nobody can say. A talk also ends when the device loses its last link, goes to another home or restarts. When a talk ends,
so do the call, the recording and what's being said, on both sides. The device shows the last view without them until the
home sends another. A link that breaks is noticed at once, and one that goes silent within 18 seconds.

What the device says, in `with`:

| Word | Meaning |
| --- | --- |
| `{ "began": { "take": 1, "to": "talk", "asked": null } }` | The microphone is open for this: `talk`, `dictation` or `call`. The device counts its takes, and later words name theirs. `asked` is the id of what the bot asked by then, as far as the device knows |
| `{ "muted": 2 }`, `{ "unmuted": 3 }` | The call goes on under this number |
| `"hungUp"`, `"cutIn"` | The user hung up, or pressed the key in a call so that the bot stops |
| `{ "listening": 1 }` | The microphone of a call works |
| `{ "makingOut": 1 }`, `{ "goesOn": 1 }`, `{ "locked": 1 }`, `{ "dropped": 1 }` | The words come next, or they went on after all, or two taps keep it open, or nobody wants the words after a tap or Escape |
| `{ "soFar": [1, "…"] }`, `{ "words": [1, "…"] }` | The words of a dictation up to now, and all of them. In a call `words` is one turn |
| `{ "spokeUp": 1 }`, `{ "nobody": 1 }` | Someone talks in the call and means it, or it was nobody after all |
| `{ "aside": [1, "Yes."] }` | A turn in a call that wouldn't stop the bot, while the bot was at it as far as the device knows |
| `{ "quiet": 1 }`, `{ "failed": [1, "…"] }` | The call ended because nobody spoke for 5 minutes, or a take ended for this reason |
| `{ "spoken": { "got": 3, "made": 3, "heard": 2, "isTalking": true } }` | How many sentences of this talk it got, how many have all their sound, and how many were heard or are being said |
| `{ "gettingReady": "…" }`, `{ "voice": null }`, `{ "ears": null }`, `{ "microphone": true }`, `{ "ready": [] }` | What it loads, whether each works (or why not), and what is missing at the end |

What the home says:

| Word | Meaning |
| --- | --- |
| `"getReady"` | Load what's needed to hear and speak |
| `{ "say": { "words": "…", "voice": "Harper", "speed": 1.0, "manner": "usual", "after": 7 } }` | Say this next. `manner` can be `private` (not with ElevenLabs), `name` or `sample` |
| `"stopTalking"` | Go quiet, and forget the rest |
| `{ "stopListening": 1 }` | The home can't use this take, or no longer |
| `{ "now": { "stage": "speaking", "isAsked": false, "asked": null, "pause": "normal" } }` | What the turns in a call depend on, and the id of what the bot asks |

- **`after`** is how many messages of the device the home had heard when it said this. The device skips a sentence from
  before the user last cut in, and still counts it in `spoken`.
- **`aside`** is for a quick answer on a slow link. For one trip there and back after a question ends, the device doesn't
  know that it's the user's turn. A "yes" in that time could be an answer or a nod. The device first says how much was
  heard, and then the home decides. It takes the words as `words` when the bot was done, and ignores them when it wasn't.
- **Takes** keep late words apart. A `stopListening` for an earlier take does nothing, and neither do its words.
- A side that doesn't know a word ignores it.

#### In the desktop app

- `rust/app/src/bots.rs` is the only place that knows which home is in use. The pages' commands, the menus, the tray, the
  windows, notifications and pictures all go through it. It answers what's this computer's own itself and sends the rest
  to the home by `TABLE`. It compares the page's `at` with the home in use, once for all of them, and `Homes` does so again
  when it sends something, as the user can go elsewhere in between.
- This computer's own bots go on with their rounds and answers while the windows show another home.
- The computer only listens for devices once the user shares it. On Windows the firewall asks then, and the page says so
  before. A computer that was shared listens again when the app starts.
- `guccibot://join/…` links are registered by the app's bundle on a Mac and by its installer on Windows. The app that runs
  takes them as `offered`.
- It calls `wake` after sleep and when the network changes (`rust/app/src/waking.rs`).

#### Where it's kept

| | |
| --- | --- |
| `host.json`, next to `settings.json` | This computer as a home: its name, port and devices |
| `homes.json`, next to it | The homes this computer knows, which one is in use, and a move that isn't over |
| The secrets `host` and `homes`, with the other ones | Their keys and tokens. They're made with the first thing that's saved, so whoever never joins anything has none |

`GUCCIBOT_RELAY` gives another relay than the usual one. There is no usual one yet, so until then a typed code needs this,
and a link works on the same network.

## Moving the bots

The user can take all bots of the home in use to another one, from the Devices page. It never happens by itself. The
window that asks for it has to reach both homes, so it does the work: `rust/homes/src/homes/moving.rs` asks each home for
one step after the other, `rust/homes/src/moving.rs` has the steps, and `rust/home/src/bot/moving.rs` does them.

What goes is one text with every bot that lives in the old home: everything in its settings, its icon, notes, skills,
reports of rounds, archived chats and its chat as the user can read it now, whatever ran it. A chat in T3 Code is read
there. An agent's session only works on its own computer, so each bot gets a new conversation that is handed the old chat,
as when the user changes the agent. Secrets, sign-ins and the files in folders stay. Folders go as text, and the user reads
once which ones the new home doesn't have.

| Step | Home | What it does |
| --- | --- | --- |
| `look` | both | Says what would go, what the user has to add again, and why it can't be now |
| `pack` | old | Refuses while a bot, a round or a call is busy. Then holds the bots: nobody can talk to them and no round begins |
| `read`, `write` | old, new | Carry the text in pieces of 512 KB, up to 512 MB in all. The new home keeps them in `moving/<id>.part` |
| `save` | new | Checks size, hash and that it can read all of it, and writes it to the disk for good |
| `leave` | old | Checks that nothing about the bots changed, and gives them away in one save of its settings (`livesOn`) |
| `hasLeft` | old | Whether it did that |
| `open` | new | Lets the bots live there, in one save of its settings. Or it says that they never will |
| `end` | both | Tidies up. Without `moved` the bots live in the old home again |

**Why no bot can get lost, or live in both.**

- Until `save` is done the old home has changed nothing. Whatever fails before, the bots there go on, and the new home
  throws away what it got. The same goes for a stop by the user. A home that hears nothing for 5 minutes lets its bots go on.
- Between `leave` and `open` they live in neither, and both homes have all of it on the disk. The device noted the move in
  `homes.json` before `leave`. It asks both homes every 3 seconds until each has said how it ended, also after a restart.
- `leave` and `open` are one save each. A power cut leaves the settings from before or from after, and nothing else.
- When the new home says that they never will live there, such as with a full disk, it forgets the text first. Only then
  the old home takes its bots back.
- Each step can come twice, as an answer can get lost. The second time changes nothing and answers the same. Both homes
  remember the last 20 moves.
- A whole text waits in the new home for a week at least. If a later move clears it away, the new home says that they never
  will live there, and the bots go on in the old one.
- A round that was due while the bots were held runs once, right after, where they then live.

**Who is who there.** A bot has the same id everywhere. One that already lives in the new home stays as it is and isn't
added again. A copy there becomes the bot, which is how moving back works: its chat goes on with what happened meanwhile.
Every home has a first bot with the id `first`, so elsewhere it goes by an id of its own (`moves.firstAs`). The first bot of
a home gives way if nobody ever talked to it. A name that's taken gets a number, such as "Waffle 2".

**What it opens up.** `move_step` lets a joined device read the bots' chats and settings, and put bots there. It can do
both by talking to them already. A step has no path in it, only the id of the move, which has to be 32 hex digits.

`moving` is `null`, or how it goes, with `from` and `to` as `this` or an id in `list`:

```jsonc
{ "is": "packing" }
{ "is": "sending", "part": 0.4 }                          // of 1
{ "is": "finishing" }                                     // it can't be stopped any more
{ "is": "waiting", "why": "…" }                           // a home doesn't answer. It goes on by itself
{ "is": "done", "missing": ["/home/me/shop"] }            // the folders that aren't there
{ "is": "failed", "why": "…" }                            // nothing has changed
```

- **`look_at_move`** answers with `bots`, `staying` (only copies), `busy`, `secrets`, `services`, `partly` (whose chat in T3
  Code can't be read to the end now) and `otherClock` (rounds go by another time zone there). `move_bots` needs
  `partly: true` when the user moves without the rest.
- **`end_move`** stops it while it's `packing` or `sending`, and clears away how it ended. Later it fails.
- When it's `done`, the window goes to the new home if it still showed the old one.
- **Forgetting a home** in a move fails while it can be reached. When it's gone for good and the bots were going there from
  this computer, they live here again. If they did arrive, they now live in both, and the page says so before.

What still can go wrong: if the device that does the moving is gone for good between `leave` and `open`, the bots are copies
in the old home and saved, but not opened, in the new one. Their chats can be read in the old one.

## What the page is told

Which home a device looks at isn't the home's business, so it's no part of `View`. The app sends it as the event `homes`,
and answers the command `homes` with the same:

```jsonc
{
  "current": "this",            // or the id of one in `list`
  "list": [{ "id": "…", "name": "Cameron's MacBook", "kind": "mac",   // mac, windows, linux
             "standing": { "is": "connected", "route": "local" } }],  // or "relay"
             // { "is": "connecting" }, { "is": "offline", "since": "…" }, { "is": "refused", "why": "…" }
             // While it's connected also "invite" and "devices", as in `here`. Otherwise they're null.
  "here": {                      // this computer as a home
    "id": "…",                   // its home id, the same kind as in `list` and `account.homes`
    "name": "…", "isShared": false, "problem": null,
    "invite": null,              // { "code": "7KQ4-M2XP", "link": "guccibot://join/…", "until": "…" }
    "devices": [{ "id": "…", "name": "…", "platform": "windows", "isOn": true, "lastSeen": "…" }]
  },
  "joining": null,               // { "is": "asking" }, { "is": "joined", "id": "…" }, { "is": "failed", "why": "…" }
  "offered": null,               // a "guccibot://join/…" link that something outside GucciBot opened
  "account": null,               // see below
  "moving": null,                // see "Moving the bots"
  "asks": []                     // who wants to join the home in use, or this computer:
             // { "id": "…", "home": "this", "name": "…", "platform": "windows", "at": "…", "code": "R8TW-3HNC", "until": "…" }
}
```

`account` is one of these:

```jsonc
null                                                      // no way to sign in: nothing on the page mentions it
{ "is": "out" }
{ "is": "code", "email": "…", "until": "…" }              // a code was mailed, and is good until then
{ "is": "in", "email": "…",
  "homes": [{ "id": "…", "name": "…", "kind": "mac", "isOn": true }],
  "devices": [{ "id": "…", "name": "…", "platform": "windows", "isThis": false, "lastSeen": "…" }],
  "asked": null }                                         // { "home": "…", "is": "waiting", "isOn": true }
                                                          // or "shown", "declined", "over"
```

Commands: `homes`, `invite_device`, `cancel_invite`, `join_home { code }`, `use_home { id }`, `forget_home { id }`,
`rename_here { name }`, `remove_device { id }`, `share_here { on }`.

For moving the bots: `look_at_move { from, to }`, `move_bots { from, to, partly }`, `end_move`.

For the account: `send_code { email }`, `enter_code { code }`, `cancel_sign_in`, `sign_out`, `delete_account`,
`end_sign_in { id }` (another device's), `add_home { id }`, `drop_home { id }`, `ask_home { id }`, `cancel_ask`. For who
asks: `turn_down { id }`, `block_ask { id }`.

What the page counts on:

- **Only a window.** On a computer that uses another home while `hasMicrophone` is `false`, the page has no call or
  dictation buttons, and no settings for the hotkey and the microphone.
- **`isThis`** marks the device itself in the `devices` of a home it joined, so the page warns before the user removes it.
- **`view` can be `null`.** The command `view` answers `null` while the device has nothing from the current home yet, and
  the page says which home it's waiting for. The page asks for `view` again each time `current` changes.
- **`at` says whose bots.** Each view has the home it's from as `at`, the same as `current`. The page sends that back as
  `at` with every command: the home the user saw when they did it. The first bot has the same id on every computer, so an
  act that came too late would find one everywhere. The app does nothing with an act, a question or a file for the bots of
  another home than the one in use, or without `at`, and says so to the user.
- **`connected` comes last.** It's only told after the `view` that the home sent on this connection. The page then sends
  the draft that was typed meanwhile, as `type`, and the message that waited, as `submit`. A home that started again isn't
  ready at once, so the message goes on waiting until the view says `canSubmit`.
- **What waits belongs to one bot in one home.** The page keeps what was typed and what waits by both. It outlives a look at
  another bot or another home, and only goes out while the page shows that chat again and the home can take it.
- **A server that nobody has set up** has the phase `choosing`. The page then asks for the provider on the first device that
  joins, also when that device was at its own first start.
- **`refused`** can say what helps: `{ "is": "refused", "why": "…", "fix": "join" }`, or `"updateHere"` or `"updateHome"`
  for a different `version`. `why` is a whole sentence for the user. Without `fix` the page only shows `why`.
- **Joining.** `join_home` takes `7KQ4-M2XP`, or a whole `guccibot://join/…` link when there's more than a code in it. The
  page tidies up what was typed. Each try starts with `asking`, also after a failed one. It only joins: the page then sends
  `use_home`. How it ended stays in `joining` until the next try. Where a typed code finds no home, `why` also says to
  copy the link there and paste it here.
- **`use_home { "id": "this" }`** goes back to this computer. Forgetting the current home does the same.
- **`offered`** only fills the field for the code. Any website can open such a link, so joining with it is up to the user.
  It's `null` again at the next `join_home`.
- **A home elsewhere.** `invite_device`, `cancel_invite` and `remove_device` take the `home` they're for, an id in `list`.
  Without it that's this computer.
- **An invite** goes back to `null` when it was used, cancelled, tried too often or too old. The page sends `share_here`
  before `invite_device` when this computer isn't shared yet.
- **Signing in.** `send_code` leads to `code`, and `enter_code` to `in`. A wrong code fails the command and stays in
  `code`. `cancel_sign_in` goes back to `out`. When the account says `SignedOut`, `account` is `out` again.
- **`add_home`** takes `here.id`, or the id of a joined home. The app gets the ticket. A joined home gets it over its
  link, as only the home itself can sign. The page sends `share_here` first when this computer isn't shared yet.
- **`asked`** stays while the device joins, also when a code was wrong. It's `null` again after `cancel_ask`, or when
  `use_home` goes to that home. The app then also withdraws the ask. While it's set, `join_home` looks for the code at
  the relay that the account has for that home.
- **An ask** leaves `asks` when the device joined, when it was turned down, blocked or withdrawn, or when its code ran
  out. `home` is `this` or an id in `list`. `code` and `until` are `null` for as long as the code is being made. The home
  makes one as for `invite_device`, without showing it as `here.invite`. An invite that's open already is used for the
  ask too, because a new one would end it.
- Without `account` or `asks` the page takes it as `null` and none.
- Times are ISO 8601. A command that fails does so with a sentence for the user.

The line to paste on a server is `serverLine` in `rust/app/ui/first-start.js`, the same as in home-server.md. It ends by
showing a code like the one of an invite.
