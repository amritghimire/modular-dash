# Offline news speech: sources and notices

Inference is local. The application does not send article text to a synthesis service.

* Optional Nepali voice: Shruti 0.9.0, taken from the Shruti Chrome extension (`njdmeclhldchoimojpiecalebabdhcig`): three ONNX models (front, acoustic, decoder), the phoneme vocabulary and the Python Nepali text frontend. The files are unchanged; `scripts/prepare-nepali-tts.py` checks the archive hash and each model against the extension's `export.json`. The extension ships no license file, and its export metadata marks the model as experimental. Two styles are exposed: news and audiobook.
* Nepali: Piper `ne_NP-google-x_low`, trained by the Piper project on Google Nepali data (OpenSLR 43). Copyright 2016–2018 Google LLC. The model card identifies CC BY-SA 4.0 International. Model weights are unchanged from the Sherpa release; Sherpa adds ONNX metadata and tokens. Source/model card: https://huggingface.co/rhasspy/piper-voices/tree/c10ece1aade47bb51c153c893d14e5bf8e5b7117/ne/ne_NP/google/x_low . Dataset and attribution: https://www.openslr.org/43/ . License: https://creativecommons.org/licenses/by-sa/4.0/legalcode . Retain attribution and ShareAlike terms when redistributing/adapting these assets.
* Pyodide (runs the Shruti Nepali frontend): Copyright its contributors, MPL-2.0. Source: https://github.com/pyodide/pyodide . The runtime, standard library and lock file are unchanged from the extension.
* English: Piper `ne_NP-google-medium`, a Nepali model quantized by the Sherpa-ONNX project, reading English through a sound mapping in `worker.js`. Trained by the Piper project on Google Nepali data (OpenSLR 43), Copyright 2016–2018 Google LLC, CC BY-SA 4.0 International, fine-tuned from its `lessac` voice. Model card: https://huggingface.co/rhasspy/piper-voices/tree/c10ece1aade47bb51c153c893d14e5bf8e5b7117/ne/ne_NP/google/medium . Dataset and attribution: https://www.openslr.org/43/ . License: https://creativecommons.org/licenses/by-sa/4.0/legalcode . Speaker labels do not assert a real person's identity or gender.
* Sherpa-ONNX 1.13.8: Copyright its contributors, Apache-2.0. Source, release and build scripts: https://github.com/k2-fsa/sherpa-onnx/tree/v1.13.8 . The JavaScript loader is scoped to a factory and its English preload list is replaced with an empty filesystem. The compiled inference WASM is unchanged. The matching JavaScript bindings are retained from the same binary release.
* ONNX Runtime: Copyright Microsoft Corporation, MIT. Source: https://github.com/microsoft/onnxruntime . Its license notice is distributed in the prepared assets.
* Piper phonemization/eSpeak-NG: the official Sherpa binary release includes the Piper phonemizer WASM and eSpeak-NG data. eSpeak-NG is GPL-3.0-or-later. Preserve its GPL license and corresponding-source/build material when redistributing this WASM. Source: https://github.com/espeak-ng/espeak-ng and Sherpa's pinned phonemizer build: https://github.com/k2-fsa/sherpa-onnx/tree/v1.13.8 . The phonemizer glue is scoped to a factory; WASM and phoneme data are unchanged.

Run `python3 scripts/prepare-nepali-tts.py` to prepare self-hosted, checksum-verified runtime/model assets. It records source revisions, asset hashes and sizes in `manifest.json`. Do not remove this notice or the prepared license/source material from distributions. No Hindi voice or browser-default Nepali voice is used.

Full license texts are included at:

- `/static/tts/licenses/Apache-2.0.txt`
- `/static/tts/licenses/ONNX-Runtime-MIT.txt`
- `/static/tts/licenses/Piper-phonemize-MIT.txt`
- `/static/tts/licenses/GPL-3.0.txt`
- `/static/tts/licenses/CC-BY-SA-4.0.txt`

The prepared version directory includes `espeak-source.zip` (commit `ed530aa113046142eb5115cf2fc9157854d0ffe1`) and `phonemizer-source.zip` (commit `f3ff95afc03640bc1399e113e83361192a2fafb4`), pinned to the dependency sources named by Sherpa 1.13.8. Serve these alongside the binaries. The manifest records their hashes. Sherpa's `cmake/espeak-ng-for-piper.cmake`, `cmake/piper-phonemize.cmake`, `build-wasm-simd-tts.sh`, and `.github/workflows/wasm-simd-hf-space-tts.yaml` contain the dependency/build configuration; the workflow uses Emscripten 4.0.23. Our scoped loader modifications are reproducible in `scripts/prepare-nepali-tts.py`.
