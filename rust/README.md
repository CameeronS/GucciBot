# GucciBot in Rust

GucciBot for Mac and Windows, and the one to use. `core` holds everything that has no sound or window: talking to
T3 Code, the bots and their messages, the sign-in. `home` runs the bots with it: their chats and Rounds, mail, Notion
and the Vault. It has no window either. `server` is that alone, for [a home on a VM](#a-home-without-a-screen).
`link` connects a device to a home on another computer, as [docs/homes.md](../docs/homes.md) says.
`app` is the app itself, made with Tauri. It has the windows, the microphone,
the speakers and the speech models, and hands `home` what the bots need of them. The app took over from
the Swift app in `Sources`: on a Mac it keeps its bots in the same folder and has the same identifier, and the
first time it starts it takes that app's settings from UserDefaults. It only reads them, so the Swift app still
works as before.

```sh
cargo test                                             # in this folder
./parity/record.sh && cargo test --test parity         # after the Swift logic changed
cargo run --example live -- /tmp/some-folder           # a short talk with the real T3 Code
cargo run -p guccibot-link --example link              # a home and a device that joins it
```

On Linux the tests of `link` run the relay too, which needs Node.js and once `npm ci` in `relay`.

`parity/record.sh` runs the Swift code over written and made-up cases and saves its answers in
`parity/golden.json`. Whatever then fails in Rust is what still has to be carried over.
`parity/swift-defaults.plist` holds settings as the Swift app saves them, for the tests of taking over from it.
After the Swift app saves something new, make it again from the top folder with
`GUCCIBOT_DEFAULTS=$PWD/rust/parity/swift-defaults.plist swift test --filter savedForTheRustApp`.

## The app

```sh
cargo run -p guccibot                                     # the real thing
cargo run -p guccibot -- --demo chat                      # one screen in a made-up state, without T3 Code
cargo run -p guccibot -- --try-line                       # records you for a moment and plays it back
cargo test -p guccibot real_ears -- --ignored --nocapture # a call with the real ears and voice, without a sound
cargo build --release -p guccibot                         # a small program, without the demos
./app/bundle.sh /tmp                                   # GucciBot.app, which can use the microphone (Mac)
./app/bundle.sh --dev /tmp                             # fast debug GucciBot.app (no LTO)
../scripts/dev-app.sh --open                           # fast debug build/GucciBot.app with shared Swift cache
../scripts/dev-ui.sh                                   # live UI reload over loopback HTTP (no Rust rebuild for ui/)
./app/look/look.sh /tmp/look                           # pictures of all demo screens, without opening them
node --test app/look/switch.test.mjs                   # the pages in Chrome or Edge: switching bots shows their chat
```

The demos are in `app/src/demo.rs`. `--demo settings` opens Settings in the main window and `--demo call` opens the call bar.
Their menus and windows work as usual. Only one GucciBot runs at a time: starting a second one brings the first
to the front.

`look.sh` can also compare the screens with the Swift ones. First draw those with
`swift run GucciBot --snapshot /tmp/swift`, then pass that folder and, if you like, the names of some screens:
`./app/look/look.sh /tmp/look /tmp/swift chat settings`.

- `src/main.rs` starts everything and has the commands the pages can call.
- `src/windows.rs` opens the main window and the call bar, and `src/menus.rs` builds the tray and the menu bar.
- `src/commands.rs` has the commands for the connections and the Vault.
- `src/voice` has the microphone and speakers, the speech models and their downloads. `src/senses.rs` is where the bots
  get them from.
- `../home/src/bot.rs` has the bots, as a `Home` where every device has a `Seat`. The app is one of those devices, on no
  other terms than the rest. `Setup` is all the bots get from the computer they run on, and `Senses` all they get from a
  device. `../home/src/bot/chat.rs` has what every bot has of its own, and `../home/src/bot/seats.rs` what every device
  has. See [Homes and devices](../docs/homes.md).
- `../home/src/view.rs` says what the pages show and what the user can do there, and `../home/src/voice.rs` what ears, a
  voice and a line are.
- `mac` has the only Swift: FluidAudio's speech to text as a few C functions.
- `ui` has the pages. They only get the permissions in `capabilities`.

On a Mac, building needs Xcode 26 or later, because `build.rs` also builds `mac`. The first time that takes a
minute or two and about 1 GB in the target folder. The app needs macOS 15.

## A home without a screen

`guccibot-server` runs the bots on Linux without the app. [docs/home-server.md](../docs/home-server.md) is for its users, and
[docs/homes.md](../docs/homes.md) says how devices and homes go together.

```sh
cargo build -p guccibot-server
HOME=/tmp/some-folder target/debug/guccibot-server run               # apart from your own bots
cargo test -p guccibot-server                                        # the real program with a stand-in `claude`
./server/build.sh /tmp/out                                           # as released, in a container of Ubuntu 22.04
GUCCIBOT_DOWNLOADS=http://127.0.0.1:8000 sh server/install-home.sh   # installs from a folder you serve
```

- `src/engine.rs` has every call to `home`, and `src/link.rs` is where joined devices come in.
- `src/run.rs` is the server, and `src/socket.rs` how the commands talk to it: a line of JSON each way, over a socket in
  GucciBot's folder.
- `src/service.rs` has systemd keep it running. `install-home.sh` only gets the program and checks it, then runs
  `guccibot-server set-up`, which does the rest.
- The secrets are in a file, see `../home/src/vault/store.rs`. Only the server says where, so everything else on Linux, such
  as the tests, keeps them in memory.
- It uses rustls, where the app uses the system's own. The features of `home` choose.

It logs to stderr, which `journalctl --user -u guccibot-server` shows, by the same rules as [the app](#logs).

## Logs

The app writes down what happens in `logs/guccibot.log` in its folder: `~/Library/Application Support/GucciBot` on a Mac
and `%APPDATA%\GucciBot` on Windows, or the `T3Bot` folder next to it on a computer that had the app under its old name.
**Settings → App → Logs** opens it. A full file becomes `guccibot.1.log`, and at most five are kept, 10 MB in all. In
them:

- every start, with the version and system, and every close with its cause. On a Mac that names the program that asked,
  such as "asked to quit by osascript (1763), started by zsh (1760), started by codex (1201)".
- every panic with its place and backtrace, also one the app recovers from, and errors in the pages.
- what the bots are doing, such as "Thinking", what the user clicked, every problem the user was shown, updates, and the
  `claude`, `codex`, and Antigravity programs as they start and end.

It leaves out messages, drafts, rules, jobs and keys. A problem the user was shown is there word for word, so it can name a
bot or a thread. Write to it with `log::info!`, `log::warn!` and `log::error!`, also from `core` and `home`, and keep to that.

While the app runs there's a `running.json` next to them, touched every minute. If it's still there at the next start, the
app didn't close by itself. The log then says when it was last alive and where macOS's crash report is, and the user
gets a notice. It doesn't count when the whole computer stopped. `app/src/journal.rs` has all this, and
`home/src/bot/trace.rs` what the bots add.

## Bots outside T3 Code

The app can also run the bots themselves without T3 Code. Each bot then has a Claude Code, Codex, or Antigravity
conversation that GucciBot runs, and the threads it starts are still ordinary T3 Code threads. `cargo test` tries it with a
made-up `claude`, `codex`, and `agy`. To try it with the real ones:

```sh
cargo test -p guccibot-home direct::live -- --ignored --nocapture --test-threads 1
```

It's the `direct` feature, which is on by default, also in the releases. To release without it, take it out of `default`
in `app/Cargo.toml`. The bots then go back to their conversations in T3 Code.

**Settings → Run bots with** chooses T3 Code, Claude Code, Codex, or Gemini (Antigravity).
A new install stops at the phase `choosing` until the user has picked one of them and a model for the first bot. Claude Code
and Codex are always in the list, with what's missing, and Antigravity and T3 Code only once they work. Settings from before
there was a choice mean T3 Code. Each bot has a conversation with each of them, and the user sees them as one. If the
one chosen is missing, signed out or too different, the app says so and, where the `t3` command is there, offers **Use T3
Code**.

**Sign in** has the agent do it: `claude auth login`, which opens the browser itself and can take a code from its page, or
`account/login/start` of Codex's app server, whose page GucciBot opens. The program runs until the user is done, cancels or
ten minutes have passed. The page and the code stay out of the settings and the logs.

The `t3` command is only needed while T3 Code runs the bots. Without it and without a connection, a bot that reaches for T3
Code's tools hears that it isn't set up and does the work itself.

- For Gemini, sign in to Antigravity in T3 Code. GucciBot uses the single Antigravity ACP profile in
  `$T3CODE_HOME/userdata/providers/antigravity`. The default T3 Code folder is `~/.t3`. If there is no
  profile, GucciBot uses the standalone CLI sign-in. Run `agy acp --login` to set that up.
  Set `GUCCIBOT_ANTIGRAVITY` to use a standalone executable and its own profile, including when T3 Code has multiple accounts. Select a Gemini model and thinking level in Bot Profile.
- GucciBot starts Antigravity with the terminal sandbox enabled and default customizations disabled via
  `--sandbox --include-default-customizations=false`. Antigravity controls which operations require a request.
  Review its permissions before scheduling tasks. GucciBot asks for each native request it receives unless
  you denied it or chose **Read-only**. ACP has no separate tool-free permission check here, so checks that
  need one fall back to a prompt. Antigravity can retain session history, including rounds.
- GucciBot shares only the current conversation's tools through an authenticated loopback HTTP endpoint.
  The endpoint closes with the session. To check a live account with Gemini Neon Medium, run
  `cargo test -p guccibot-core --test antigravity -- --ignored`. This uses your plan.
- It starts the `claude` or `codex` the user installed, with the login that already has. GucciBot never reads or
  keeps a login. `GUCCIBOT_CLAUDE` and `GUCCIBOT_CODEX` name other programs to use.
- It looks in the folders where they install themselves and on the PATH. An app opened from the Finder only gets macOS's own
  folders there, so GucciBot then asks the user's shell for the PATH it has in a terminal. One from npm needs that to run, too.
- A bot gets T3 Code's own tools, as T3 Code lists them for GucciBot. Its calls go over GucciBot's direct connection, so
  that has to be there, and the agent never gets the key to it. Threads start with their project's own model and
  permissions.
- A bot may use those tools and the web. When approval is required, the window shows the whole request with **Deny**,
  **Allow once** and, when available, **Always allow**. Answers are clicks only: a spoken yes couldn't say which command it's for.
- GucciBot checks requests against [local permissions](#local-permissions) and the bot's rules.
- In chat, **Deny** tells the agent not to try the same again, and the gate denies anything like it until the user writes to the
  bot again. **Always allow** saves the request's command by its program and subcommand, such as `git status`, or exactly
  as it is when it does more than one thing.
- GucciBot disables Codex's native shell. A bot can call `run_command` through GucciBot even when
  T3 Code is offline. The command runs on your computer, outside the provider's sandbox.
- Type `/` at the start of a chat message, or of any word in it, to pick a skill available to that bot. GucciBot sends
  the instructions of each skill you name with your message. The bot runs one at the start right away, and uses the
  others the way you ask. The chat shows only what you typed. Messages to threads, paths, and unknown commands
  go through unchanged. See [Skills and routines](#skills-and-routines).
- The conversations are kept in `direct` in the app's folder, and their programs end with the app. At most six run at
  once, and one that's idle for five minutes is closed until it's needed. A Claude Code
  takes about 215 MB, and a Codex under 100.
- With the user's next message after a switch, the bot hears what was said in its other conversations since it last did,
  up to 64 KB of it. In T3 Code that's at the end of the message, where its own chat shows it too. What T3 Code's part
  says is copied to `chats` in the app's folder, so it's there without T3 Code.
- Changing runners keeps the active chat. [Chat History](../docs/guide.md#manage-a-bots-chats) starts a separate chat
  for the same bot. GucciBot stores each archive and its optional continuity note together under `history`
  in the app's folder. These archives stay on this computer.
- The same bots on every computer needs T3 Code's route.

`core/src/direct.rs` says what an agent is. `direct/claude.rs`, `direct/codex.rs`, and `direct/antigravity.rs` run the agents.
`direct/threads.rs`
keeps the conversations for any agent, and `direct/tools.rs` passes on T3 Code's tools. `core/src/provider.rs` is what both routes
are to the bots, `core/src/handoff.rs` makes one chat of a bot's conversations, and `core/tests/providers.rs` holds both to the same rules.

## Who started a thread

A thread a bot starts has the bot's name in front of its title in T3 Code: "[Potato] Fix the login page". T3 Code only
knows that an agent started it, so the bots are told to write their name there, and the app makes sure. A bot writes
`(watch ID)` for every thread it starts. When an agent made that thread since the bot's turn began, the app remembers
which bot it was and adds the label if it's missing, on whichever computer the thread is.

It remembers the last 200 in `settings.json`, and each time it looks at the threads, one that was renamed gets its label
back in front of the new title. It never touches any other thread. The label keeps the name the bot had then. GucciBot
itself leaves it off where it names a thread. This needs the direct connection. `core/src/label.rs` puts it on and takes
it off.

## Whose chat a thread's news goes to

When a thread a bot waits for finishes or asks something, the news goes to the chat of the bot that started the thread,
even when another bot passed something on to it since. Without that bot it goes to the one that did, and then to the
first bot. If another chat is open, the bot is told in the background and gets a mark in the sidebar. In a call with
another bot, the one on the line says in a few words who has news, unless the user turned that off.

News a bot couldn't be told is kept in `settings.json`. The app tries again when the user opens that bot's chat and after
a restart, and every two minutes while the bot's home computer can't be reached. `home/src/bot/news.rs` does this.

## Tagging bots

Typing "@" in the message box opens a menu of the other bots, and "@Scout" in a message means exactly that bot. The text
stays as typed. The bot that gets it also reads a block that says who was tagged, and so does a bot that gets such a
message from another one. When the user talks or dictates, "at Scout" becomes "@Scout", but only with the name's own
capitals, so "at home" stays what it is even with a bot called Home. `core/src/tag.rs` finds the tags and `app/ui/tags.js`
has the menu.

## Groups and teams

The user puts bots together in the sidebar. A group only keeps the list tidy. Bots on a team also read a block that says
who else is on it, and choose each other first. `core/src/roster.rs` has the rules, and `app/ui/drag.js` the dragging.

## Bots that hand work on

Bots message each other by themselves, on a team or not. Each reads a block with the others and what they're for, also
when another bot asks it something. The user isn't asked first. A rule can tell a bot not to, but the app doesn't enforce it.

A bot that another one asked can ask others too. The app brings it all their answers in one message, and the one
that asked first gets a single answer with everything in it. A message for a bot that already waits for that answer isn't
sent, and after six messages between bots they stop until the user says something. `home/src/bot/ordering.rs` carries them.

Every message the app sends a bot's thread is one more reply on the plan that runs the bot. The app counts them by day,
to the user and to other bots, and Bot Profile in Bot settings shows today and the last 30 days. Getting a bot ready and waking
it up aren't counted, nor is what the user types in T3 Code itself. `core/src/replies.rs` keeps the counts.

## Rules

Each bot has its own list of rules, apart from its job and its conversation. The **Rules** button in the chat header
shows how many are on and opens the list, where the user adds, edits, removes and switches them on and off. Each one
says who wrote it down and when. Rules count when the bot is about to do something, not with every message.
The user can copy rules to other bots. Each copy is a rule of its own there, and one the bot has already is left as it is.

Each rule is of a kind (`rules::Kind`), and the panel lists them by kind, with a menu on each to move it:

- **Remember**, such as "Speak in short sentences" or "Never push to main": what the bot keeps in mind and uses when it
  matters.
- **Ask first**, such as "Ask before releasing". Only the gate's check reads these as such. A match always asks.
- **Allow automatically**, such as "Run the tests without asking". The check decides what matches, and a match goes
  through without asking unless it publishes, an Ask first rule matches, or the check blocks it.
  The user's Always allow entries are this kind too, matched by code.

Until the user picks a kind, a rule goes by its words (`Kind::of`): "ask before", "ask first", "check with me" and the
like make Ask first, "without asking", "no need to ask" and the like make Allow automatically, and anything else is
Remember. Words for both make Ask first, so a rule never asks less. A kind the user picked is saved with the rule and
stays through an edit. Older GucciBots ignore it.

The bot hears its rules that aren't Always allow entries, all kinds and the ones that are off, each with its number,
with the first message it acts on in a conversation, and again only when they change (`Brain::use_rules`). When the
last one goes, it hears that once. A message that didn't arrive counts as unheard. Switching runners or restarting the
app starts again with the rules.

For rules saved by an earlier version, nothing is removed and nothing saved changes. They're no longer added to every
message, and each falls into a kind by its words, which the panel shows and the user can change. A Remember rule
reaches the bot when it changes and at the start of each conversation, so an agent that condenses a very long
conversation could lose one, and restarting the app brings it back. Starting threads in T3 Code isn't checked, and
changes to Rounds still need the user's own yes.

The user can also ask the bot, by voice or typing. It only proposes the change with a `(rule …)` line, and the app asks
the user itself, out loud and with **Approve** and **Decline**. Only the user's own yes or a click carries it out, as
with deleting bots. A bot can't start a change while it answers another bot, and nothing another bot says answers the
question. `core/src/rules.rs` has the rules, and `home/src/bot/rules.rs` carries out the changes.

A bot on Claude Code or Codex may also have the user's **Always allow** entries among its rules. The Rules panel lists
them under Allow automatically, to switch off or remove. They aren't sent to the bot, can't be edited or moved, and
don't change the numbers of the other rules.

## Live chat activity

The chat shows partial assistant text after GucciBot separates out orders. Voice reads complete sentences.
During a call it also announces the first active tool, the first failure, and requests for input.
Open **Activity** to see a turn's tool calls and outcomes. **Unknown** means the provider gave no result.

| Connection | Reply and activity events | Controls and requests |
| --- | --- | --- |
| T3 Code connection | `t3_thread_read` returns messages and activity items. GucciBot recognizes commands, file changes, file searches, web searches, dynamic tools, and subagents. | **Send now** accepts text. **Stop** targets the acknowledged run. One pending question with one answer can open a card. Multiple questions, multiple selections, and approvals stay in T3 Code. |
| T3 command or older connection | Message snapshots. Older connections can fall back to the message view. | The command only supports local Stop and Queue. A remote run may continue. |
| Direct Codex | Agent message deltas and completed messages. Item starts and completions report commands, file changes, web searches, image operations, and tool calls. | The direct session handles steering and interruption. GucciBot shows permission requests after the existing policy check. |
| Direct Claude Code | Text deltas and assistant text blocks. Tool use blocks start steps. Matching tool results supply outcomes when available. | The direct session handles steering and interruption. GucciBot uses the same approval policy as before. |
| Direct Gemini (Antigravity) | ACP message chunks and tool calls with status updates. | Stop cancels the prompt. Follow-ups use Queue. Permission requests keep their single-use decisions. |

**Queue** keeps a message for the next turn. **Send now** appears only while the provider can accept that draft.
**Stop** preserves the visible reply and pauses the queue. The chat animation runs only while the bot works.
The sidebar and the chat read the same `turn` and `step` of a bot, so they always agree. That includes turns the chat
didn't start: a message from another bot, news from a thread, and a turn the user left by opening another chat or
restarting GucciBot. `home/src/bot/progress.rs` follows those and puts their steps in the chat.

The timeline stores run and step identifiers, a tool category, and a status. It excludes reasoning, tool names,
arguments, output, and error details. An approval card still shows the action the user needs to review.
History merges repeated steps by run and step identifier. Loading history never speaks a step or executes an action.

## Questions

A bot that needs the user to choose writes `(ask QUESTION | OPTION | OPTION)`, or `(ask several: …)` when they may pick
more than one. Its chat shows a card with the options, numbered for the keys 1 to 9, and a box for the user's own
words, and a call reads it out. The user's next typed or spoken words answer it too: a number, "the second one" or an
option itself picks that option, and anything else reaches the bot as their own words. The bot hears the answer, or
that they cancelled, in a message headed "The user's answer", and the chat keeps a short note. One question is open
at a time across all bots, and it's saved with the settings until it's answered. A bot can't ask while it answers
another bot, and a Round's report never opens the card. `core/src/question.rs` has the question and how words are
understood, and `home/src/bot/question.rs` the card.

## The Vault

Bots get secrets such as API keys, tokens and passwords without ever seeing them. Instead of asking in the chat, a bot
writes `(secret NAME: why)`, such as `(secret GITHUB_TOKEN: to open the pull request)`. Its chat then shows a card with
the name, the reason and a masked field, and **Save securely** and **Cancel**. Only clicks and typing fill it, never
speech, and it's never in a draft. The value goes straight to the Keychain on a Mac or Credential Manager on Windows.
The chat keeps only "Saved GITHUB_TOKEN securely." or that the user cancelled, and the bot hears that and nothing more.

**Bot settings → Vault** lists the names, with **Replace** and **Forget** on each, and **Add**. A value is never shown
again: no command gives one back.

- A bot on Claude Code, Codex, or Antigravity uses them with `run_with_secrets`, a tool GucciBot answers itself. The bot names the
  secrets and writes `$NAME` in the command, or `$env:NAME` on Windows. GucciBot runs it with `/bin/sh` on a Mac and
  Windows PowerShell on Windows, with each value only in that command's environment. The command line, the bot and the
  chat only have the name. What the command says comes back with each value as `[secret NAME]`, then cut to 64 KB,
  with its exit code. It stops after 120 seconds, or up to 600 if the bot asks, and when the turn stops.
- Select a private bot, then choose **Link to** next to a saved secret. This gives that bot’s commands and skills
  access in chat and Rounds. With **Full access**, they can send the secret to any service without asking.
  Ask first rules and publishing checks still apply. Other modes require approval or block commands.
- Rounds only see linked names. In private chat, unlinked secrets require **Allow once** for each command.
  **Unlink** stops future automatic uses. Replacing or forgetting the secret removes all links.
- For a fixed feed, open a team bot on its home computer and choose **Bot settings → Vault → Read-only requests → Add destination**.
  Pick one saved secret and **Authorization: Bearer** or **X-API-Key**. Enter the complete HTTPS URL, including
  any query. Keep credentials out of the URL. The bot can see it and a Round saves it in its settings.
  Choose **Review access**, check the bot, secret, header and address, then choose **Always allow**.
- That bot can now repeat this exact GET in chat and Rounds. The app builds the request itself, ignores proxy
  settings and refuses redirects. Other addresses, headers and bots need separate approval. **Revoke** stops
  future uses. Private bots can still use previously approved requests. Revoke them in **Bot settings → Vault**.
  Replacing or forgetting the secret revokes its destinations for all bots.
- A team bot can use only its approved destinations. It can't browse other secrets, request a secret card or
  run a command with a Vault secret. Team members may learn what the service returned. Only approve a service
  you trust with the credential and a response you're comfortable sharing with the bot and its provider.
- The T3 Code runner has no Vault tools. GucciBot starts a fresh Codex session for older tool lists, keeping
  the bot's chat history.
- Each secret is an item of its own: service `dev.guccibot.app.vault` and the name as account in the Keychain, and a
  generic credential `dev.guccibot.app.vault/NAME` in Credential Manager. Links and destination approvals live in separate
  records in the same system store. Neither secrets nor approvals sync.
- At startup the app copies what was saved under the old `dev.t3bot.app` names to these, once, and leaves the old
  items where they are. That's `home/src/vault/old_names.rs`.
- The log may say a secret was asked for, saved or used, by its name.

What it doesn't do:

- Fill in a password on a web page, as GucciBot has no browser it controls. It keeps no cards or contact details either.
- Hide a value a command or service transforms, such as into base64. The app redacts literal echoes.
- Keep the value from other programs that run as the user, which can read the store, as with the ElevenLabs key.

`core/src/vault.rs` has the names, values and hiding, `core/src/direct/secrets.rs` the tool, `home/src/vault.rs` the
store and `home/src/bot/secrets.rs` the card.

## Plan usage

Ask a bot “How much Codex usage do I have left?” or “When does Claude reset?” by voice or in chat.
The bot reads the last report T3 Code saved on this computer, the same one you see in **Usage**.
Check the report time. Asking again reads the file again, without contacting the provider.
Bots running directly may use a different account.

## Rounds

In a bot's chat, open **Bot settings → Rounds → Add Round**. Choose a schedule under **When to run**.

- **Daily** runs at a fixed time each day. Choose **12 AM** for midnight or **12 PM** for noon.
- **Hourly** runs at the same minute each hour. Choose **00** for the start of each hour.
- **Weekly** runs on the weekday and at the time you choose.
- **Interval** repeats after a duration between one minute and seven days.

GucciBot uses the local clock on the bot's home computer. If daylight saving time skips a clock time,
GucciBot skips that run. If the time occurs twice, GucciBot runs only at the first occurrence.
Keep the computer awake and GucciBot running. You can hide the window, and on a Mac you can quit with Command-Q, which
leaves the bots running. **Run Now** works while
paused and keeps the schedule. **Settings → App** offers launch at login.

### Tasks and skills

**An unattended task can change or delete files.** Each run and its permission checks count toward your
provider's usage limits. Bot Profile counts one reply to you when the runner takes the task.
Each Round has its own runner, Claude Code, Codex or Antigravity, under **Run with** in the Round editor. It
runs there whatever **Run bots with** says, with the model the bot last used with that runner. T3 Code handles
its own approvals, so GucciBot can't run unattended tasks through it.

Select **Add Round → Task or skill**, enter a name and instructions, then choose the schedule.
Review the runner and permissions, then select **Schedule Round** to allow automatic runs. For voice setup,
say "Janitor, run the free-disk-space skill every hour" or "Janitor, add round Briefing to summarize
the build log every two hours". Listen to the readback and say "yes" to confirm.

To schedule a skill in chat, type a request like this one.

> Every Sunday, run /maintain-verification-skill on @GucciBot and open a PR if anything needs updating.

Type `/` after “run” to pick an enabled skill. After “on”, type `@` to choose a local T3 Code project.
Use quotes for spaces, as in `@"My Project"`. You can omit the project for tasks like a news digest.
Check the folder and runner in the reply and answer **yes** to schedule it. The first run is the next
occurrence of that weekday at 9 AM on the bot’s computer. Missed runs are skipped.

GucciBot uses T3 Code to look up the folder once. Managed commands start there without opening a T3 Code
thread. If the folder moves, update **Advanced settings → Starting folder**. The bot needs access to the
skill, Git and any tools the task requires. Opening a PR uses the runner’s existing credentials and command
permissions.

### Choose how a task runs

**Bot** is the default. Use it for existing skills, including those that use linked Vault credentials.
Codex has a read-only sandbox. GucciBot runs managed commands under the permissions you selected.
For large API replies, ask the skill to parse the response inside the managed command and return compact
batches. The runner shows at most 64 KiB of combined, redacted command output before its cutoff notice.

For public research with Codex, open the Round editor and select **Advanced settings → Allow live web search**.
Save the Round. Search is off by default. Queries can disclose private context to external providers.
Use public search terms only. The setting applies to this Round, including follow-up turns. It does
not give search to source reviewers. Editing a paused Round leaves it paused.

For repository work, select **Advanced settings → Run mode → Project** with Codex. Set **Starting folder**
to the repository root. Start the task with `/name`, `Run /name`, `Use /name`, or `$name`. GucciBot checks
the bot's available skills first. If the exact name is missing, it checks the project's skill folders under
`.agents`, `.codex`, `.claude`, and `.gemini`. Use a trusted repository. The task reads local instructions
again on each run. You can still import a reviewed copy instead.

For the maintenance skill above, edit the Round after scheduling it in chat. Choose **Project** and enable
**Allow read-only subagents**. GucciBot checks for a local `verify-*` skill with a feature map. Codex can send
source excerpts to independent reviewers. They receive no GucciBot tools or Vault access. Each reviewer uses your
provider plan. The main task still runs the live checks under its own permissions and time limit.

Private bots use linked secrets directly. Existing Rounds keep their approved requests until you turn them off.
For a team bot to fetch data before the task, open
**Advanced settings → Fetch an approved URL before each run** and select an approved destination. GucciBot fetches it
before starting the task and passes the redacted response to the bot. A changed or revoked destination,
a redirect or a request that needs further approval pauses the Round.

### Local permissions

**Full access** can run arbitrary code with your account's access to files and the network.
Only use it with trusted skills and inputs. A starting folder sets the working directory for managed
commands. It does not restrict which files they can access. Commands can specify another directory.

Choose a default in **Settings → Commands and actions**. The bot's **Rules** panel can
override that default. A task Round can override both, even if the inherited mode is **Read-only**.
Existing settings retain their behavior. Ask every time is now Supervised, Always allow is Auto,
and Never allow is Read-only.

| Mode | How GucciBot handles requests |
| --- | --- |
| Supervised | Asks unless a saved permission or an automatic rule applies. This is the default. |
| Auto | A model checks the request and can allow it, ask you, or block it. |
| Auto-accept edits | Approves recognized file edit tools. Shell commands follow Supervised rules. |
| Full access | Approves commands and edits. Only publishing and **Ask first** rules ask. |
| Read-only | Denies commands and file changes sent to GucciBot for approval. |

Some actions ask in every mode, also on **Full access**, unless you opted in for that Round. They reach other
people or can't be taken back:

- Creating, editing or deleting a GitHub release, merging a pull request, starting a workflow and deleting a repository.
- Publishing or withdrawing a package or an image: `npm publish`, `cargo publish`, `twine upload`, `gem push`, `docker push`
  and the like.
- Pushing a tag, force-pushing and deleting a remote branch. An ordinary `git push` of a branch doesn't ask.
- Deploying with `vercel --prod`, `netlify --prod`, or the `deploy` of Wrangler, Fly, Firebase or Maven.
- Running a script or task with release, publish or deploy as a word in its name, such as `./release.sh` or
  `npm run deploy`. Names such as `fetch-release.py`, `release-notes.js` or `build:release` don't count.

`core/src/permissions/publishing.rs` reads the command as a shell would, also inside `ssh`, `docker exec`, pipes and
scripts it writes and then runs. Text that's only printed, searched for or committed doesn't count. A dry run of a known
tool doesn't either, but a script may ignore such a flag, so it asks. It can miss what a script does when its name doesn't say. Deleting local files and sending messages don't ask on
**Full access**. Add an **Ask first** rule for those.

**Ask first** rules take precedence over automatic approval. A model interprets those rules. An inconclusive check
requires approval. On **Full access** the model only looks for those rules and for harm, not for publishing.
Vault grants, access to T3 Code threads, and Antigravity's native permissions remain separate.
Open **Rules → Round history** to see recent reports for the bot. Older reports remain in chat.

### Skills and routines

A bot runs installed and saved skills directly in chat or in a Round. It starts a T3 Code thread only if
you ask it to. Local runners can call `run_command` to run a script.

1. In the bot's chat, describe a workflow or point to a task it just finished. Say "Save this as your morning-report skill."
2. Check the instructions for secrets. Click **Approve** to save the skill for this bot only. Team membership makes no difference.
3. Type `/morning-report` in chat to run it again. To schedule it, open **Rounds → Add Round → Task or skill**.
   Enter `/morning-report` in **Instructions** and choose how often to run it.

To replace a skill, ask the same bot to save it again under the same name. You have ten minutes to review the instructions before the request expires.
GucciBot keeps saved skills and access settings in its local settings file. Leave secrets out of skills.

In the bot's chat, open **Bot settings → Bot Profile**. Select the connected count under **Skills**.
Use any skill’s switch to turn it on or off for this bot. **Local** shows all skills owned by this bot,
including ones you turned off. **Enabled** shows only skills the bot can use.
Bot-owned skills start enabled. Replacing a skill keeps its switch setting.
To use a skill from a project, choose **Import SKILL.md…** and select its file, for example
`.agents/skills/release-guccibot/SKILL.md`. On Mac, press Command-Shift-Period to show hidden folders.
Review the copy in chat before approving. The bot keeps the project path for relative commands.
Reimport to review and accept later edits. Changes in the repository never update the saved instructions automatically.

**Private skills** includes installed skills and older workflows saved to the shared library.
Installed skills start enabled for bots outside teams. For a team bot, turn them on individually.
Turning a skill off blocks future runs for that bot. A Round that tries to use it pauses.

Type `/` at the start of **Instructions** to browse the bot’s skills. Type to filter by name or
description, then click a skill or use the arrow keys and Enter. Escape dismisses the menu.
You can add details after the command, as in `/free-disk-space report only`, or start with
`Run the free-disk-space skill`. For an installed skill, GucciBot reads `SKILL.md` at each run under
`~/.claude/skills`, `~/.codex/skills`, or `~/.gemini/skills` for the chosen runner. Antigravity also checks
installed plugins under `config/plugins` in the Gemini and T3 profile folders. All runners then try `~/.agents/skills`. The file
must contain at most 64 KiB of text. The bot gets the instructions, its job, and its current rules in a
separate session. To move a Round to another runner, edit it and choose one under **Run with**.

Choose what a task can do in T3 Code under **Advanced settings → T3 Code threads**. The round card shows your choice.

| Choice | What the round can do |
| --- | --- |
| **No access** (default) | Nothing in T3 Code |
| **Read threads** | List, search and read projects and threads on this computer |
| **Read threads and continue stopped ones** | The same, and tell a thread that stopped with an error to continue |

To go on when Claude's usage runs out, choose **Codex** under **Run with**, as a round on Claude
Code stops with it. Choose the last option, set the round to every 10 minutes, and write "Check my Claude
threads. If one stopped because usage ran out, continue it on GPT Astra 6.3." By voice, say what to do
with the threads and listen for the access in the readback.

A round sends only "This thread stopped with an error before it was done. Continue where you left off.",
and switches the model if your instructions name one. It can't write its own messages, or start, stop,
archive, settle or delete threads. It leaves archived and settled threads and subagents alone.

GucciBot keeps a record of what its rounds continued, so no round continues the same stop twice, even after
a restart. If the continued thread stops again, rounds leave it alone until someone else continues it. If
T3 Code didn't confirm that the message arrived, rounds leave the thread alone for good.

Saving the round allows it to continue threads without asking each time. The check still looks at each
one. The run stops and the round pauses if the task doesn't cover the thread or the model, or an Ask
first rule matches.

A task inherits its bot's [local permissions](#local-permissions) unless you select a different mode.
When a command needs approval, the Round waits up to an hour for you to click an answer.
Under **Advanced settings**, choose **Stop if approval is needed** to pause the Round immediately instead.
To skip approval for recognized publishing commands, enable **Allow publishing without approval**.
A skill or chat reply cannot grant this permission.
**Deny** applies to this run only. If GucciBot stops or you leave the request unanswered for an hour, the run
ends and the Round pauses. Time spent waiting for your answer does not count toward the ten-minute limit.

### Diagnose an incomplete run

Open **Rounds → Run history** and expand the attempt by time. GucciBot keeps the latest 20 attempts per
Round, with up to 50 activity steps and 128 diagnostic entries each. Command diagnostics include exit codes
and truncation notices. They omit arguments and raw output. The bot's report and any checkpoint are saved
as text, so keep sensitive data out of both.

**Completed** means the runner explicitly reported completion. GucciBot cannot independently verify every
external effect. When a task has independent items, the runner can register up to 256 labels with
`round_progress`. It marks each verified item done and records the observed reason for each blocked
item. The report shows the runner's counts, pending examples and grouped blockers. A search result
alone does not verify a source. GucciBot checks the counts and tool activity. Only the runner sees
the pages and determines whether they support its findings.

A partial report with a fresh checkpoint and successful tool activity can continue under the original
permissions. A blocked report with no overall reason, or a checklist with unfinished items and no
safe checkpoint, can instead trigger a read-only follow-up. This follow-up can use enabled search
and record progress. GucciBot refuses commands, Vault access, thread continuation and new approval
requests during recovery. If work requires any of those, review the result before starting again.

Follow-ups share one session and the ten-minute budget, with at most eight extra turns.
A global blocker, a denied request, unsuccessful tools or a stalled checklist stop follow-ups.
A checklist cannot count as complete with pending or blocked items. For tasks that submit changes,
check existing records before writing. Progress reports cannot guarantee exactly-once delivery.

Partial work left at the end of the session, blocked, failed, cancelled and unverified tasks pause for review. A missing or invalid status counts as unverified unless the report explicitly
flags blocked or partial work. Check the report before you resume the schedule.

- **Resume from the last partial checkpoint** passes a short progress note to the next run. Check the
  work already done first. Changing the task, runner, folder, mode, thread access or Vault destination
  clears checkpoints. A crash may leave no checkpoint.
- **Startup retries** allows up to two retries if the runner times out or is unreachable before receiving
  the task. The default is off. Startup retries never replay a delivered task.

Each bot runs one task at a time. Tasks skip times missed during sleep, restart or another run of that task.

### Read-only checks

After sleep or a restart, each overdue check runs once. Three consecutive failures pause that check.

- **Recent activity** checks the latest turn in the bot's conversation, including turns started outside GucciBot.
- **Watched threads** checks the threads this bot is still waiting for.
- **Plan usage** alerts you when a Claude or Codex window has 10% or less left. Select **Add Round →
  Read-only check → Plan usage** and choose how often to check.
- **Pull requests** reads GitHub PR links from the bot's working threads through the direct T3 Code connection.
  Open PRs need GitHub CLI signed in on this computer. Older watches and thread labels without a bot ID
  are left out because another bot can take the same name.

For voice control, try “Janitor, sweep every 2 hours”, “What rounds are running?” or “Pause the watcher”.
Say “yes” after the readback to confirm. A sweep checks activity. Use “check watched threads” or
“check pull requests” to choose another source. Checks never send an agent message or execute orders.
Changes and problems can be spoken during a call when the line is quiet.

## Connections

The user connects everything in **Plugins**. When a connection stops working, it says why there and offers to connect again.

- **T3 Code**: `core/src/sign_in.rs` asks for approval in the browser and `home/src/bot.rs` keeps it, for 30 days, in
  `t3-code-sign-in.json` in the app's folder. Without it, bots in T3 Code go on through the `t3` command. The view's
  `connectionProblem` says why it's gone: refused, ran out or taken back, or T3 Code isn't running.
- **Notion**: one connection for each bot, in `home/src/notion.rs`. Each is an item of its own in the Keychain or
  Credential Manager, `dev.guccibot.app.notion.BOT`. It's either the token of an internal connection, which Notion has to
  accept before it's saved, or a sign-in for the whole workspace. A 401 from Notion, or a refresh it refuses, marks the
  connection as ended until the user connects again. An outage doesn't. A new connection takes the place of the old one, but
  keeps the change Notion didn't confirm, so nobody makes it twice.
- **Linked computers**: the ones with `guccibot-node`, by address and secret or by a code from a Connect server.
  `core/src/remote.rs` talks to them, signing each request with the secret, and `home/src/bot/sync.rs` keeps the links. Each
  says whether it's `unreachable` or `refused`, which is when it doesn't accept the secret. The app looks again every few
  seconds by itself. The app can't be reached from other computers itself, so only they give codes.

The tests have stand-ins for all of them. `home/src/bot/tests/connecting.rs` has the app's side of T3 Code and of linked
computers.

## Gmail and Outlook

[Use Gmail](../docs/guide.md#use-gmail) and [Use Outlook](../docs/outlook.md) have the setup. `home/src/mail` talks to Google,
with the scopes `gmail.readonly` and `gmail.send`, and to Microsoft, which also has the calendar. What both share is in
`home/src/mail.rs` and next to it. `home/src/bot/mail.rs` decides what happens with the mail and the events. Anyone can write to
the user and invite them, so:

- **Bots never get mail or events.** A bot orders a look with `(mail SEARCH)` for Gmail, `(outlook SEARCH)` or
  `(calendar FROM to TO)`, and the question. The app searches, and a separate Claude Code call without tools, MCP servers,
  settings or a saved session reads what it found. Its answer goes to the screen as plain text. It isn't carried out, spoken,
  logged, saved, or given to a bot or thread.
- **The reader fails closed.** Claude Code lists its tools before the model starts. If there's any but the one for the answer,
  the app stops it there. Codex can't read mail, because it can't be started without tools.
- **Only a click sends or adds.** `(email ADDRESS)` and the reader both make a draft that can't change, and
  `(event START to END)` an event. **Send** sends that draft and **Add** adds that event, once. If the service doesn't confirm
  it, the app says that it may have gone out and doesn't offer it again. Orders from bots and rounds end at the card, and
  saying "yes" does nothing.
- **Nobody reads new mail.** The app looks only for the senders and kinds the user chose, and shows who wrote and the subject.
  Aloud it says "You have new mail."
- **Reading comes first.** Outlook starts with permission to read. Sending and adding take another yes in the browser, and
  the user can go back at any time. The app then refuses both, and asks Microsoft for tokens that can't do them either.
- **The user can withhold a service from a bot.** Its orders are then refused, also in rounds and in answers to other bots.

`(email …)` goes out from Gmail when that can send, and from Outlook otherwise. `(gmail email …)` and `(outlook email …)` pick one.
A bot that can't use Outlook has its calendar orders carried out by Notion, under the same rules as `(notion)`.

A sign-in is kept in the system's store and nowhere else. Microsoft replaces its refresh token with every use, so
`home/src/mail/drawer.rs` makes sure that only the sign-in in use writes there. Its tokens can be longer than Credential Manager
takes in one item, so `home/src/vault.rs` spreads those over several.

Tests use the Google in `home/src/mail/gmail/fake.rs` and the Microsoft in `home/src/mail/outlook/fake.rs`.

## The same bots on every computer

A bot made, changed or deleted on one of the user's computers does the same on the others. Each app writes all the
bots it knows of into an archived project of its own T3 Code, "GucciBot sync", and reads those of the other computers
over T3 Code's links between machines, every two minutes and soon after a change. It needs the direct connection
(T3 Code in Plugins) on each computer, and the computers linked in T3 Code.

Name, job, rules, local voice, speech speed, color, icon shape, custom image and group go everywhere, and so do the groups and
teams themselves. The image is at most 256 pixels.
The web views and native icons use the same twelve shapes and thirteen colors: `app/look/faces.mjs` makes their bodies in
`app/ui/faces` from the SeaGlass artwork, and the eyes are drawn over them from `app/ui/faces.json`.
The same tool makes GucciBot's own icon in every color, in `app/ui/app-icons`. **App icon** in settings chooses which one
the Dock or taskbar shows while the app is open, or the current bot's face. The choice stays on this computer. The app's
file always has the blue one, from `app/icons`, because changing that would break its signature.
Older profiles without a shape get the one their color comes from. Each part keeps the latest
change, so a computer that was off catches up when it's back, and changes to different parts made apart all survive.
Deleting wins over any change and stays, even when a computer that missed it comes back. Two bots made apart with the
same name: the younger one gets a number. The bot the user is talking to stays each computer's own, and so do
speech recognition, ElevenLabs preferences and the hotkey.

Each bot has one conversation, on its home: the computer that made it. Its thread and project are there, and that
computer writes the thread's id on its page. The others talk to the bot in that thread over the link: what the user
types or says goes there, and the replies are read and spoken from there. Every computer's first bot is one bot, and
its home is the computer whose own first-bot thread is the oldest: each computer writes on its page when its thread
was started. One that had no thread, or that was untouched when the computer started syncing, claims nothing, and
neither does a computer still on 0.4.0. A computer whose first bot could claim keeps it until it has read how old
its own thread is, so a T3 Code hiccup never puts away what may be the real one. A computer whose GucciBot was set up
again signs with a new name; once only that name's page is in its T3 Code, the old name's claim and threads are
forgotten, and nothing is archived for it.

A bot moves to its home's thread only once the home's page tells of it. Until then it keeps talking where it did, so
a bot whose home is gone (made under an old machine id) or still on 0.4.0 carries on here. When it moves, the
computer archives the threads and bot project it had made for that bot itself, once, and nothing else; a thread that
was still starting here then is archived too. The first bot's `brain` project stays, as every computer keeps its own.

After a bot has moved, it stays in the list when its home can't be reached and says so ("Overlord lives on Mac,
which isn't reachable right now"), and typed words stay in the draft: a thread of its own here would split the
conversation again. When its thread was archived on the home, it's left closed: the bot says so ("Overlord's
conversation on Mac was closed. I'll pick up the new one in a moment."), keeps the draft and looks again soon for the
new one. Choosing its brain and sending pictures only work on its home, as T3 Code doesn't take
pictures to another machine. Deleting a bot archives its thread and project on its home; the other computers only let
it go.

`core/src/sync.rs` has the rules, `home/src/bot/sync.rs` what the app does with them.

## Checks

`.github/workflows/check.yml` tests every pull request on Linux and Windows, checks the format and runs clippy on
Windows, where a warning fails. GitHub's Macs can take an hour to start, so a pull request only waits for one when it
changes what only a Mac builds; `main` runs the tests and clippy on one after every merge. Linux is only for the tests:
`app/src/vault/store.rs` stands in for its store. Changes to only documents or the older Swift app skip all of that.
"Checks passed" sums it up. The same runs on `main` after a merge and fills the build cache that pull requests start from.
None of it builds the installer or `GucciBot.app`: after changing how those are made, run "Build" by hand on the branch.

When GitHub has no Mac free, `scripts/check-mac.sh` runs the Mac checks on your own Mac, and `codemagic.yaml` runs them on
Codemagic: see [Mac checks on Codemagic](../docs/codemagic.md).

`.github/workflows/screenshots.yml` goes red when a pull request changes the screens and its description has no picture
and no ticked "No visible change". It's a reminder: "Checks passed" doesn't include it.

## Releases

`.github/workflows/build.yml` builds the Windows installer, the Mac app and the home for Linux on GitHub. Merging into
`main` releases nothing. Run it by hand from the Actions tab for a test build, or release with `scripts/release.sh [patch | minor |
major | 1.2.3]`: it raises the version in `app/tauri.conf.json`, commits it on `main` and pushes it with a tag such
as `v0.3.1`, which builds them all and publishes them as a release. The install commands in [the installation guide](../docs/install.md) downloads the
newest one. `--dry-run` shows what it would do. Agents have it as the `release-guccibot` skill, in `.agents/skills` for
Codex and `.claude/skills` for Claude; keep the two `SKILL.md` files the same.

For each release, `app/updates.sh` signs the downloads with the `TAURI_SIGNING_PRIVATE_KEY` secret and writes
`latest.json`. Release builds check the stable feed at startup, every minute while online, and when the window regains
focus or the computer wakes. Checks back off on errors and respect GitHub's `Retry-After`. The sidebar also has
**Check for updates**. The app downloads in the background and enables **Update & restart** after it verifies the signature.
Debug builds never check. They show **Dev build** in the button's place, and next to the version in Settings.
Keep a copy of the key outside GitHub. If you lose it, everyone has to install the next version by hand.

The Mac app is signed with the certificate in the `APPLE_*` secrets, and a release fails without them. The Keychain lets an
app read an item when the item lists the app's team, or for an app without a certificate the hash of that one build.
**Always Allow** adds what the app has. So with a certificate it holds for every later version, and without one macOS asks
again after each update. `app/bundle.sh` also signs local builds with an Apple certificate when the Mac has one. What
`cargo run` starts has none, so it asks after each build that reads a saved secret.

## Windows

To build for Windows on a Mac, add Rust's `x86_64-pc-windows-gnullvm` target, put
[llvm-mingw](https://github.com/mstorsjo/llvm-mingw) on the `PATH`, and run:

```sh
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
cargo build --release -p guccibot --target x86_64-pc-windows-gnullvm
```

The program needs three DLLs from the `release` folder next to it: `WebView2Loader.dll`, `sherpa-onnx-c-api.dll`
and `onnxruntime.dll`.

The installer, `GucciBot_<version>_x64-setup.exe` in `target/release/bundle/nsis`, comes from `./app/installer.sh`. It
needs `cargo install tauri-cli --version 2.13.1 --locked`. GitHub makes it with the "Build" workflow, when started
by hand or for a tag `v*`, which also puts it in a release. On a Mac, with the above and `brew install makensis`,
run `./app/installer.sh x86_64-pc-windows-gnullvm`; it ends up in `target/x86_64-pc-windows-gnullvm/release/bundle/nsis`.

The installer needs no administrator. It puts the program in `%LOCALAPPDATA%\GucciBot`, adds it to the Start menu and to
the apps Windows can uninstall, and installs WebView2 if the PC doesn't have it. The app keeps its bots, sign-in and
speech models in `%APPDATA%\GucciBot` (`%APPDATA%\T3Bot` on a PC that had T3Bot), its window places in
`%APPDATA%\dev.guccibot.app` and the pages' data in `%LOCALAPPDATA%\dev.guccibot.app`. Uninstalling leaves all three unless
"Delete the application data" is ticked.

Installing GucciBot on a PC with T3Bot runs T3Bot's uninstaller first, silently and without its data, and keeps
opening at login if T3Bot did. That's `app/windows/hooks.nsh`.

It isn't signed, so SmartScreen says "Windows protected your PC" the first time; "More info" and then "Run anyway"
runs it.

## The speech models

Phonon speaks locally on both systems. ElevenLabs streams each sentence as 44.1 kHz MP3 at 128 kbps
or 24 kHz PCM through the same playback queue. Flash v2.5 and MP3 are the defaults. The API key lives
in Keychain or Windows Credential Manager. The voice ID, model, format, enable switch and key presence
are saved in `elevenlabs.json`. A failed request pauses streaming
until the user retries, saves or restarts. A sentence that hasn't started playing falls back to Phonon.
The streaming tests use a loopback server and dummy credentials.

A recording with the hotkey, or a dictation, starts 450 ms before the key was pressed and goes on for 200 to 600 ms after
it was let go, for as long as someone still talks. For the first part the microphone stays open between recordings, with
only its last 450 ms in memory. It's closed while muted, after two minutes without anyone at the computer, as an open
one keeps that awake, and when it's slower than 44.1 kHz: that's a Bluetooth headset, which would play music like a phone
call. "Keep microphone ready" in settings turns it off. `--try-line` shows how long both ways take on a computer.

When Silero can't be read, what stands out from the room by 12 dB counts as a voice. Don't use that along with Silero:
with loud noise it drops two thirds of the words that Silero gets right.

Bots can talk from 0.7 to 1.5 times as fast as usual, in six steps. Settings has a speed for all bots, a bot's
profile can have its own, and a bot changes its own with `(speed N)`. ElevenLabs makes speech at up to 0.7 to
1.2 times its pace itself. Whatever is left, and all of it for Phonon, goes through `home/src/voice/stretch.rs`, which
stretches or squeezes the sound without changing its pitch while it streams. At normal speed nothing is changed.
To hear and measure it with the real voice, which saves WAV clips and prints their length, pitch, peaks and clicks:

```sh
GUCCIBOT_MODELS=/tmp/models GUCCIBOT_CLIPS=/tmp/clips cargo test -p guccibot speeds_with_the_real_voice -- --ignored --nocapture
```

A Mac hears with FluidAudio, which keeps its models in its own folder, shared with
the Swift app. Windows hears with Parakeet TDT 0.6B v3 through sherpa-onnx, and with Silero written out in
`app/src/voice/ears/silero.rs`. A PC that still has Parakeet 110M from an earlier version hears with that while v3
downloads in the background, changes over once v3 has loaded, and then deletes 110M. Without internet or room on the
disk it stays with 110M and tries again ten minutes later. To try the real models without a microphone or any sound
you can hear:

```sh
export GUCCIBOT_MODELS=/tmp/models                        # they're downloaded here, about 565 MB
cargo test --release -p guccibot trial -- --ignored --nocapture --test-threads 1
```

It says sentences, turns them back into words, and compares voices with clicks, coughs and noise. With
`--features sherpa` a Mac also tries the ears for Windows.

## The Swift app

The first app, in `Sources`, still builds, but no release has it.

```sh
swift test
./scripts/build-swift-app.sh
build/GucciBot.app/Contents/MacOS/GucciBot --self-test "What's running right now?"
```

The self-test runs the whole loop with no microphone or sound, using a real T3 Code thread. Set
`GUCCIBOT_MODEL=codex/gpt-6.1-terra` to try another brain, or add `--no-brain` to test only the speech parts.
`--call` plays a whole hands-free call, with interruptions, over a pretend line, and `--call --bots` makes and
switches bots in one. `--line` is the one test
that uses the real microphone and speakers: it talks out loud and checks that it doesn't interrupt itself.
`swift run GucciBot --snapshot some/folder` renders the chat, bot picker, settings and call bar in
light and dark appearances without registering a hotkey or contacting T3 Code. Put an optional
`image.png` or `icon.png` in the folder first to preview an attachment or custom bot icon.
