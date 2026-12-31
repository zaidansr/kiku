# Included components

KotoBar beta includes the Windows app and an offline English translator.

- Speech engine and model — whisper.cpp 1.8.7 and OpenAI Whisper small Q5_1. See Whisper-LICENSE. CPU runtime downloaded from https://github.com/ggml-org/whisper.cpp/releases/tag/v1.8.7.
- Speech model, when app/parakeet is present — parakeet-tdt_ctc-0.6b-ja by NVIDIA, tuned by DeNA, converted to 8-bit ONNX. See Parakeet-NOTICE for attribution, changes, and CC BY 4.0 terms.
- Speech detection — Silero VAD 6.2.0. See Silero-LICENSE.
- Japanese dictionary — UniDic-lite 1.0.8. See app/AUTHORS, app/BSD, and app/COPYING.
- English dictionary — modified JMdict subset. See Meanings.md for attribution, changes, source, and CC BY-SA 4.0 terms.
- Translation model — Helsinki-NLP/opus-mt-ja-en, quantized ONNX conversion by Xenova, with modified decoder outputs and separate vocabulary scoring. See translator/model/LICENSE. Sources https://huggingface.co/Helsinki-NLP/opus-mt-ja-en and https://huggingface.co/Xenova/opus-mt-ja-en.
- ONNX Runtime 1.20.1 — see translator/LICENSE.
- Microsoft Visual C++ runtime — app-local CRT and OpenMP redistributable libraries from Visual Studio 2022. Microsoft retains its rights to these components. See https://visualstudio.microsoft.com/license-terms/.

The Windows ZIP contains no recordings, browser profiles, Netflix account settings, or anime footage.
