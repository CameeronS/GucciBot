# A home on a VM

Your bots can live on a Linux computer without a screen, such as a VM that's always on. They run there with everything
they know, and your Mac and PC are windows onto them. How that works inside is in [Homes and devices](homes.md).

The home has no screen, so everything about your bots is done on a device: the first one that joins also chooses whether
Claude Code or Codex runs them.

## Install

You need Debian 12 or Ubuntu 22.04, or later, on x86-64 or arm64. Log in as the user the bots should work as, without
`sudo`, and paste this:

```sh
curl -fsSL https://github.com/CameeronS/GucciBot/releases/latest/download/install-home.sh | sh
```

It installs one program for your user, starts it, and keeps it running after a crash and after a restart of the computer.
At the end it shows the code a device joins with.

- **"An administrator has to allow it"** means that this computer only runs programs for you while you're logged in. Run the
  `sudo loginctl enable-linger` line it shows, once.
- **Without systemd**, as in most containers, the home can't start by itself. Start it with `guccibot-server run`.
- **Claude Code or Codex** has to be on the same computer, as your bots run on it. The installer says which it found, and
  installs neither.

If your terminal can't find `guccibot-server` right after installing, log in again or type `~/.local/bin/guccibot-server`.

## Join a device

```sh
guccibot-server invite
```

It shows a code, and a link with the same code. Enter the code or paste the link on the device within 5 minutes. On the same
network the link also works without the internet. Each code works once.

If `guccibot-server status` says after **Devices** that they only find this computer on its own network, a device has to be on
that network too, or on the same private one such as Tailscale's.

## Look after it

| | |
| --- | --- |
| `guccibot-server status` | How the home is, which bots it has and what's running them |
| `guccibot-server devices` | The devices that joined |
| `guccibot-server remove <device>` | Lets a device in no more, such as a laptop you lost |
| `guccibot-server update` | Gets the newest version. The install line does the same. Your bots stay |
| `journalctl --user -u guccibot-server` | What happened, when something went wrong |

## Remove it

```sh
guccibot-server uninstall
```

It asks first, and keeps your bots, so installing again brings them back. `--bots-too` deletes them, their chats and their
secrets as well. If nothing else needs it, `loginctl disable-linger` turns off running programs while you're logged out.

## Where things are

| | |
| --- | --- |
| `~/.local/bin/guccibot-server` | The program |
| `~/.local/share/GucciBot` | Your bots, their chats and settings. Only your user can open it |
| `~/.local/share/GucciBot/secrets` | The secrets you gave your bots, in a file only your user can read |
| `~/.config/systemd/user/guccibot-server.service` | What keeps it running |

The secrets aren't encrypted on the disk: an administrator of the computer can read them, and so can programs you run. If
others could read the file and GucciBot can't change that, the home doesn't start and says why.
