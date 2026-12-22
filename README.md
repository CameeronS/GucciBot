<img src="rust/app/icons/icon.png" width="128" height="128" alt="GucciBot's icon, a blue glass drop with two eyes">

# GucciBot

A desktop assistant for Mac and Windows that you talk or type to. Its bots run on your Claude Code or Codex. Connect
[T3 Code](https://github.com/pingdotgg/t3code) and they also start threads there, check on your agents and tell you what's
going on.

GucciBot is an independent project. It is not made or endorsed by the T3 Code team.

## Install

You need an Apple silicon Mac (macOS 15+) or a 64-bit Windows 10/11 PC, with Claude Code or Codex installed.
T3 Code is optional, and can run the bots instead.

**Mac**, in Terminal:

```sh
curl -fL -o /tmp/GucciBot-mac.zip https://github.com/CameeronS/GucciBot/releases/latest/download/GucciBot-mac.zip
rm -rf /Applications/GucciBot.app
ditto -x -k /tmp/GucciBot-mac.zip /Applications
rm /tmp/GucciBot-mac.zip
open /Applications/GucciBot.app
```

**Windows**, in PowerShell:

```powershell
$release = Invoke-RestMethod https://api.github.com/repos/CameeronS/GucciBot/releases/latest
$asset = $release.assets | Where-Object name -like '*-setup.exe'
$setup = "$env:TEMP\$($asset.name)"
Invoke-WebRequest $asset.browser_download_url -OutFile $setup
Start-Process $setup -Wait
Remove-Item $setup
explorer.exe "$env:LOCALAPPDATA\GucciBot\guccibot.exe"
```

The [installation guide](docs/install.md) covers the first start, updating, uninstalling, installing with a coding
agent and building from source.

## What it does

- **Voice and chat.** Hold a hotkey in any app to talk, make hands-free calls, dictate or type. Speech is recognized on
  your computer.
- **Your threads.** Start, follow and answer T3 Code threads by name.
- **Several bots.** Each has its own job, face, voice, chat, notes and rules. They hand work to each other and can be
  put in teams.
- **Your choice of agent.** Run bots in T3 Code, or directly on Claude Code, Codex or Gemini (Antigravity).
- **Scheduled work.** Rounds run a task or skill hourly, daily, weekly or on an interval.
- **Safe secrets.** The Vault lets bots use API keys without seeing them.
- **Plugins.** Connect T3 Code, Notion, Gmail, Outlook and ElevenLabs in one place, each with a button that takes you through it.

## Plugins

Click **Plugins** in the sidebar and **Connect** beside the one you want.

| Plugin | What your bots can do with it | What you need |
|---|---|---|
| [T3 Code](docs/guide.md#t3-code) | Start, follow and answer threads, and live on your other computers | T3 Code on this computer. Optional |
| [Notion](docs/guide.md#notion) | Find and read pages, and change them once you approve | A Notion sign-in, or a token for selected pages |
| [Gmail](docs/guide.md#gmail) | Answer questions about your mail, and write emails you send with a click | Your own free Google client, and Claude Code |
| [Outlook](docs/guide.md#outlook) | The same for mail and calendar, and events you add with a click | Your own free [Microsoft app](docs/outlook.md), and Claude Code |
| [ElevenLabs](docs/guide.md#elevenlabs) | Speak with a voice from your account | An API key and a voice ID |

## Documentation

- [Installation guide](docs/install.md)
- [User guide](docs/guide.md)
- [Connecting Outlook](docs/outlook.md)
- [Connecting devices](docs/connecting-devices.md)
- [A home on a VM](docs/home-server.md)
- [Bot bundles and tools](docs/bot-bundles-and-tools.md)
- [Developer README](rust/README.md)

## Before you use it

- What you type or say, and images you send, go to the AI provider you picked and count toward its limits.
- Bots can act on your computer. Threads started with the `t3` command have full access, and asking before anything
  destructive is an instruction to the model, not a lock. Read [Good to know](docs/guide.md#good-to-know).

## License

GucciBot is MIT licensed. Phonon 31M is Apache 2.0, Parakeet is CC BY 4.0 and Silero VAD is MIT. They are
downloaded, not included.
