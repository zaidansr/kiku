param(
    [Parameter(Mandatory=$true)][string]$PreparedApp,
    [Parameter(Mandatory=$true)][string]$CpuRuntime,
    [Parameter(Mandatory=$true)][string]$VisualCppRedist,
    [Parameter(Mandatory=$true)][string]$Destination
)
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Destination) { throw 'Choose a new, empty output path.' }
New-Item -ItemType Directory -Path "$Destination/app","$Destination/translator","$Destination/licenses" -Force | Out-Null
foreach ($name in @('kiku.exe','sys.dic','matrix.bin','ggml-small-q5_1.bin','silero.bin','AUTHORS','BSD','COPYING')) {
    Copy-Item -LiteralPath "$PreparedApp/app/$name" -Destination "$Destination/app"
}
foreach ($name in @('whisper.dll','ggml.dll','ggml-base.dll','ggml-cpu.dll')) {
    Copy-Item -LiteralPath "$CpuRuntime/$name" -Destination "$Destination/app"
}
foreach ($name in @('kiku_pool.exe','onnxruntime-1.20.1.dll','LICENSE')) {
    Copy-Item -LiteralPath "$PreparedApp/translator/$name" -Destination "$Destination/translator"
}
Copy-Item -LiteralPath "$PreparedApp/translator/model" -Destination "$Destination/translator/model" -Recurse
foreach ($folder in @('app','translator')) {
    Copy-Item "$VisualCppRedist/Microsoft.VC143.CRT/*.dll" "$Destination/$folder"
    Copy-Item "$VisualCppRedist/Microsoft.VC143.OpenMP/*.dll" "$Destination/$folder"
}
foreach ($name in @('Meanings.md','Silero-LICENSE','Whisper-LICENSE')) {
    Copy-Item -LiteralPath "$PreparedApp/$name" -Destination "$Destination/licenses"
}
@"
@echo off
cd /d "%~dp0"
start "" "%~dp0app\kiku.exe"
"@ | Set-Content "$Destination/Start Kiku.cmd" -Encoding ascii
@"
KIKU BETA - WINDOWS

1. Right-click the downloaded ZIP and choose Extract All.
2. Open the extracted folder and double-click Start Kiku.cmd.
3. Choose Launch bar. Wait for Ready, play Japanese audio, and click Listen.

Keep the app and translator folders together.
No Python, Rust, account, API key, or model download is needed.
Windows 10/11 64-bit on an Intel or AMD processor is required.
This package uses the CPU. Caption speed varies and may lag behind speech.
It has not been validated on every Windows computer.

Drag the left side of the toolbar to move captions.
Use minus and plus to resize text.
Ctrl + Alt + K hides or restores the toolbar.
The three-dot menu shows the alternative shortcut if necessary.
Confirmed captions only reduces changing drafts.
Stop ends listening. Choose Home on the bar to return. Close Home to exit.
Delete the extracted folder to uninstall.

Audio and translation are processed locally.
Recognition, English meanings, and matching colors can be wrong.
Other audio on your default playback device can also be captured.

This beta is unsigned. If Windows warns you, verify the download came from
https://github.com/zaidansr/kiku/releases and compare its SHA256 checksum.
Only run the app if you trust its source.

Third-party notices are in licenses, app, and translator/model.

Kiku Windows Beta 6

Open Start Kiku.cmd or app/kiku.exe to see Home.
Finish or skip the introduction. Choose Quick tour on Home to replay it.
Choose Launch bar, Flashcards, or Revision.

Click Record on the bar to save confirmed captions as text. The number beside
Save counts lines. Click Save to finish the transcript and keep listening.
Stop ends both. Open Transcripts on Home for revision, flashcards or a quiz.
View text file opens the local copy in %LOCALAPPDATA%\Kiku\Transcripts.
You can delete sessions in Transcripts. They remain after uninstall.

Keep audio clips is separate and off by default. Enable it on Home before
launching the bar. Audio on means clips are being saved.
Kiku saves short clips for confirmed captions, including any other sound playing
on the same device. Unrecognized speech and unfinished captions may be missed.
Choose Home on the bar to stop listening and return. This resets the recording switch.

In Revision, use Saved to replay or delete a clip. Switch the source at the top
left to cycle through available recordings, recent captions, and six samples.
In Flashcards, reveal the answer and choose Study again or Got it.
Practice in Quiz mode with English meanings or hiragana.

Recordings and captions stay in %LOCALAPPDATA%\Kiku\Revision on this PC until
deleted. The limit is 1,000 saved clips. Remove them in Revision or delete the
Revision folder after closing Kiku. Removing the app alone leaves clips in place.
"@ | Set-Content "$Destination/READ ME FIRST.txt" -Encoding ascii
Copy-Item -LiteralPath "$PSScriptRoot/../docs/COMPONENTS.md" -Destination "$Destination/licenses/COMPONENTS.md"


