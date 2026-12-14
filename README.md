# Kiku — Beta

Learn Japanese while watching the shows you enjoy.

Kiku adds a small floating caption window to your Windows desktop. It listens to the sound playing on your computer and helps you connect Japanese words with their pronunciation and English meaning.

**Kiku is in beta.** Captions, translations, and word colors can be wrong. Music, fast speech, names, and overlapping voices can confuse it. It is still being improved.

## What you see

- The Japanese dialogue.
- A hiragana reading.
- Pronunciation written with English letters.
- Short English word meanings.
- A separate English sentence to help you understand the conversation.

Matching colors help you follow a word through the rows. The English sentence reads naturally and may express an idea differently from the individual word meanings.

## How to use the Windows app

These steps apply to a fully prepared Windows app folder.

1. Open Kiku and wait for **Ready**.
2. Play a show with Japanese audio.
3. Click **Listen**.
4. Drag the left side of the bar wherever you want the captions.
5. Use **−** and **+** to change the text size.
6. Click **Stop** when you finish.

Captions fill the space below the bar. Earlier lines stay visible while there is room.

Press **Ctrl + Alt + K** to hide or restore the bar. If that shortcut is unavailable, check the three-dot menu for the alternative shortcut. The **Hide** button switches the captions on and off.

The three-dot menu also lets you turn English on or off, review recent lines, and choose **Confirmed captions only** for fewer changing words.

## Can I download and run this?

This repository contains the project source. A complete, ready-to-use Windows download is not included yet. Downloading the source ZIP alone will not give you a working app. The speech models, dictionaries, and supporting files need to be prepared separately.

Kiku currently targets Windows 64-bit. The desktop version has been developed with an NVIDIA graphics card. Performance on other computers is still being tested.

## Netflix option

There is also an experimental Edge extension for Netflix. It adds readings and meanings to Japanese subtitles. It needs a Japanese subtitle track and separate setup. The desktop app can listen to other players too.

## Privacy

The current app processes audio and text on your computer. It does not save recordings. Recent captions stay in memory while the app is open. It listens to the default sound output, so audio from other apps may also appear in the captions.

## Watch the walkthrough

The walkthrough shows the controls and reading layout with original Japanese audio from an archival anime. Its captions were manually corrected and its interactions were staged. Actual live recognition can be less accurate and slower.

## Help improve Kiku

If something goes wrong, open an issue with what happened, what you expected, and your Windows version. Mention whether you used the desktop app or Netflix extension. Please avoid sharing account details or private conversations.

For development and third-party credits, see [the development notes](docs/DEVELOPMENT.md), [dictionary credits](Meanings.md), and the included license notices.
