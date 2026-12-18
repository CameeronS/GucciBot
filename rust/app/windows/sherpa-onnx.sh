#!/bin/sh
# For GitHub's Windows builds: gets sherpa-onnx's library into a folder of its own and points the build at it.
# Left to itself, sherpa-onnx's build step downloads it into target/, which the build cache doesn't keep, so a build
# from the cache couldn't link.
set -eu
version=2.0.4
sum=895a0160132486804490370626028fc97eac9c2fa3fcf6284b838ebbe4d15050
grep -A1 'name = "sherpa-onnx-sys"' "$(dirname "$0")/../../Cargo.lock" | grep -q "version = \"$version\"" ||
	{ echo "Cargo.lock has another sherpa-onnx-sys; update the version and sum in $0" >&2; exit 1; }
name=sherpa-onnx-v$version-win-x64-shared-MT-Release-lib
cd "$(cygpath -u "$RUNNER_TEMP")"
curl -sSfL -o "$name.tar.bz2" "https://github.com/k2-fsa/sherpa-onnx/releases/download/v$version/$name.tar.bz2"
echo "$sum  $name.tar.bz2" | sha256sum -c
"$(cygpath -S)/tar.exe" -xf "$name.tar.bz2"
# Forward slashes, as the installer script puts the path in JSON.
echo "SHERPA_ONNX_LIB_DIR=$(cygpath -m "$PWD/$name/lib")" >> "$GITHUB_ENV"
# So the tests find the DLLs.
cygpath -w "$PWD/$name/lib" >> "$GITHUB_PATH"
