# GucciBot on your phone

The phone app shows the bots and chats that live on your computer, live. It's a window onto them: no bot runs on the phone.
Your computer has to be on, with GucciBot open. How it works inside is in [Homes and devices](homes.md).

It isn't in a store yet, so you put it on your phone yourself.

## Android

You need Android 9 or later.

1. On the computer with the code, follow [Build it for Android](#build-it-for-android) below. Or open
   [the Phone runs](https://github.com/CameeronS/GucciBot/actions/workflows/phone.yml) on GitHub, pick the newest one
   that worked, and download **GucciBot-android-debug** at the bottom. Unzip it to get the APK.
2. Send the APK to your phone, such as by mail or a cloud folder, and open it there.
3. Android asks whether this source may install apps. Allow it, go back and choose **Install**.

A newer APK installs over the old one only if it was built on the same computer. Otherwise Android says that they don't
match: remove the app first, and join again.

## iPhone

Apple only lets you do this from a Mac. Your own Apple ID is enough, and it's free. The app then works for 7 days, and
after that you do step 5 again.

1. Install [Xcode](https://apps.apple.com/app/xcode/id497799835) from the App Store and open it once. In **Settings →
   Accounts**, add your Apple ID.
2. Install [Rust](https://rustup.rs) and [Homebrew](https://brew.sh), and then what builds the app:
   ```sh
   rustup target add aarch64-apple-ios
   cargo install tauri-cli --version 2.13.1 --locked
   ```
3. Get the code, and make the Xcode project. This is only needed once:
   ```sh
   git clone https://github.com/CameeronS/GucciBot.git
   cd GucciBot/rust/phone
   cargo tauri ios init
   ```
4. Connect the iPhone with a cable and tap **Trust** on it. Turn on **Settings → Privacy & Security → Developer Mode**
   there, which restarts it.
5. Open the project with `cargo tauri ios run --release --open`, and leave that running. In Xcode, click the project at the
   top left, then **Signing & Capabilities**, and choose your name under **Team**. If Xcode says the identifier is taken,
   add something of yours to the end of it. Pick your iPhone at the top and press ▶.
6. The first time, the iPhone doesn't open it. Go to **Settings → General → VPN & Device Management**, tap your Apple ID and
   choose **Trust**.

### TestFlight

This way it stays on the phone for 90 days per version, updates by itself, and others can have it too. It needs:

- The [Apple Developer Program](https://developer.apple.com/programs/), which costs 99 US dollars a year.
- An app with the identifier `dev.guccibot.phone` in [App Store Connect](https://appstoreconnect.apple.com).
- A build for it: `cargo tauri ios build --export-method app-store-connect`, uploaded with Apple's **Transporter** app.
- An answer to Apple's question about encryption. The app encrypts what it says to your computer.

You and people on your team can use it soon after. Anyone else has to wait until Apple has looked at the first version.

## Join your computer

1. On the computer your bots live on, open **Settings → Devices** and choose **Add a device**. It shows a code and a picture.
2. On the phone, tap **Scan the picture** and point the camera at it. Or type or paste the code and tap **Connect**.

Typing the code needs GucciBot's relay, which isn't running yet. Until then scan the picture, with both on the same Wi-Fi.

A link that starts with `guccibot://join/` opens the app and fills in the field. You still have to tap **Connect**.

## What it doesn't do yet

- **Talk.** There's no microphone or call button on the phone.
- **Tell you things while it's closed.** You get a notification while the app is still running in the background, which is
  only for a short time. More needs a push service.
- **Sign in to other services for your bots.** Do that on the computer they live on.

If you lose your phone, open **Settings → Devices** on your computer and choose **Remove** next to it.

## Build it for Android

It works on a Mac, Linux and Windows.

1. Install [Android Studio](https://developer.android.com/studio). In **Settings → Languages & Frameworks → Android SDK →
   SDK Tools**, tick **NDK (Side by side)** and **Android SDK Command-line Tools**.
2. Say where they are. On Linux that's usually:
   ```sh
   export ANDROID_HOME=~/Android/Sdk
   export NDK_HOME=$ANDROID_HOME/ndk/$(ls $ANDROID_HOME/ndk | tail -1)
   export JAVA_HOME=/opt/android-studio/jbr
   ```
   On a Mac the first is `~/Library/Android/sdk`, and the last is `/Applications/Android Studio.app/Contents/jbr/Contents/Home`.
3. Install Rust, `rustup target add aarch64-linux-android` and
   `cargo install tauri-cli --version 2.13.1 --locked`.
4. Build it in `rust/phone`:
   ```sh
   cargo tauri android build --debug --apk --target aarch64
   ```
   It ends with the path of the APK. It's signed with a key for trying things out that's only on this computer.

## For developers

- `rust/phone` serves the pages of `rust/app/ui` as they are. `src/commands.rs` answers their commands: what's about the bots
  goes to `guccibot-homes`, and what's about the phone is done there. `src/phone.js` adds what the pages don't have for a
  phone, and `tests/pages.rs` says when they change under it.
- `gen/android` is part of the code, with the window around the page in `MainActivity.kt`. The Xcode project in `gen/apple`
  isn't: `cargo tauri ios init` makes it, and `Info.ios.plist` has our part.
- **Try it without a phone.** `cargo run -p guccibot-phone` opens it as a small window. It needs a home to join:
  `cargo run -p guccibot-phone --example home -- FOLDER PORT` is one with made-up bots. Type `invite` there, and paste the
  link into the app.
- **Drive it.** `node look/drive.mjs PICTURES` in `rust/phone` goes through all of it on Linux, from the first start to
  forgetting the home, and takes pictures. It's about a minute and nobody sees a window.
