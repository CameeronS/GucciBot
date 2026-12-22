<img src="rust/app/icons/icon.png" width="128" height="128" alt="GucciBot's icon, a blue glass drop with two eyes">

# GucciBot

Talk to [T3 Code](https://github.com/pingdotgg/t3code) by voice or type in the chat. GucciBot starts
threads, checks on your agents and tells you what's going on.

GucciBot is an independent project. It is not made or endorsed by the T3 Code team.

GucciBot used to be called T3Bot. See [Updating from T3Bot](#updating-from-t3bot).

## Install it with your coding agent

Paste this into Claude Code, T3 Code or another coding agent on the computer where you want GucciBot:

```text
Install GucciBot for me from the latest release of https://github.com/CameeronS/t3bot. Ask before you install
anything, and never click, type or approve anything in my place: tell me what to do instead.

1. Check this computer: GucciBot runs on an Apple silicon Mac with macOS 15 or later, and on 64-bit Windows 10 or 11.
   If it's neither, stop and tell me.
2. Check that T3 Code is installed and its `t3` command works (`t3 --version`; on a Mac it may be in ~/.t3/bin).
   If not, stop and tell me to install T3 Code from https://github.com/pingdotgg/t3code and set up a provider first.
3. Find the newest release at https://api.github.com/repos/CameeronS/t3bot/releases/latest: its version is
   `tag_name`, and its files are under `assets`. No GitHub account is needed. Tell me which version you'll install
   and where, and wait for my OK. If GucciBot is running, ask me to quit it.
4. In a new empty temporary folder, download it:
   - Mac: curl -fL -o GucciBot-mac.zip https://github.com/CameeronS/t3bot/releases/latest/download/GucciBot-mac.zip
   - Windows (PowerShell): the asset whose name ends in `-setup.exe`, e.g.
     $a = (Invoke-RestMethod https://api.github.com/repos/CameeronS/t3bot/releases/latest).assets |
       Where-Object name -like '*-setup.exe'; Invoke-WebRequest $a.browser_download_url -OutFile $a.name
5. Install it:
   - Mac: unzip with `ditto -x -k GucciBot-mac.zip .`, move GucciBot.app to /Applications (replacing an older one, and T3Bot.app if it's there),
     then `xattr -dr com.apple.quarantine /Applications/GucciBot.app`, because the app isn't notarized by Apple yet.
     Open it with `open /Applications/GucciBot.app`.
   - Windows: run the installer with `Start-Process -Wait` in PowerShell. It installs for this user only, without
     administrator rights. If Windows shows "Windows protected your PC", tell me to click "More info" and then
     "Run anyway", because the installer isn't signed yet. Then start GucciBot through Explorer, so it stays open
     after your command ends: explorer.exe "$env:LOCALAPPDATA\GucciBot\guccibot.exe"
6. Delete the downloaded files, then tell me what to expect: the first start downloads a few hundred MB of speech
   models, then GucciBot asks for the microphone (I should allow it) and says how to hold the hotkey to talk
   (Control-Option-Space on a Mac, Ctrl+Alt+Space on Windows). Typing works without a microphone.
```

To build it yourself instead, see below.

## Use it

You need an Apple silicon Mac with macOS 15 or later, Xcode 26 or later, [Rust](https://rustup.rs), and
T3 Code running with at least one provider set up.

```sh
./scripts/build-app.sh
open build/GucciBot.app
```

That's the app in `rust`, which also runs on Windows. The first Swift app, in `Sources`, still builds with
`./scripts/build-swift-app.sh`, into the same place. The two keep their bots in the same folder. The Rust app
starts with the Swift app's settings and keeps its own in that folder's `settings.json`, so you can go back.

The first launch downloads about 550 MB of speech models and asks for microphone access.
If you decline, you can still type and attach images. Allow access in System Settings and
reopen GucciBot when you want to use voice.

- **Hold Control-Option-Space** in any app to talk directly to GucciBot. Release the keys to send
  what you said. Press the hotkey while GucciBot is answering to interrupt it.
  Tap it twice to talk without holding it; tap again to send. Escape calls a recording off.
- **Click the microphone in the message box** to dictate. Words appear as you speak. Click the
  checkmark to keep them in your draft, or × to cancel. GucciBot transcribes on your Mac.
  Click the up arrow or press Return when you're ready to send.
- **Type a message** and press Return to send. Shift-Return adds a line. GucciBot reads replies and news
  aloud only during a hands-free call. Outside one, they appear quietly in chat, even after you use
  the hotkey. Unsent drafts stay with their bot while you switch.
  With Claude Code or Codex, type `/` to pick a skill. The bot runs it in chat. To reuse a workflow,
  ask the bot to save it as a skill. Review the instructions and click **Approve** to save it for that bot only.
- **Click the paperclip** or press Command-O to attach up to eight images. You can also paste a
  screenshot or drag pictures into the window. Click a thumbnail to preview it or the × to remove it.
  Images need a [direct connection](#make-it-fast) to T3 Code and a destination on this Mac.
- **Answer a bot's question** on the card above the message box when it asks you to choose. Click an option or press
  its number, write your own answer, or just type or say it. A bot asks one question at a time, and the card stays
  until you answer, even after a restart.

Open **Settings** with the gear at the bottom of the left sidebar, Command-comma on Mac or Ctrl-comma on Windows.
This page has the voice controls, direct connection and menu bar or system tray option.

Open **Bot settings** in the chat header for **Bot Profile**, **Vault**, **Rules** and **Rounds**.
In **Bot Profile**, edit the bot's skills, name, job, icon, brain and local voice. **Vault** lists the secrets your bots can use without seeing
them, such as API keys, and replaces or forgets them. See [the Vault](rust/README.md#the-vault). Closing the window
leaves GucciBot running.

### Schedule a bot task

**Tasks can change or delete files unattended and use your provider plan.** Open **Rounds → Add Round →
Task or skill** and choose Claude Code, Codex or Antigravity under **Run with**, or say
"Janitor, run the free-disk-space skill every hour" and confirm the readback. A Round keeps its runner when you
change **Settings → Run bots with**.

GucciBot must be running and the computer awake. Tasks skip missed runs. When a command needs
approval, the Round waits up to an hour for your click unless you choose to stop instead.
For a trusted task, choose **Full access** under **Advanced settings → Task permissions**. This can run arbitrary scripts
as your user. Recognized publishing commands require a separate opt-in for that Round.
Under **Advanced settings → T3 Code threads**, let the task read your threads, or also continue ones that stopped because
usage ran out. If that's Claude's usage, run the bots with Codex. The bot posts each report in its chat.
For a skill that uses a token, select your private bot, open **Bot settings → Vault** and choose **Link to**
beside the saved token. Run the skill in chat or a Round. With **Full access**, the bot’s commands can use
linked secrets without asking and can send them to any service. Only link secrets to bots you trust.
Team bots can use **Read-only requests** to fetch an approved URL.
See [Skills and routines](rust/README.md#skills-and-routines) to schedule a bot's own skill or enable a private skill.
See [Rounds](rust/README.md#rounds) for skill folders, permissions, and read-only checks.

### Use an ElevenLabs voice

Speech runs locally by default. In **Settings → Speech**, turn on **Use ElevenLabs**, enter
your API key and voice ID, then choose **Save & enable**. Choose **Test voice** to hear a sample.
All bots on this computer will use that voice. Text they speak, including thread announcements,
goes to ElevenLabs and counts toward your usage there. Microphone audio stays on your computer.

The default is Flash v2.5 with 44.1 kHz MP3 audio. To compare voices, choose **Multilingual v2**
or **Eleven v3** under **ElevenLabs model**, then select **Test voice**. These models may take
longer and use more credits. **Audio format** also offers uncompressed 24 kHz PCM.

The key is stored in macOS Keychain or Windows Credential Manager. Turn off **Use ElevenLabs** to
return to each bot's local voice. **Edit** lets you change the voice ID, replace the key or choose
**Forget key**. If streaming fails, GucciBot uses local speech and shows the problem in Settings.
Choose **Retry** to re-enable streaming.

### Use Gmail

Your bots can look things up in your Gmail and write emails for you to send. Claude Code has to be installed and signed
in, because it reads the mail. The mail it reads goes to Anthropic, under your Claude plan.

**The sign-in hasn't been tried with a real Google account yet.** It's only been tested against a stand-in for Google.

Make your own Google client first. You do this once:

1. Create a project in the [Google Cloud console](https://console.cloud.google.com/projectcreate).
2. Turn on the [Gmail API](https://console.cloud.google.com/apis/library/gmail.googleapis.com) for that project.
3. Open [Google Auth Platform](https://console.cloud.google.com/auth/overview) and choose **Get started**. Enter a name and
   your email address, and choose **External**.
4. Under **Audience**, choose **Publish app**, so that it says **In production**. In **Testing**, Google ends the sign-in
   after seven days.
5. Under **Clients**, create a client of the type **Desktop app** and download its JSON file. Keep that file to yourself,
   and out of any repository.
6. In GucciBot, open **Settings → Gmail**, choose **Connect…** and pick the file. Your browser opens.
7. Google warns that it hasn't verified the app, because it's your own. Choose **Advanced**, go on to it, and allow both
   reading and sending.

GucciBot keeps the sign-in in macOS Keychain or Windows Credential Manager. It doesn't need the file again.

Then ask a bot: "What did Anna write about Friday?" or "Tell Anna I'll be there at ten." The answer appears in the chat.
An email appears there with its recipients, subject and message, and only goes out when you click **Send**. To change it, ask
for another one. GucciBot can't archive, label or delete mail.

To hear about new mail, add an address, a domain or a kind of mail under **Gmail** in Settings. GucciBot looks every four minutes
while it runs, and only for what you added. Answers, unsent emails and new mail are gone when you quit GucciBot.

### Hands-free calls

Click the **Hands-free** phone beside the bot’s name to start a call while keeping the chat open.
The waveform, mute button and red end-call button appear in the header. You can still type and
attach images during a call. GucciBot replies when you pause, and you can talk over it to cut in.
"Mm-hm" and "okay" don't stop it. Hands-free turns off after five quiet minutes and is always off
when the app starts.

A floating bar stays on top of every app, Space and full-screen window during a hands-free call, and whenever the
chat is minimized. Drag it by any part to move it, and it stays where you put it. Click the face to change
bots or threads, the gear for settings, or the speech bubble to reopen chat without ending the call.
Opening another bot's chat doesn't move the call: you keep talking to the bot the bar names. Choose
**Switch to Max** below Max's chat, pick Max from the face on the bar, or ask for Max to take the call there.
When the call ends, you're with the bot whose chat is open.
The microphone button mutes your end while you listen or type. The red phone ends the call.
If you minimize while idle, the green phone starts a call. Minimizing alone starts nothing.
With **Keep microphone ready** on in Settings, the microphone stays open while you're at the computer, so the
hotkey catches your first word. Until you press it, GucciBot only holds the last half second in memory. Mute closes it.
The small x hides the bar, also during a call, which goes on. It's back the next time you leave GucciBot for another app.

### Run bots with Claude Code or Codex

Your bots run in T3 Code unless you choose otherwise. In **Settings → Bots & computer**, **Run bots with** can run them
straight on the Claude Code or Codex on this computer instead.

- Install Claude Code or Codex and sign in to it in a terminal first. GucciBot uses that sign-in and never reads or keeps it.
- You still need T3 Code. Threads your bots start run there, and the bots need the
  [direct connection](#make-it-fast) to see and start them.
- When a command needs your OK, review the exact request and click **Deny** or **Allow once**.
  In chat, **Deny** blocks similar requests until you write to the bot again. In a Round, it applies to that run only.
  When available, **Always allow** saves a rule in the bot's **Rules**, where you can switch it off or remove it.
  Codex runs scripts through GucciBot's managed command tool.
- **Settings → Commands and actions** sets the default for local bots. Choose **Supervised**
  to review requests, **Auto** for model checks, **Auto-accept edits** for file edits, **Full access**
  for unattended commands, or **Read-only** to block command and edit requests. You can override
  the default in a bot's **Rules** and override both settings in a task Round. See [Permissions](rust/README.md#local-permissions).
- Bots on Claude Code or Codex don't sync between your computers.
- Each bot keeps its current chat when you switch runners. A thin line shows where you switched, and with your next message the bot hears
  what was said before that it doesn't know yet.

### Talk to your threads

Call a thread by its title, by a nickname, or just describe it. Try "tell the login thread to add tests".
GucciBot passes your words on as your own message, and keeps talking to that thread until you talk to
GucciBot itself again or 15 minutes pass between voice turns. The floating bar names whoever you're talking to. Pick **Threads** in the composer to change destinations
or return to your bot. If you send a message with images to a thread, the images go with it.

- **Nicknames:** say "call that thread Bob". This changes the thread's title in T3 Code.
- **Answers:** GucciBot speaks up with a short version when the thread finishes or needs you. Say "let me
  know when it's done" to wait for any other thread. You can turn speaking up off in settings. The answer goes to the
  chat of the bot that started the thread, whichever chat you have open.
- **Questions:** when a thread asks you something in T3 Code, GucciBot reads out the question and its options,
  and passes your spoken answer back to it. Approvals still need a click in T3 Code.
- **Your other bots:** ask "what is Scout up to?" and your bot reads Scout's latest messages and tells you.
  Reading changes nothing in Scout's conversation.
- **Alerts:** a bot with a new message, finished work or a question for you gets a dot in the sidebar and the
  tray menu until you open it, and the bot you're talking to mentions it. Bot alerts in settings can turn
  this off or keep it to the dots.
- **Other machines:** threads on linked machines work the same way, once you've pressed Connect.

### Make it yours

Say "call yourself Max, and find a fox for your icon". The brain finds a picture, usually on
[Iconify](https://iconify.design) or elsewhere on the web, or draws one, and GucciBot wears it in its window.
Say "go back to your old name and face", or use settings, to undo it.

GucciBot's own icon comes in thirteen colors. Pick one under **App icon** in settings, and the Dock or taskbar shows it
while GucciBot is open. Choose the current bot there to see its face or picture instead.

Say "use a man's voice", "try a British one" or "sound like the Snow Queen" to change the bot's local voice.

### Give a bot rules

The **Rules** button above the chat opens the bot's rules. Add one there, or say "from now on, never push to main" and
say yes when GucciBot asks. Rules count when the bot is about to do something, not with every message. There are three
kinds:

- **Remember**, such as "Speak in short sentences" or "Never push to main". The bot keeps these in mind and uses them
  when they matter. It hears them at the start of each conversation and whenever they change.
- **Ask first**, such as "Ask before releasing". When the bot runs on Claude Code or Codex, GucciBot asks you before an
  action that matches, even if something else would allow it.
- **Allow automatically**, such as "Run the tests without asking". A matching action goes ahead without asking, unless
  it publishes or an Ask first rule matches. A quick model decides what matches. What you chose
  **Always allow** for is here too.

A new rule's kind comes from its words, and the menu under each rule changes it.

If your bots had rules before this version:

- They're no longer added to every message.
- Each one is sorted into a kind from its wording. "Ask before…" is Ask first, "…without asking" is Allow
  automatically, and anything else is Remember. The Rules panel shows where each one went, and you can change it.
- Nothing is removed.
- A Remember rule reaches the bot when it changes and at the start of each conversation. In a very long conversation an
  agent that condenses its history could lose one.
- Starting threads in T3 Code isn't checked against your rules, and changes to Rounds still need your own yes.

### Have more than one

Say "make me a new bot called Max that helps me cook" or choose **New Bot** in the sidebar or the
menu above the chat. Pick one of twelve icons and thirteen colors, give the bot a name and choose **Create Bot**.
You can start with a suggestion or open **Role & voice** to choose its job and local voice.
Change its icon or upload an image later in **Bot settings → Bot Profile**.

The sidebar lists your bots. In a narrow window, the sidebar button opens the list as a menu.
Click a face or say "let me talk to Max" to
switch. Hover over a name to see the bot's job. Choose **New Bot** to add one, or
right-click a bot to move or delete it. You can also say "delete Max and Chef". GucciBot asks whether you're sure and
deletes them only after you say yes. Use the sidebar button beside the window controls to hide or show
the list. You can still switch bots from the name above the chat when the sidebar is hidden.

Right-click a bot in the sidebar and choose **Add tag** to put a short label like “Chief of staff”
under its name. Choose **Edit tag** to change it. Press Enter to save, or clear the text and press
Enter to remove it. A bot can set or clear its own tag. Only you can change its job.

Bots also hand work to each other. Try "ask Max what I can make with eggs and rice". Max works it out
in the background and the bot you asked tells you the answer. The incoming message appears as a note
in Max's conversation. They do this by themselves too, without asking you first, when another bot's job fits
better. So say in each bot's profile what it does. After six messages between bots they wait for you to say something.
To keep a bot from it, give it a rule such as "don't message other bots".

Drag a bot onto another one in the sidebar to make them a team. They then know they work together and choose
each other first. Drop more bots on a team to add them. To only
keep the sidebar tidy, choose the **New Group** button next to **New Bot** and drag bots in. Double-click a name to
change it. Right-click it to turn a group into a team, or to ungroup the bots.

### Manage a bot's chats

Choose **Chat History** beside **Rules** in the bot's window.

- **New Chat** saves the conversation on this computer and opens an empty chat with the same bot.
  To look something up, ask the same bot "What did we decide about the dashboard in our previous chat?"
- **Agent Starts New Chats** is off by default. Turn it on for a bot to save notes and start fresh
  after a long exchange. If GucciBot can't save the notes, the current chat stays open.
- **Delete History** lets you choose the current chat or an archive. Check the bot and chat before
  confirming. GucciBot removes that chat and its notes. The bot keeps its setup and other chats.
  Your provider can retain its own copy, including threads in T3 Code's archive.

GucciBot can archive only the messages it can read. The same limits apply when you load older messages.

### Read older messages

Scroll to the top of a chat and choose **Load earlier**. The message you were reading stays in place.
When you return to a bot, GucciBot shows the latest page saved on this computer while it checks for new replies.
The saved page includes text and image counts. It leaves out image previews.

- **T3 Code** can read back to the start of the thread when connected through **Settings**.
  The `t3` command alone can only return the latest messages.
- **Claude Code and Codex** can show the history GucciBot saved locally when it ran them directly.
  While either runs the bot, the T3 Code portion is limited to the local copy, up to 400 messages.
  Switch back to T3 Code and connect to read further.

Reading older messages leaves the agent's context and compaction alone.

### Make it fast

For the fastest replies, press **Connect** in settings. On the page that opens, paste a sign-in code from
`t3 auth pairing create --ttl 5m` and pick **Full access**, which GucciBot needs to message its own thread. It
then talks to T3 Code directly instead of launching the `t3` command for every step, and checks all your
linked machines while you're still talking. The approval lasts 30 days. You can remove it in T3 Code
under Settings, Sharing & access. Local voice and text chat also work without it.

### Connect a bot to Notion

Open **Bot settings → Bot Profile → Notion** for a local bot. Access starts **Off** on each computer.

- [**Selected pages**](rust/docs/notion/selected.png). Create a [read-only internal connection](https://developers.notion.com/guides/get-started/authorization)
  for this bot. Share only the intended pages with it, including their subpages. Paste its token only in
  the password field. The bot can search titles and read pages. It has no Calendar access.
- [**Whole Notion**](rust/docs/notion/whole.png). Sign in through [Notion MCP](https://developers.notion.com/guides/mcp/build-mcp-client).
  This grants your workspace access, including [connected calendars](https://developers.notion.com/guides/mcp/tools-calendars-reference).
  GucciBot supports search, reads, creating and renaming pages, listing calendars and events, and creating or
  editing one event at a time. Event changes may send invitations. Delete, move and cancellation are disabled.

Ask your bot directly by voice or type `/notion find project notes`. Reads run automatically.
For a write, review the exact change and choose **Approve once** or **Cancel**. If the result is uncertain,
check Notion before asking again.

GucciBot uses the selected provider's local CLI to plan requests, including when you run your bot through
T3 Code. Choose a Codex, Gemini (Antigravity), or Claude Code model and sign in to that CLI.
Codex and Gemini receive the request in a separate session. GucciBot formats the Notion reply locally.
Claude Code uses a separate reader with tools disabled to summarize the reply. Keep secrets out of requests.

If macOS asks for Keychain access after an update, allow it and choose **Retry**. If the connection
remains unreadable, **Forget connection** lets you remove it and sign in again. Check Notion for
unconfirmed writes first. **Disconnect** also removes the local credential. Revoke access
in Notion too if needed. These controls cover GucciBot's connection only. Commands, other bots, shared history,
T3 threads and external agents can independently access or relay data. They are not sandboxed.

## How it works

| Part | What does it | Where it runs |
|---|---|---|
| Ears | Parakeet TDT 0.6B v2 and Silero VAD, through [FluidAudio](https://github.com/FluidInference/FluidAudio) on a Mac, and Parakeet TDT 0.6B v3 and Silero VAD, through [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) on Windows | Your computer |
| Brain | A normal T3 Code thread, on any provider you've set up there | That provider |
| Mouth | [Phonon 31M](https://github.com/gradium-ai/xn-ptts) by default, or [ElevenLabs](#use-an-elevenlabs-voice) | Your computer, or ElevenLabs when enabled |

Speech recognition runs on your computer. The text of what you say or type and images you send go to
the provider you picked and count toward that plan's limits. Recent image previews are kept in
memory. After you quit, the chat shows how many images were attached.

## Good to know

- **The brain has full access.** Threads started by the `t3` command run in T3 Code's full access
  mode. GucciBot tells the brain to ask before anything destructive, but that is an instruction, not a lock.
  Deleting bots by voice is stricter: the app itself asks you, and a message from another bot can't answer for you.
- **Hands-free hears the whole room.** Speech from a TV or another person goes to the brain as text too. The
  brain is told to ignore what isn't meant for it, but it can guess wrong. With a TV on, press
  **Microphone Mode…** in settings and pick Voice Isolation, or use the hotkey instead.
- **It doesn't hear itself.** In hands-free mode macOS removes GucciBot's voice from the microphone. A little can
  still get through, so GucciBot also ignores anything too faint to be you or that matches its own words.
- **Your bots live in T3 Code too.** Each one is a T3 Code thread with its own name and face, in a group
  called Bots. T3 Code shows a project's icon next to a thread, so each bot gets a small project for it.
  Move a chat out of the group if you like, and GucciBot leaves it there. This needs the direct connection.
- **It tidies up speech.** The brain fixes misheard words and identifies forwarded speech as a
  transcription. For typed messages, it is asked to preserve your wording. The chat shows what it sent.
- **The brain travels light.** Claude loads every plugin and connector each time it wakes, which made
  replies slow. GucciBot turns them off for its own thread only. Threads it starts for you still have them.
- **Waking up costs a little.** T3 Code puts a quiet thread to sleep after two minutes. When you start
  talking again, GucciBot sends it a tiny message so it's awake by the time you finish.
- The Swift app records how long each reply took, never what was said, in
  `~/Library/Application Support/GucciBot/timings.log`.
- English only for now.
- The brain list comes from files T3 Code keeps in `~/.t3/caches`. They aren't a public interface,
  so a T3 Code update could break the list.

## Updating from T3Bot

T3Bot updates itself to GucciBot, and installing GucciBot over T3Bot works too. You keep your bots, chats,
settings, Vault secrets, sign-ins and syncing, and the app keeps updating itself.

- Your bots stay in the folder they're in, `~/Library/Application Support/T3Bot` or `%APPDATA%\T3Bot`. Their
  conversations in T3 Code, Claude Code and Codex know them by that path. A new computer uses a `GucciBot` folder.
- A first bot still called T3Bot is now called GucciBot. Bots you named keep their names.
- On a Mac the app renames itself from T3Bot.app to GucciBot.app the first time it opens, and stays a Login Item if
  it was one. macOS keeps its microphone permission and Keychain items, as the app's identifier, `dev.t3bot.app`,
  stays the same.
- On Windows, installing GucciBot removes T3Bot from the Start menu, the desktop and the list of apps, and opens
  GucciBot at login if T3Bot did.
- Computers with T3Bot and computers with GucciBot sync with each other.

## Develop

The Rust app has its own README in `rust`. For the Swift app:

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

## License

GucciBot is MIT licensed. Phonon 31M is Apache 2.0, Parakeet is CC BY 4.0 and Silero VAD is MIT. They are
downloaded, not included.
