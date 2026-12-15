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
3. Wait for Ready, play Japanese audio, and click Listen.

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
Stop ends listening. Close the window to exit.
Delete the extracted folder to uninstall.

Audio and translation are processed locally.
Recognition, English meanings, and matching colors can be wrong.
Other audio on your default playback device can also be captured.

This beta is unsigned. If Windows warns you, verify the download came from
https://github.com/zaidansr/kiku/releases and compare its SHA256 checksum.
Only run the app if you trust its source.

Third-party notices are in licenses, app, and translator/model.

STUDY IN KIKU
Open the three-dot menu, then choose Read or Practice.
Read shows recent captions, newest first. Next and Previous move through them.
Practice tests word meanings or hiragana. Use the top-right switch to change modes.
Read this phrase opens the source line. Press Practice to resume your round.
Retry missed words at the end. The top-left switch changes between samples and your captions.
Reopen the study window from the toolbar to load fresh captions.
Study history and scores last only during this session.

"@ | Set-Content "$Destination/READ ME FIRST.txt" -Encoding ascii
Copy-Item -LiteralPath "$PSScriptRoot/../docs/COMPONENTS.md" -Destination "$Destination/licenses/COMPONENTS.md"

