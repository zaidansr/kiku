# KotoBar — Beta

Learn Japanese while watching the shows you enjoy.

KotoBar adds a small floating caption window to your Windows desktop. It listens to the sound playing on your computer and helps you connect Japanese words with their pronunciation and English meaning.

**KotoBar is in beta.** Captions, translations, and word colors can be wrong. Music, fast speech, names, and overlapping voices can confuse it. It is still being improved.

## [Watch KotoBar in action · 24 seconds](https://zaidansr.github.io/kiku/#demo)

[![Watch the KotoBar walkthrough showing Windows captions, Revision and transcript export](docs/kotobar-demo.jpg)](https://zaidansr.github.io/kiku/#demo)

This silent walkthrough uses sample phrases from Windows beta 8. See how to launch captions, follow a word, replay a clip and export flashcards.

[Open the MP4 directly](https://zaidansr.github.io/kiku/kotobar-demo.mp4)

The public Windows download is still Kiku beta 6. KotoBar keeps the same local library.

## KotoBar Pro - Coming soon

The first 100 founding members get lifetime access for **US$1 once**. CPU captions, regular practice and text exports stay free.

- **Windows beta 8** - Copy your emailed key, choose **Activate Pro** on Home and confirm clipboard access. Restart the CUDA build on a compatible NVIDIA PC for GPU acceleration. The standard build runs on CPU.
- **Anki audio** - Enable **Keep audio clips** before listening. In Transcripts, choose **Export flashcards** and opt into audio. The newest saved clip with matching Japanese text wins, even across sessions. Check the clips before sharing. Copy the WAV files from the adjacent .media folder into your Anki profile's collection.media folder, then import the TSV as Basic cards with a tab separator.
- **Web** - Paste the same key in **Practice > Activate Pro**. Star a phrase, then select **Review due phrases only**. Progress stays in that browser.

## First time using KotoBar?

The three-step introduction shows how to listen, follow the matching colors, and save a transcript. Select **Skip tour** to jump straight to Home. Open **Quick tour** on Home to see it again. You can use the arrow keys to go back and forward.

![KotoBar Quick tour showing a color-coded example sentence](docs/kotobar-tour.png)

## Choose how to study

The screenshots show the Beta 7 preview. The public Beta 6 download does not yet include bookmarks, transcript search, saved reading positions or flashcard export.

![KotoBar Home with Launch bar, Flashcards, Revision, Bookmarks, Transcripts and an audio switch](docs/kotobar-home.png)

- **Launch bar** opens the floating captions. Choose **Listen** to start. Click **Home** on the right to finish a transcript, stop listening and return to the main window.
- **Flashcards** shows one word at a time. Reveal the answer and choose **Got it** or **Study again**. Retry missed cards, or switch to **Quiz** for multiple-choice questions.
- **Revision** lets you revisit recent captions, switch to six sample phrases, or replay and delete your saved clips. Use the source switch at the top left to cycle through the available sets.
- **Transcripts** lists the sessions you recorded. Choose one and select **Open for revision** to read it in order, make flashcards, or take a quiz. Choose **View text file** to open the timestamped text.

### Try a short review in Beta 7

1. When you hear a phrase you want to remember, click the **star** on the bar. Click it again to undo.
2. Choose **Home → Bookmarks**. Rate each word with **Study again** or **Got it**. KotoBar remembers which words need more practice.
3. To find a line from a saved session, open **Transcripts** and search in Japanese, hiragana, romaji or English. Press **Enter** to open a match or **Esc** to clear the search.
4. When reading a full session, use the arrow keys to move through long lines. Return to Home or Transcripts to save your place. Looking up a search result leaves your place unchanged.

Prefer Anki? Select a transcript or Bookmarks and choose **Export flashcards**. Import the saved file as Basic cards with Tab as the separator. Use the first column for the front and the second for the back. The exported file stays on your computer even if you delete the session.

### Save a transcript while watching

Click **Record** on the bar when it says Ready or while listening. The number beside **Save** counts confirmed captions. Click **Save** to finish the transcript and keep listening. **Stop** ends both. KotoBar skips empty sessions.

![KotoBar recording a transcript with 13 confirmed lines](docs/kotobar-record.png)

KotoBar saves text in `%LOCALAPPDATA%\Kiku\Transcripts` with readings, word meanings, and English when available. You can delete a session in **Transcripts**. Files stay on this PC after uninstall.

To keep audio as well, enable **Keep audio clips** on Home before launching the bar. Look for **Audio on** while listening. Returning Home resets the switch. Saving stops at 1,000 clips. Delete a saved clip to make room.

You can also [read the samples](https://zaidansr.github.io/kiku/#read) or [practice online](https://zaidansr.github.io/kiku/#practice) without installing KotoBar. Your Windows captions stay on your computer.

## What you see

- The Japanese dialogue.
- A hiragana reading.
- Pronunciation written with English letters.
- Short English word meanings.
- A separate English sentence to help you understand the conversation.

Matching colors help you follow a word through the rows. The English sentence reads naturally and may express an idea differently from the individual word meanings.

## How to use the Windows app

These steps apply to a fully prepared Windows app folder.

1. Open KotoBar, choose **Launch bar**, and wait for **Ready**.
2. Play a show with Japanese audio.
3. Click **Listen**.
4. Drag the left side of the bar wherever you want the captions.
5. Use **−** and **+** to change the text size.
6. Click **Stop** when you finish.

Captions fill the space below the bar. Earlier lines stay visible while there is room.

Press **Ctrl + Alt + K** to hide or restore the bar. If that shortcut is unavailable, check the three-dot menu for the alternative shortcut. The **Hide** button switches the captions on and off.

The three-dot menu also lets you turn English on or off, review recent lines, and choose **Confirmed captions only** for fewer changing words.

## Download for Windows

[Download the Windows beta](https://github.com/zaidansr/kiku/releases/tag/v1.0.0-beta.6).

1. Download **Kiku-Windows-x64-beta.zip** from the release.
2. Right-click the ZIP, choose **Extract All**, and extract it to any normal folder such as Desktop or Documents (paths with spaces are supported; no administrator rights are required).
3. Open the extracted folder and double-click **Start Kiku.cmd** (do not launch it from inside the un-extracted ZIP preview window).
4. Choose **Launch bar**, wait for **Ready**, play Japanese audio, and click **Listen**.

Keep **Start Kiku.cmd**, **app**, and **translator** together in the same folder. Everything runs offline — no Python, Rust, account, API key, or separate model download is needed.

This download is for Windows 10/11 64-bit on an Intel or AMD processor. It uses the CPU and does not require an NVIDIA graphics card. It was tested on the development PC. Other processors and clean Windows installations have not yet been validated.

**Captions can lag several seconds behind speech on CPU.** Recognition and translations are still experimental.

The app is unsigned, so Windows SmartScreen may show a warning. Verify that the download came from this repository and check its SHA256 against **SHA256SUMS.txt** before running. Only run the app if you trust its source.

To upgrade, close KotoBar and extract the new version into a fresh folder. To uninstall, close KotoBar and delete the extracted folder. Your saved data (such as transcripts and audio clips, plus bookmarks and reading positions in newer builds) stays in `%LOCALAPPDATA%\Kiku` across upgrades and uninstalls until you delete it.

The source ZIP offered by GitHub is for development. Choose the named Windows ZIP for the ready-to-run app.

### Local Windows packaging (source tree)

The packaging and launcher improvements below apply to bundles built locally from this source checkout (they are not included in the published `v1.0.0-beta.6` ZIP):

1. On Windows x64 with Rust MSVC tools installed, run `build.cmd` to build and stage both `app\kotobar.exe` and `translator\kotobar_pool.exe` (use `--app-only` or `--translator-only` if needed).
2. Run `scripts\package-windows.ps1` to assemble and validate a portable CPU-first folder (and optional ZIP + `SHA256SUMS.txt`) into fresh output paths:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package-windows.ps1 `
  -PreparedApp <prepared-or-unpacked-bundle> `
  -UseLocalBuild `
  -Destination <new-output-folder> `
  -ZipPath <optional-new-output.zip>
```

Pass `-CpuRuntime <whisper-cpu-Release>` and `-VisualCppRedist <VS-MSVC-x64-redist>` explicitly when packaging from raw components, or pass `-GpuRuntime <whisper-cuda-Release>` instead of `-CpuRuntime` for an optional NVIDIA CUDA bundle (requires a compatible NVIDIA GPU and driver; use the CPU package on other PCs).

Locally packaged **Start KotoBar.cmd** checks for 64-bit x64 Windows and required core files before launching, allows normal startup in degraded mode if optional speech, VAD, or translation files are missing (so Japanese reading/study or Japanese captions can still run when possible), and supports `Start KotoBar.cmd --check` for strict full-package verification without launching the app. Run `scripts\validate-windows-package.ps1 -Path <bundle-folder>` at any time to strictly check required assets, notices, CPU/GPU DLL imports, and launcher preflight.

Optional speech runtime overrides: set `KOTOBAR_WHISPER_THREADS` (positive integer, bounded to host logical processors up to 16; independent of the translator's `KOTOBAR_THREADS`) to override Whisper's default thread count, or `KOTOBAR_WHISPER_CPU=1` to force CPU initialization directly without probing a GPU backend.

## Netflix option

There is also an experimental Edge extension for Netflix. It adds readings and meanings to Japanese subtitles. It needs a Japanese subtitle track and separate setup. The desktop app can listen to other players too.

## Privacy

The current app processes audio and text on your computer. Recording is off by default. With Keep audio clips enabled, KotoBar stores short audio clips for confirmed captions, including the transcript and available translation, in `%LOCALAPPDATA%\Kiku\Revision`. Unrecognized speech and unfinished lines can be missed. Saved clips remain after uninstall. Delete individual clips in Revision, or close KotoBar and remove that folder to erase the entire library. It listens to the default sound output, so audio from other apps may also appear in the captions.

## Help improve KotoBar

If something goes wrong, open an issue with what happened, what you expected, and your Windows version. Mention whether you used the desktop app or Netflix extension. Please avoid sharing account details or private conversations.

For development and third-party credits, see [the development notes](docs/DEVELOPMENT.md), [dictionary credits](Meanings.md), and the included license notices.


