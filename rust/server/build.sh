#!/bin/sh
# Builds guccibot-server for this computer's kind of processor and puts it in the folder given, with its SHA-256. Run it on
# the oldest system it's for, Ubuntu 22.04: a program built there runs on newer ones, but not the other way round. It fails
# when the program needs more of the system than it may.
set -eu
out=$(mkdir -p "$1" && cd "$1" && pwd)
cd "$(dirname "$0")/.."
case $(uname -m) in
  x86_64) name=guccibot-server-linux-x86_64 ;;
  aarch64) name=guccibot-server-linux-arm64 ;;
  *) echo "There's no release for $(uname -m)." >&2; exit 1 ;;
esac
cargo build --release --locked -p guccibot-server
cp "${CARGO_TARGET_DIR:-target}/release/guccibot-server" "$out/$name"

cd "$out"
ldd "$name"
if ldd "$name" | grep -vE 'linux-vdso|ld-linux|libc\.so|libm\.so|libgcc_s\.so|statically'; then
  echo "It needs the libraries above, which not every system has." >&2
  exit 1
fi
newest=$(grep -ao 'GLIBC_2\.[0-9]*' "$name" | sort -t. -k2,2n -u | tail -1)
if [ "${newest#GLIBC_2.}" -gt 35 ]; then
  echo "It needs $newest, and Ubuntu 22.04 has GLIBC_2.35." >&2
  exit 1
fi
sha256sum "$name" >"$name.sha256"
ls -l "$name"
