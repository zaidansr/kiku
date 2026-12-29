# Development notes

This beta source snapshot includes the Rust desktop app, the Rust browser reader, the Edge extension interface, and the offline translator.

The ready-to-run runtime bundle is not in Git. Keep the existing third-party notices with any distribution.

## Preparing a build

Use Windows x64, the Rust MSVC toolchain, and the Microsoft C++ build tools.

The desktop app expects a prepared app folder beside the executable. It needs whisper.cpp 1.8.7 libraries, the multilingual Whisper small Q5_1 model, UniDic-lite 1.0.8 dictionary files, and the Silero VAD 6.2.0 weights. CUDA acceleration requires compatible NVIDIA libraries and a driver. Dependency preparation is currently manual.

Run build.cmd after preparing the runtime files. Cargo.lock pins Rust dependencies. src/meanings.bin is the derived English dictionary described in Meanings.md.

The browser reader additionally needs the wasm32-unknown-unknown Rust target. Its build.cmd packs the dictionary from the app folder and produces Netflix/kotobar.wasm.

The offline translator uses ONNX Runtime 1.20.1 and the quantized Xenova conversion of Helsinki-NLP/opus-mt-ja-en. translator/align.cjs modifies its decoder outputs and creates vocabulary weights. See its command-line arguments in the script. Build translator/Cargo.toml separately. Edge native messaging registration must be created for the installed extension ID and local executable location.

## Checks

tests/alignment.cjs checks the English color mapping with a prepared extension dictionary and WebAssembly module. The other browser tests require Playwright and a prepared local installation.

The Windows app also has a built-in check mode in src/check.rs. Review that module for required fixtures before running it.

## Demo

The accompanying walkthrough uses an archival film excerpt with original audio, manually corrected captions, and staged pointer interactions. It is not a benchmark of live recognition.

## Credits

See Meanings.md for JMdict attribution and its CC BY-SA 4.0 terms. Netflix/AUTHORS, Netflix/BSD, and Netflix/COPYING cover the dictionary notices. Whisper-LICENSE and Silero-LICENSE cover the corresponding engines. translator/LICENSE is the ONNX Runtime notice. The OPUS-MT model has its own Apache 2.0 terms at its source.

No project-wide license has been selected for the original KotoBar source.

## Windows release packaging

The portable CPU package uses the official whisper-bin-x64.zip assets from whisper.cpp v1.8.7. Replace all four speech DLLs together so they come from the same release. The previous CUDA ggml.dll has direct CUDA dependencies and cannot be used in the CPU package.

Run scripts/package-windows.ps1 with a prepared KotoBar folder, the extracted CPU runtime directory, the Visual Studio x64 redistributable directory, and a new destination directory. It copies only the current executable, required models and dictionaries, the translator, and app-local Microsoft CRT/OpenMP libraries. It excludes browser registration, recordings, cached kernels, and previous executables.

The published ZIP is a portable app. It is unsigned and has been smoke-tested on the development computer. CPU recognition is significantly slower than the existing NVIDIA setup.
