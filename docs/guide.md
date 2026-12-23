# Using GucciBot

How to use each part of GucciBot. To install it, see the [installation guide](install.md).

## Talking and typing

- **Hold Control-Option-Space** in any app to talk directly to GucciBot. Release the keys to send
  what you said. Press the hotkey while GucciBot is answering to interrupt it.
  Tap it twice to talk without holding it; tap again to send. Escape calls a recording off.
- **Press Command-K** (Ctrl-K on Windows) to search commands and switch bots.
- **Long replies** with Markdown have an **Open reader** button for a wider view.
- **Click the microphone in the message box** to dictate. Words appear as you speak. Click the
  checkmark to keep them in your draft, or × to cancel. GucciBot transcribes on your Mac.
  Click the up arrow or press Return when you're ready to send.
- **Type a message** and press Return to send. Shift-Return adds a line. GucciBot reads replies and news
  aloud only during a hands-free call. Outside one, they appear quietly in chat, even after you use
  the hotkey. Unsent drafts stay with their bot while you switch.
  With Claude Code or Codex, type `/` anywhere in a message to pick a skill. At the start, the bot runs it in chat.
  Further on, it uses the skill the way you ask, as in "create a bot that runs /release-check". To reuse a workflow,
  ask the bot to save it as a skill. Review the instructions and click **Approve** to save it for that bot only.
- **Click the paperclip** or press Command-O to attach up to eight images. You can also paste a
  screenshot or drag pictures into the window. Click a thumbnail to preview it or the × to remove it.
  Images need a [connection](#t3-code) to T3 Code and a destination on this Mac.
- **Answer a bot's question** on the card above the message box when it asks you to choose. Click an option or press
  its number, write your own answer, or just type or say it. A bot asks one question at a time, and the card stays
  until you answer, even after a restart.

## Settings

Open **Settings** with the gear at the bottom of the left sidebar, Command-comma on Mac or Ctrl-comma on Windows.
This page has the voice controls, which agent runs your bots, and the menu bar or system tray option. What bots can use
outside GucciBot is under [Plugins](#plugins), right above it.

Open **Bot settings** in the chat header for **Bot Profile**, **Vault**, **Rules** and **Rounds**.
In **Bot Profile**, edit the bot's skills, name, job, icon, brain and local voice. **Vault** lists the secrets your bots can use without seeing
them, such as API keys, and replaces or forgets them. See [the Vault](../rust/README.md#the-vault). Closing the window
leaves GucciBot running.

On a Mac, **Quit GucciBot** (Command-Q) also leaves the bots running, so Rounds and messages go on. It ends a call and
takes GucciBot out of the Dock. Its icon stays in the menu bar, even with that option off. Open GucciBot again from
there or from Applications. **Quit and Stop Bots** (Option-Command-Q, or in the menu bar icon's menu) ends everything.
Logging out or shutting down does too.

## Schedule a bot task

**Tasks can change or delete files unattended and use your provider plan.** Open **Rounds → Add Round →
Task or skill** and choose Claude Code, Codex or Antigravity under **Run with**, or say
"Janitor, run the free-disk-space skill every hour" and confirm the readback. A Round keeps its runner when you
change **Settings → Run bots with**.

GucciBot must be running and the computer awake. Tasks skip missed runs. When a command needs
approval, the Round waits up to an hour for your click unless you choose to stop instead.
For a trusted task, choose **Full access** under **Advanced settings → Task permissions**. This can run arbitrary scripts
as your user. Recognized publishing commands require a separate opt-in for that Round.
Under **Advanced settings → T3 Code threads**, let the task read your threads, or also continue ones that stopped because
usage ran out. If that's Claude's usage, choose Codex under **Run with**. The bot posts each report in its chat.
For a skill that uses a token, select your private bot, open **Bot settings → Vault** and choose **Link to**
beside the saved token. Run the skill in chat or a Round. With **Full access**, the bot’s commands can use
linked secrets without asking and can send them to any service. Only link secrets to bots you trust.
Team bots can use **Read-only requests** to fetch an approved URL.
See [Skills and routines](../rust/README.md#skills-and-routines) to schedule a bot's own skill or enable a private skill.
See [Rounds](../rust/README.md#rounds) for skill folders, permissions, and read-only checks.

## Plugins

Everything your bots can use outside GucciBot is in one place. Click **Plugins** at the bottom of the left sidebar, or press
Command-K (Ctrl-K on Windows) and type its name. In a narrow window, it's in **Settings**. Each plugin has one button:

- **Connect** takes you through it, one step at a time.
- **Manage** shows who it's connected as, which bots may use it and its options. **Disconnect** is there too.
- **Reconnect** is there when something is wrong. The card says what. Usually you only sign in again.

You can close the steps while your browser is open. The sign-in goes on, and the card shows how it went. Sign-ins and keys
stay in macOS Keychain or Windows Credential Manager. To see what one bot may use, open **Bot settings → Bot Profile →
Plugins**.

<a id="make-it-fast"></a>

### T3 Code

Optional. Connect it so your bots can start, follow and answer threads. It also makes replies faster when the bots themselves
run in T3 Code, and lets you send them images.

1. Click **Connect** beside **T3 Code**.
2. Run `t3 auth pairing create --ttl 5m` in a terminal. It gives you a code that works for five minutes.
3. Choose **Open T3 Code**. Paste the code on the page that opens and pick **Full access**, which GucciBot needs to write in its
   own threads.

The approval lasts 30 days. You can end it in T3 Code under **Settings → Sharing & access**.

<a id="other-computers"></a>

#### Your other computers

**Manage** on the T3 Code card links GucciBot to another Mac, PC or Linux machine, so a bot can live there. Choose **Link a
computer…** and type the code from the other computer, or its address and secret. Then pick it in **Bot settings → Bot Profile →
Home environment**. This needs your own small server on Cloudflare and `guccibot-node` on the other computer, both set up from
this repository. See [Connecting devices](connecting-devices.md).

Without that, chats sync through T3 Code, once the computers are linked in it and GucciBot is connected to it on each. That
only works for bots run with T3 Code. A new install may pick Claude Code or Codex, so on a new computer choose **T3 Code**
under **Settings → Run bots with** to get those bots. Updating GucciBot doesn't change what an existing install uses.

**Try again** looks for a computer that couldn't be reached. **Link again…** is for one that doesn't accept the link any more.
When you unlink a computer, the bots that live there move back to this one.

### Notion

Each bot has a connection of its own, and none at first.

1. Click **Connect** beside **Notion** and pick the bot.
2. Choose how much it may see:
   - [**Selected pages**](../rust/docs/notion/selected.png). It can search titles and read the pages you share with it, and their
     subpages. It can't see calendars. **Open Notion integrations** takes you to where you create a
     [read-only internal integration](https://developers.notion.com/guides/get-started/authorization). Pick the pages there,
     and paste its token only in the password field.
   - [**Whole Notion**](../rust/docs/notion/whole.png). You sign in through
     [Notion MCP](https://developers.notion.com/guides/mcp/build-mcp-client) in your browser. The bot can use everything you can,
     including [connected calendars](https://developers.notion.com/guides/mcp/tools-calendars-reference). GucciBot supports
     search, reads, creating and renaming pages, listing calendars and events, and creating or editing one event at a time.
     Event changes may send invitations. Delete, move and cancellation are off.

Ask your bot by voice or type `/notion find project notes`. Reads run right away. For a change, check exactly what it writes and
choose **Approve once** or **Cancel**. If GucciBot isn't sure a change went through, look in Notion before you ask again.

To add to a page, give its exact title or a link, as in `/notion add this to the page Trip`. If no page has that title, GucciBot
offers to create it. If several do, it asks which one you mean.

GucciBot uses the selected provider's local CLI to plan requests, including when you run your bot through T3 Code. Choose a
Codex, Gemini (Antigravity) or Claude Code model and sign in to that CLI. Codex and Gemini receive the request in a separate
session, and GucciBot shows Notion's reply on this computer. Claude Code sums the reply up with its tools off. Keep secrets out
of requests.

**Manage** lists all bots, with **Connect**, **Change** and **Disconnect** for each. If macOS asks for Keychain access after an
update, allow it and choose **Try again**. If a connection stays unreadable, **Forget connection** removes it so you can connect
again. Look in Notion for changes that may have gone through first. You can also end the access in Notion. This only covers
GucciBot's own connection. Commands, other bots, shared history, T3 threads and other agents can read or pass on data by
themselves. They are not sandboxed.

<a id="use-gmail"></a>

### Gmail

Your bots can look things up in your Gmail and write emails for you to send. Claude Code has to be installed and signed
in, because it reads the mail. The mail it reads goes to Anthropic, under your Claude plan.

**The sign-in hasn't been tried with a real Google account yet.** It's only been tested against a stand-in for Google.

You need your own Google client, which is free. You make it once, and **Connect** opens each page for you:

1. Create a project in the [Google Cloud console](https://console.cloud.google.com/projectcreate).
2. Turn on the [Gmail API](https://console.cloud.google.com/apis/library/gmail.googleapis.com) for that project.
3. Open [Google Auth Platform](https://console.cloud.google.com/auth/overview) and choose **Get started**. Enter a name and
   your email address, and choose **External**.
4. Under [**Audience**](https://console.cloud.google.com/auth/audience), choose **Publish app**, so that it says **In
   production**. In **Testing**, Google ends the sign-in after seven days.
5. Under [**Clients**](https://console.cloud.google.com/auth/clients/create), create a client of the type **Desktop app** and
   download its JSON file. Keep that file to yourself, and out of any repository.
6. Choose that file in GucciBot. Your browser opens. If you have the file already, **I have the client file** skips to this.
7. Google warns that it hasn't verified the app, because it's your own. Choose **Advanced**, go on to it, and allow both
   reading and sending.

GucciBot doesn't need the file again.

Then ask a bot: "What did Anna write about Friday?" or "Tell Anna I'll be there at ten." The answer appears in the chat.
An email appears there with its recipients, subject and message, and only goes out when you click **Send**. To change it, ask
for another one. GucciBot can't archive, label or delete mail.

Under **Manage**, turn off the bots that may not use Gmail. To hear about new mail, add an address, a domain or a kind of mail
there. GucciBot looks every four minutes while it runs, and only for what you added. Answers, unsent emails and new mail are gone
when GucciBot stops.

### Outlook

Your bots can look things up in your Outlook mail and calendar. If you allow it, they also write emails and events for you to
send or add. It works with personal Microsoft accounts and those from work or school, and Claude Code reads the mail as it does
for Gmail.

1. Click **Connect** beside **Outlook**. **Open Microsoft Entra** takes you to the form for registering your own app, with what
   to fill in beside it. You do this once. [Connecting Outlook](outlook.md) has every step.
2. Paste the **Application (client) ID** of your app.
3. Choose what bots may do. **Read mail and calendar** can't send or add anything. **Read, and send or add when I click** lets
   them write emails and events too.
4. Sign in with Microsoft in your browser.

Then ask a bot: "What's on my calendar on Friday?" or "Put lunch with Anna on Friday at noon." An event appears in the chat with
its time, place, guests and notes, and is only added when you click **Add**. Guests get their invitation then.

You can change what bots may do under **Manage**. To allow more, Microsoft asks you once more in your browser. New mail and the
switch for each bot work as they do for Gmail.

<a id="use-an-elevenlabs-voice"></a>

### ElevenLabs

Speech runs on your computer by default. To use a voice from your own ElevenLabs account, click **Connect** beside
**ElevenLabs**, paste a voice ID, then your API key. **Test voice** plays a sample.

All bots on this computer will use that voice. Text they speak, including thread announcements, goes to ElevenLabs and counts
toward your usage there. Microphone audio stays on your computer.

The default is Flash v2.5 with 44.1 kHz MP3 audio. To compare voices, choose **Multilingual v2** or **Eleven v3** under **Manage →
ElevenLabs model**, then **Test voice**. These models may take longer and use more credits. **Audio format** also offers
uncompressed 24 kHz PCM.

Under **Manage**, turn off **Use ElevenLabs** to go back to each bot's local voice, or choose **Forget key** to remove it. If
streaming fails, GucciBot uses local speech and the card says why. Choose **Try again** to turn streaming back on.

## Hands-free calls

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

## Run bots with Claude Code or Codex

On a new install, GucciBot asks what should run your bots and which model to start with. If you had GucciBot before, they
stay where they were. **Settings → Run bots with** changes it, also to T3 Code.

- Install Claude Code or Codex first. If you aren't signed in, press **Sign in** and finish in your browser. Claude Code or
  Codex keeps the sign-in, and GucciBot never reads it. If the browser doesn't open, **Browser didn't open?** has the link.
- T3 Code is optional. [Connect it](#t3-code) to let your bots start, follow and answer threads there. Without it, a
  bot does the work itself, coding too.
- When a command needs your OK, review the exact request and click **Deny** or **Allow once**.
  In chat, **Deny** blocks similar requests until you write to the bot again. In a Round, it applies to that run only.
  When available, **Always allow** saves a rule in the bot's **Rules**, where you can switch it off or remove it.
  Codex runs scripts through GucciBot's managed command tool.
- **Settings → Commands and actions** sets the default for local bots. Choose **Supervised**
  to review requests, **Auto** for model checks, **Auto-accept edits** for file edits, **Full access**
  for unattended commands, or **Read-only** to block command and edit requests. You can override
  the default in a bot's **Rules** and override both settings in a task Round. See [Permissions](../rust/README.md#local-permissions).
- Bots on Claude Code or Codex don't sync through T3 Code. To use them across computers, see
  [Your other computers](#your-other-computers).
- Each bot keeps its current chat when you switch runners. A thin line shows where you switched, and with your next message the bot hears
  what was said before that it doesn't know yet.

## Talk to your threads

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
- **Other machines:** threads on linked machines work the same way, once T3 Code is connected under **Plugins**.

## Make it yours

Say "call yourself Max, and find a fox for your icon". The brain finds a picture, usually on
[Iconify](https://iconify.design) or elsewhere on the web, or draws one, and GucciBot wears it in its window.
Say "go back to your old name and face", or use settings, to undo it.

GucciBot's own icon comes in thirteen colors. Pick one under **App icon** in settings, and the Dock or taskbar shows it
while GucciBot is open. Choose the current bot there to see its face or picture instead.

Say "use a man's voice", "try a British one" or "sound like the Snow Queen" to change the bot's local voice.

## Give a bot rules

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

## Have more than one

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

## Manage a bot's chats

Choose **Chat History** beside **Rules** in the bot's window.

- **New Chat** saves the conversation on this computer and opens an empty chat with the same bot.
  To look something up, ask the same bot "What did we decide about the dashboard in our previous chat?"
- **Agent Starts New Chats** is off by default. Turn it on for a bot to save notes and start fresh
  after a long exchange. If GucciBot can't save the notes, the current chat stays open.
- **Delete History** lets you choose the current chat or an archive. Check the bot and chat before
  confirming. GucciBot removes that chat and its notes. The bot keeps its setup and other chats.
  Your provider can retain its own copy, including threads in T3 Code's archive.

GucciBot can archive only the messages it can read. The same limits apply when you load older messages.

## What a bot knows

In **Bot settings → Bot Profile**:

- **Notebook** lists the notes the bot keeps across chats and Rounds. Delete any you don't want.
- **Brain** and **Reasoning** choose the model and how hard it thinks.
- **Attached folders** are project folders the bot can work in. Under **Workspace only** permissions, it runs commands
  and edits inside its workspace and these folders without asking, and asks first for anything outside.

## Share a bot

**Export bundle** in **Bot Profile** copies a bot's setup as JSON. To create a bot from one, choose **New Bot →
Import bundle…**. Imported Rounds start paused. See [the bundle format](bot-bundles-and-tools.md).

## Read older messages

Scroll to the top of a chat and choose **Load earlier**. The message you were reading stays in place.
When you return to a bot, GucciBot shows the latest page saved on this computer while it checks for new replies.
The saved page includes text and image counts. It leaves out image previews.

- **T3 Code** can read back to the start of the thread when connected under **Plugins**.
  The `t3` command alone can only return the latest messages.
- **Claude Code and Codex** can show the history GucciBot saved locally when it ran them directly.
  While either runs the bot, the T3 Code portion is limited to the local copy, up to 400 messages.
  Switch back to T3 Code and connect to read further.

Reading older messages leaves the agent's context and compaction alone.

## How it works

| Part | What does it | Where it runs |
|---|---|---|
| Ears | Parakeet TDT 0.6B v2 and Silero VAD, through [FluidAudio](https://github.com/FluidInference/FluidAudio) on a Mac, and Parakeet TDT 0.6B v3 and Silero VAD, through [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) on Windows | Your computer |
| Brain | A normal T3 Code thread, on any provider you've set up there | That provider |
| Mouth | [Phonon 31M](https://github.com/gradium-ai/xn-ptts) by default, or [ElevenLabs](#elevenlabs) | Your computer, or ElevenLabs when enabled |

Speech recognition runs on your computer. The text of what you say or type and images you send go to
the provider you picked and count toward that plan's limits. Recent image previews are kept in
memory. After GucciBot stops, the chat shows how many images were attached.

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
