# T3Bot in Rust

T3Bot for Mac and Windows, and the one to use. `core` holds everything that has no sound or window: talking to
T3 Code, the bots and their messages, the sign-in. `app` is the app itself, made with Tauri. It took over from
the Swift app in `Sources`: on a Mac it keeps its bots in the same folder and has the same identifier, and the
first time it starts it takes that app's settings from UserDefaults. It only reads them, so the Swift app still
works as before.

```sh
cargo test                                             # in this folder
./parity/record.sh && cargo test --test parity         # after the Swift logic changed
cargo run --example live -- /tmp/some-folder           # a short talk with the real T3 Code
```

`parity/record.sh` runs the Swift code over written and made-up cases and saves its answers in
`parity/golden.json`. Whatever then fails in Rust is what still has to be carried over.
`parity/swift-defaults.plist` holds settings as the Swift app saves them, for the tests of taking over from it.
After the Swift app saves something new, make it again from the top folder with
`T3BOT_DEFAULTS=$PWD/rust/parity/swift-defaults.plist swift test --filter savedForTheRustApp`.

## The app

```sh
cargo run -p t3bot                                     # the real thing
cargo run -p t3bot -- --demo chat                      # one screen in a made-up state, without T3 Code
cargo run -p t3bot -- --try-line                       # records you for a moment and plays it back
cargo test -p t3bot real_ears -- --ignored --nocapture # a call with the real ears and voice, without a sound
cargo build --release -p t3bot                         # a small program, without the demos
./app/bundle.sh /tmp                                   # T3Bot.app, which can use the microphone (Mac)
./app/look/look.sh /tmp/look                           # pictures of all demo screens, without opening them
```

The demos are in `app/src/demo.rs`. `--demo settings` opens the settings and `--demo call` the call bar, and
their menus and windows work as usual. Only one T3Bot runs at a time: starting a second one brings the first
to the front.

`look.sh` can also compare the screens with the Swift ones. First draw those with
`swift run T3Bot --snapshot /tmp/swift`, then pass that folder and, if you like, the names of some screens:
`./app/look/look.sh /tmp/look /tmp/swift chat settings`.

- `src/main.rs` starts everything and has the commands the pages can call.
- `src/windows.rs` has the chat, the settings and the call bar, and `src/menus.rs` the tray and the menu bar.
- `src/voice.rs` is about sound: the microphone and speakers, the ears and the voice. `src/bot/senses.rs` is where the
  bots get the real ones from.
- `src/bot.rs` has the bots, and `src/view.rs` what the pages show and what the user can do there.
- `src/voice.rs` has hearing and speaking, and `src/voice` the speech models and their downloads.
- `mac` has the only Swift: FluidAudio's speech to text as a few C functions.
- `ui` has the pages. They only get the permissions in `capabilities`.

On a Mac, building needs Xcode 26 or later, because `build.rs` also builds `mac`. The first time that takes a
minute or two and about 1 GB in the target folder. The app needs macOS 15.

## Releases

`.github/workflows/release.yml` builds the Windows installer and the Mac app on GitHub. Run it by hand from the
Actions tab for a test build, or push a tag such as `v0.3.0` to publish both as a release, which the install prompt
in the top README downloads.

To release, set `version` in `app/tauri.conf.json` and push the tag that matches it. The release also has a
`latest.json`, which `app/updates.sh` writes and signs with the `TAURI_SIGNING_PRIVATE_KEY` secret. The app checks it
when it starts and every four hours, downloads a newer version in the background, and shows an Update button that
installs it and restarts. The app only takes updates signed with that key, so keep a copy of it outside GitHub: a
lost key means everyone has to install the next version by hand.

## Windows

To build for Windows on a Mac, add Rust's `x86_64-pc-windows-gnullvm` target, put
[llvm-mingw](https://github.com/mstorsjo/llvm-mingw) on the `PATH`, and run:

```sh
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
cargo build --release -p t3bot --target x86_64-pc-windows-gnullvm
```

The program needs three DLLs from the `release` folder next to it: `WebView2Loader.dll`, `sherpa-onnx-c-api.dll`
and `onnxruntime.dll`.

The installer, `T3Bot_<version>_x64-setup.exe` in `target/release/bundle/nsis`, comes from `./app/installer.sh`. It
needs `cargo install tauri-cli --version 2.13.1 --locked`. GitHub makes it with the "Release" workflow, when started
by hand or for a tag `v*`, which also puts it in a release. On a Mac, with the above and `brew install makensis`,
run `./app/installer.sh x86_64-pc-windows-gnullvm`; it ends up in `target/x86_64-pc-windows-gnullvm/release/bundle/nsis`.

The installer needs no administrator. It puts the program in `%LOCALAPPDATA%\T3Bot`, adds it to the Start menu and to
the apps Windows can uninstall, and installs WebView2 if the PC doesn't have it. The app keeps its bots, sign-in and
speech models in `%APPDATA%\T3Bot`, its window places in `%APPDATA%\dev.t3bot.app` and the pages' data in
`%LOCALAPPDATA%\dev.t3bot.app`. Uninstalling leaves all three unless "Delete the application data" is ticked.

It isn't signed, so SmartScreen says "Windows protected your PC" the first time; "More info" and then "Run anyway"
runs it.

## The speech models

Phonon speaks on both systems. A Mac hears with FluidAudio, which keeps its models in its own folder, shared with
the Swift app. Windows hears with sherpa-onnx, and with Silero written out in `src/voice/ears/silero.rs`. To try
the real models without a microphone or any sound you can hear:

```sh
export T3BOT_MODELS=/tmp/models                        # they're downloaded here, about 200 MB
cargo test --release -p t3bot trial -- --ignored --nocapture --test-threads 1
```

It says sentences, turns them back into words, and compares voices with clicks, coughs and noise. With
`--features sherpa` a Mac also tries the ears for Windows.
