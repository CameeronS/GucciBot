<img src="rust/app/icons/icon.png" width="128" height="128" alt="GucciBot's icon, a blue glass drop with two eyes">

# GucciBot

A desktop assistant for Mac and Windows that you talk or type to. Its bots run on your Claude Code or Codex. Connect
[T3 Code](https://github.com/pingdotgg/t3code) and they also start threads there, check on your agents and tell you what's
going on.

GucciBot is an independent project. It is not made or endorsed by the T3 Code team.

## Install

You need an Apple silicon Mac (macOS 15+) or a 64-bit Windows 10/11 PC, with Claude Code or Codex installed and signed in.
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
- **Connections.** Gmail, Notion, ElevenLabs voices and your other computers.

## Documentation

- [Installation guide](docs/install.md)
- [User guide](docs/guide.md)
- [Connecting devices](docs/connecting-devices.md)
- [Bot bundles and tools](docs/bot-bundles-and-tools.md)
- [Developer README](rust/README.md)

## Before you use it

- What you type or say, and images you send, go to the AI provider you picked and count toward its limits.
- Bots can act on your computer. Threads started with the `t3` command have full access, and asking before anything
  destructive is an instruction to the model, not a lock. Read [Good to know](docs/guide.md#good-to-know).

## License

GucciBot is MIT licensed. Phonon 31M is Apache 2.0, Parakeet is CC BY 4.0 and Silero VAD is MIT. They are
downloaded, not included.
