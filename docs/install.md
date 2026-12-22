# Installing GucciBot

## What you need

- An Apple silicon Mac with macOS 15 or later, or a 64-bit Windows 10 or 11 PC.
- [Claude Code](https://claude.com/claude-code) or [Codex](https://github.com/openai/codex). Your bots run on it. Check
  with `claude --version` or `codex --version`. You can sign in to it from GucciBot.
- [T3 Code](https://github.com/pingdotgg/t3code) is optional. Connected, it lets your bots start, follow and answer
  threads. It can also run the bots itself, in place of Claude Code and Codex, once it has a provider set up.

## Mac

If GucciBot is running, press Option-Command-Q in it or choose **Quit** from its menu bar icon, as Command-Q leaves the
bots running. Then paste this into Terminal. The same commands update it.

```sh
curl -fL -o /tmp/GucciBot-mac.zip https://github.com/CameeronS/GucciBot/releases/latest/download/GucciBot-mac.zip
rm -rf /Applications/GucciBot.app
ditto -x -k /tmp/GucciBot-mac.zip /Applications
rm /tmp/GucciBot-mac.zip
open /Applications/GucciBot.app
```

If you download the zip in a browser instead, macOS may refuse to open the app. Move it to Applications and run
`xattr -dr com.apple.quarantine /Applications/GucciBot.app`.

## Windows

Quit GucciBot if it's running, then paste this into PowerShell. The same commands update it.

```powershell
$release = Invoke-RestMethod https://api.github.com/repos/CameeronS/GucciBot/releases/latest
$asset = $release.assets | Where-Object name -like '*-setup.exe'
$setup = "$env:TEMP\$($asset.name)"
Invoke-WebRequest $asset.browser_download_url -OutFile $setup
Start-Process $setup -Wait
Remove-Item $setup
explorer.exe "$env:LOCALAPPDATA\GucciBot\guccibot.exe"
```

It installs for your user only, without administrator rights. The installer isn't signed, so if Windows says
"Windows protected your PC", click **More info** and then **Run anyway**.

## Linux

There's no app for Linux, but your bots can live there, such as on a VM that's always on. See
[A home on a VM](home-server.md).

## First start

1. Choose a provider. GucciBot lists Claude Code and Codex, and Gemini (Antigravity) and T3 Code if they're set up. If you
   aren't signed in to one, press **Sign in** and finish in your browser. If you've just installed one, press
   **Check again**.
2. Pick the starting model and press **Start**. Change the provider any time under **Settings → Run bots with**, and a
   bot's model under **Brain** in its **Bot Profile**.
3. GucciBot downloads about 550 MB of speech models. Allow the microphone when asked. Without it you can still type.
4. Hold **Control-Option-Space** (Mac) or **Ctrl+Alt+Space** (Windows) to talk, and release to send.
5. If you use T3 Code, open **Plugins** and choose **Connect** beside **T3 Code**. It takes you through it.

## Updating

GucciBot checks for new versions itself. Choose **Update & restart** when it appears, or run the install commands again.

## Uninstalling

Mac, after quitting it the same way as for an install:

```sh
rm -rf /Applications/GucciBot.app
```

Your bots and settings stay in `~/Library/Application Support/GucciBot` (`T3Bot` if you had the app under its old
name). Delete that folder to remove them too. Saved secrets stay in your Keychain.

Windows: remove GucciBot under **Settings → Apps → Installed apps**. Tick **Delete the application data** to remove
your bots and settings too.

## Let your coding agent install it

Paste this into Claude Code, T3 Code or another coding agent on the computer where you want GucciBot:

```text
Install GucciBot for me from the latest release of https://github.com/CameeronS/GucciBot. Ask before you install
anything, and never click, type or approve anything in my place: tell me what to do instead.

1. Check this computer: GucciBot runs on an Apple silicon Mac with macOS 15 or later, and on 64-bit Windows 10 or 11.
   If it's neither, stop and tell me.
2. Check that Claude Code or Codex is installed (`claude --version`, `codex --version`). GucciBot runs its bots on
   either, and can sign me in to it. If neither is there, check for T3 Code (`t3 --version`; on a Mac it may be in
   ~/.t3/bin), which works too once it has a provider set up. If there's none of the three, stop and tell me to install
   Claude Code or Codex first. Don't ask me to install T3 Code: it's optional.
3. Find the newest release at https://api.github.com/repos/CameeronS/GucciBot/releases/latest: its version is
   `tag_name`, and its files are under `assets`. No GitHub account is needed. Tell me which version you'll install
   and where, and wait for my OK. If GucciBot is running, ask me to quit it: on a Mac
   with Option-Command-Q or from its menu bar icon, as Command-Q leaves the bots running.
4. In a new empty temporary folder, download it:
   - Mac: curl -fL -o GucciBot-mac.zip https://github.com/CameeronS/GucciBot/releases/latest/download/GucciBot-mac.zip
   - Windows (PowerShell): the asset whose name ends in `-setup.exe`, e.g.
     $a = (Invoke-RestMethod https://api.github.com/repos/CameeronS/GucciBot/releases/latest).assets |
       Where-Object name -like '*-setup.exe'; Invoke-WebRequest $a.browser_download_url -OutFile $a.name
5. Install it:
   - Mac: unzip with `ditto -x -k GucciBot-mac.zip .`, move GucciBot.app to /Applications (replacing an older one, and T3Bot.app if it's there),
     then `xattr -dr com.apple.quarantine /Applications/GucciBot.app`, because the app isn't notarized by Apple yet.
     Open it with `open /Applications/GucciBot.app`.
   - Windows: run the installer with `Start-Process -Wait` in PowerShell. It installs for this user only, without
     administrator rights. If Windows shows "Windows protected your PC", tell me to click "More info" and then
     "Run anyway", because the installer isn't signed yet. Then start GucciBot through Explorer, so it stays open
     after your command ends: explorer.exe "$env:LOCALAPPDATA\GucciBot\guccibot.exe"
6. Delete the downloaded files, then tell me what to expect: at the first start I choose Claude Code or Codex, signing in
   if I have to, and a model. Then GucciBot downloads a few hundred MB of speech models, asks for the microphone (I should allow it) and says how to hold the hotkey to talk
   (Control-Option-Space on a Mac, Ctrl+Alt+Space on Windows). Typing works without a microphone.
```

## Build from source

On a Mac you need Xcode 26 or later and [Rust](https://rustup.rs):

```sh
git clone https://github.com/CameeronS/GucciBot.git
cd GucciBot
./scripts/build-app.sh
open build/GucciBot.app
```

For Windows and development builds, see the [developer README](../rust/README.md#windows).

## Coming from T3Bot

T3Bot updates itself to GucciBot, and installing GucciBot over T3Bot works too. You keep your bots, chats,
settings, Vault secrets, sign-ins and syncing, and the app keeps updating itself.

- Your bots stay in the folder they're in, `~/Library/Application Support/T3Bot` or `%APPDATA%\T3Bot`. Their
  conversations in T3 Code, Claude Code and Codex know them by that path. A new computer uses a `GucciBot` folder.
- A first bot still called T3Bot is now called GucciBot. Bots you named keep their names.
- On a Mac the app renames itself from T3Bot.app to GucciBot.app the first time it opens, and stays a Login Item if
  it was one.
- The app's identifier is now `dev.guccibot.app`, so macOS treats it as a new app: it asks for the microphone again,
  may ask before the app reads its saved Keychain items, and "Open at login" may need turning on again.
- On Windows, installing GucciBot removes T3Bot from the Start menu, the desktop and the list of apps, and opens
  GucciBot at login if T3Bot did.
- Computers with T3Bot and computers with GucciBot sync with each other.
