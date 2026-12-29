# KotoBar for Android

An Android application built with platform Java views, SpeechRecognizer, and the Rust Japanese reader. No browser or WebView is used.

## Build

Use JDK 17, Gradle 8.10.2, and Android SDK 35:

```sh
gradle --no-daemon :app:assembleDebug
```

The universal debug APK is `app/build/outputs/apk/debug/app-debug.apk` and supports `arm64-v8a` and `x86_64`. Before building, supply the matching Rust JNI library at `app/src/main/jniLibs/<abi>/libkotobar_native.so` for both ABIs and dictionary credits at `app/src/main/assets/credits.txt`. The JNI entry point is `app.kotobar.Reader.read(String)` returning newline-separated tab-delimited Japanese, hiragana, romaji, and gloss fields. Metadata rows beginning with `@` are ignored.

## Use

- Listen: grant microphone access, tap Start, speak Japanese, and tap Stop. Live color-matched Japanese, hiragana, romaji, and meaning token rows update as you speak. Tap a token to save it. The installed Android speech service may send speech to its provider. Turn on Record transcripts explicitly to retain finalized text; it is off by default. KotoBar does not save audio or start listening in the background.
- Read: paste Japanese text to get dictionary readings, romanization, and available glosses.
- Record: revisit locally saved speech transcripts, open a reading, or clear all transcripts.
- Saved: keep phrases locally, read them again, or remove them.
- Review: recall a saved phrase, reveal its reading, and move to the next card.

About displays the bundled credits and licenses. Local phrases and transcripts remain on the device; uninstalling or clearing app data removes them. The speech service must be installed and enabled for microphone recognition. Dictionary reading works offline once the native libraries are bundled.
