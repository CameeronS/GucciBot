# T3Bot

Talk to [T3 Code](https://github.com/pingdotgg/t3code). Hold a key, say what you want, and T3Bot
starts threads, checks on your agents and tells you what's going on.

T3Bot is an independent project. It is not made or endorsed by the T3 Code team.

## Use it

You need an Apple silicon Mac with macOS 15 or later, Xcode 26 or later, and T3 Code running with
at least one provider set up.

```sh
./scripts/build-app.sh
open build/T3Bot.app
```

The first launch downloads about 550 MB of speech models and asks for the microphone. Then talk in
whichever way suits you:

- **Hotkey:** hold **Control-Option-Space** in any app, talk, and let go. You can change it in settings.
- **Button:** click **Talk**, then **Send**.
- **Hands-free:** turn it on and talk like you're on the phone. T3Bot replies once you pause, and you can
  talk over it to cut in. "Mm-hm" and "okay" don't stop it. It turns itself off after five quiet minutes,
  and is always off when the app starts.

The hotkey also interrupts T3Bot while it's talking. Settings for the brain, voice, hotkey and
pause length sit beside the conversation. Closing the window leaves T3Bot in the menu bar.

### Talk to your threads

Call a thread by its title, by a nickname, or just describe it: "tell the login thread to add tests".
T3Bot passes your words on as your own message, and keeps talking to that thread until you say "back to
T3Bot" or 15 minutes pass. The window always shows who you're talking to, and you can switch there too.

- **Nicknames:** say "call that thread Bob". This changes the thread's title in T3 Code.
- **Answers:** T3Bot speaks up with a short version when the thread finishes or needs you. Say "let me
  know when it's done" to wait for any other thread. You can turn speaking up off in settings.
- **Other machines:** threads on linked machines work the same way, once you've pressed Connect.

### Make it yours

Say "call yourself Max, and find a fox for your icon". The brain finds a picture, usually on
[Iconify](https://iconify.design) or elsewhere on the web, or draws one, and T3Bot wears it in its window and in the Dock
while it's open. The app in Finder keeps its own name and icon. Say "go back to your old name and face",
or use settings, to undo it.

### Have more than one

Say "make me a new bot called Max that helps me cook", or press **New Bot**. Each bot has its own name, job,
voice, icon, brain and conversation. Say "let me talk to Max", or click it in the list, to switch. You talk to
one bot at a time. Right-click a bot to delete it.

Bots can also message each other: "ask Max what I can make with eggs and rice". Max works it out in the background
and the bot you asked tells you the answer. The message shows up in Max's conversation too.

### Make it fast

For the fastest replies, press **Connect** in settings. On the page that opens, paste a sign-in code from
`t3 auth pairing create --ttl 5m` and pick **Full access**, which T3Bot needs to message its own thread. It
then talks to T3 Code directly instead of launching the `t3` command for every step, and checks all your
linked machines while you're still talking. The approval lasts 30 days. You can remove it in T3 Code
under Settings, Sharing & access. Without it T3Bot still works, only slower.

## How it works

| Part | What does it | Where it runs |
|---|---|---|
| Ears | Parakeet TDT 0.6B v2 and Silero VAD, through [FluidAudio](https://github.com/FluidInference/FluidAudio) | Your Mac |
| Brain | A normal T3 Code thread, on any provider you've set up there | That provider |
| Mouth | [Phonon 31M](https://github.com/gradium-ai/xn-ptts) | Your Mac |

Your voice never leaves your Mac. The text of what you said goes to the provider you picked, like
any message you type in T3 Code, and counts toward that plan's limits.

## Good to know

- **The brain has full access.** Threads started by the `t3` command run in T3 Code's full access
  mode. T3Bot tells the brain to ask before anything destructive, but that is an instruction, not a lock.
- **Hands-free hears the whole room.** Speech from a TV or another person goes to the brain as text too. The
  brain is told to ignore what isn't meant for it, but it can guess wrong. With a TV on, press
  **Microphone Mode…** in settings and pick Voice Isolation, or use the hotkey instead.
- **It doesn't hear itself.** In hands-free mode macOS removes T3Bot's voice from the microphone. A little can
  still get through, so T3Bot also ignores anything too faint to be you or that matches its own words.
- **Your chat with T3Bot stays in T3Bot.** It is a T3 Code thread underneath, so T3Bot snoozes it while
  you talk and archives it after two quiet minutes. You can still find it in T3 Code under Settings,
  Archive. This needs the direct connection. Without it, the chat shows in T3 Code's sidebar.
- **It tidies up what you said.** Before passing a message on, the brain fixes misheard words. The
  conversation shows exactly what was sent, and the message says it was spoken.
- **The brain travels light.** Claude loads every plugin and connector each time it wakes, which made
  replies slow. T3Bot turns them off for its own thread only. Threads it starts for you still have them.
- **Waking up costs a little.** T3 Code puts a quiet thread to sleep after two minutes. When you start
  talking again, T3Bot sends it a tiny message so it's awake by the time you finish.
- `~/Library/Application Support/T3Bot/timings.log` records how long each reply took, never what was said.
- English only for now.
- The brain list comes from files T3 Code keeps in `~/.t3/caches`. They aren't a public interface,
  so a T3 Code update could break the list.

## Develop

```sh
swift test
build/T3Bot.app/Contents/MacOS/T3Bot --self-test "What's running right now?"
```

The self-test runs the whole loop with no microphone or sound, using a real T3 Code thread. Set
`T3BOT_MODEL=codex/gpt-6.1-terra` to try another brain, or add `--no-brain` to test only the speech parts.
`--call` plays a whole hands-free call, with interruptions, over a pretend line, and `--call --bots` makes and
switches bots in one. `--line` is the one test
that uses the real microphone and speakers: it talks out loud and checks that it doesn't interrupt itself.
`swift run T3Bot --snapshot some/folder` draws the window in a few states.

## License

T3Bot is MIT licensed. Phonon 31M is Apache 2.0, Parakeet is CC BY 4.0 and Silero VAD is MIT. They are
downloaded, not included.
