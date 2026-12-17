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
- **Hands-free:** turn it on and just talk. T3Bot replies once you pause, and closes the microphone
  while it answers. It turns itself off after five quiet minutes, and is always off when the app starts.

Press the hotkey while T3Bot is talking to interrupt it. Settings for the brain, voice, hotkey and
pause length sit beside the conversation. Closing the window leaves T3Bot in the menu bar.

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
- **Hands-free hears the whole room.** Everything it picks up goes to the brain as text. The brain is
  told to ignore what isn't meant for it, but it can guess wrong.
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
`swift run T3Bot --snapshot some/folder` draws the window in a few states.

## License

T3Bot is MIT licensed. Phonon 31M is Apache 2.0, Parakeet is CC BY 4.0 and Silero VAD is MIT. They are
downloaded, not included.
