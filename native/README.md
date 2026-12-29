# KotoBar native preview

These are native applications. They don't open a website or use a WebView. Apple devices use SwiftUI, Android uses platform views, and both use the same Rust tokenizer. The installed app includes the dictionary and can read pasted Japanese without a connection. Live recognition depends on device support, language availability and permissions.

## Get started

- **Mac** — Open KotoBar-Mac.zip and move KotoBar to Applications. This preview is ad hoc signed, without Apple notarization. macOS may block it. Choose Listen and select System audio or Microphone. Start listening before choosing Show floating captions. The Mac may ask for speech, microphone or screen and system audio recording permission. KotoBar reads audio samples only. Protected content may be unavailable.
- **Android** — Extract KotoBar-Android.apk from the Android build archive. This is a debug build for ARM64 phones and tablets or x86-64 emulators. Android may require permission to install apps from the download source. The debug signing key can change between builds. Keep a separate copy of important study material before removing any old version.
- **iPhone and iPad** — KotoBar-Xcode.zip contains the source project and compiled Rust libraries for device and simulator. Open KotoBar.xcodeproj on a Mac. Select KotoBarMobile, choose a development team in Signing & Capabilities, use a unique bundle ID and select your connected device. Run the target in Xcode. The simulator build is for Apple silicon Macs only. It cannot be installed on a phone.

## Listen and study

Choose Listen, then start the microphone near Japanese speech. On phones and tablets this listens through the microphone, so use a nearby speaker. The app cannot overlay the Netflix app or read its internal audio. Speech recognition can stop at the end of a phrase or when the provider reaches a time limit. Start another session to continue.

Each color groups a Japanese word with its hiragana, romaji and English dictionary meaning. A gloss can be wrong in context. Save text you want to revisit and open Practice or Review for flashcards.

Android saves confirmed text only when Record transcripts is enabled. On Apple devices choose Save transcript. No audio files are stored. Apple or the installed Android speech provider may process audio online. Saved phrases stay in local app storage and are not synced between devices.

## Build and test

The native-preview branch runs the Native KotoBar workflow. The Apple build requires Xcode, XcodeGen, Python 3 and Rust with rustup. Use `bash native/apple/build.sh` on Apple silicon. Android SDK, NDK, JDK 17 and Gradle 8.10.2 are required for Android. See the workflow for the two JNI library builds before building the APK.

Run `cargo test --release --manifest-path native/Cargo.toml` for the Rust bridge. The CI smoke tests run the Mac executable, iPhone and iPad simulators and an Android emulator with a sample phrase. They do not test real microphones, protected media, or distribution signing.

## Credits

The Rust reader uses UniDic-lite and a modified English subset of JMdict. See the dictionary credits and licenses under docs/app/dictionary. The same notices are bundled with each build.
