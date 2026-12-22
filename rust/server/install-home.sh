#!/bin/sh
# Installs GucciBot's home on this Linux computer, for this user only, or updates the one that's there:
#
#   curl -fsSL https://github.com/CameeronS/GucciBot/releases/latest/download/install-home.sh | sh
#
# It puts one program in ~/.local/bin, checks it against its SHA-256 first, and has systemd keep it running. It needs no
# administrator, installs nothing else and keeps the bots that are there. See docs/home-server.md.
# GUCCIBOT_DOWNLOADS gets the files elsewhere, for trying out an installer.
set -eu

stop() {
  echo "GucciBot's home wasn't installed: $*" >&2
  exit 1
}

# All of it is in here, so nothing happens when only half of this file arrives.
main() {
  downloads=${GUCCIBOT_DOWNLOADS:-https://github.com/CameeronS/GucciBot/releases/latest/download}
  folder=$HOME/.local/bin
  program=$folder/guccibot-server

  if [ -n "${SUDO_USER:-}" ] && [ "$(id -u)" = 0 ]; then
    stop "run this without sudo. It's for your own user and needs no administrator."
  fi
  [ "$(uname -s)" = Linux ] || stop "this is for Linux. On a Mac or PC, install the GucciBot app."
  case $(uname -m) in
    x86_64 | amd64) file=guccibot-server-linux-x86_64 ;;
    aarch64 | arm64) file=guccibot-server-linux-arm64 ;;
    *) stop "there's none for this kind of processor, $(uname -m)." ;;
  esac
  for tool in curl sha256sum mktemp; do
    command -v "$tool" >/dev/null || stop "it needs $tool. Install that first."
  done

  mkdir -p "$folder"
  # Next to where it goes, so moving it there is one step and never leaves half a program.
  new=$(mktemp "$folder/.guccibot-server.XXXXXX")
  trap 'rm -f "$new"' EXIT
  trap 'exit 1' HUP INT TERM

  wanted=$(curl -fsSL --retry 3 "$downloads/$file.sha256") || stop "the download didn't work. Try again later."
  wanted=${wanted%% *}
  [ "${#wanted}" = 64 ] || stop "the download's checksum makes no sense. Try again later."
  if [ "$(digest "$program")" = "$wanted" ]; then
    echo "The newest version is here already."
  else
    echo "Downloading GucciBot's home..."
    curl -fsSL --retry 3 -o "$new" "$downloads/$file" || stop "the download didn't work. Try again later."
    [ "$(digest "$new")" = "$wanted" ] || stop "the download isn't what it should be. Try again later."
    chmod 755 "$new"
    "$new" version >/dev/null 2>&1 || stop "it doesn't run on this system. It needs Debian 12, Ubuntu 22.04 or later."
    mv -f "$new" "$program"
  fi
  "$program" set-up
}

# The SHA-256 of a file, or nothing without one.
digest() {
  [ ! -f "$1" ] || sha256sum <"$1" | cut -d' ' -f1
}

main
