# Offline English and Nepali news speech

## Behavior

Article Listen reads the displayed headline and full body. Nepali articles show **🔊 समाचार सुन्नुहोस्**; English articles show **Listen**. The compact player provides pause/resume, stop, 0.75×/1×/1.25×/1.5× speed, and 18 Nepali speakers labeled Nepali Voice 1–18. Speaker ID 0 is the default. English has a separate single-speaker voice.

**Listen to unread** collects sections in the existing server's Top order and stories in Top order within each section. It speaks **section name → source → title → excerpt**, paginating each section fully before advancing. Source, search and date filters remain active. It does not request full article bodies or mark unread stories read. This grouping/ranking applies even when the visible list uses Timeline or Latest.

Text is normalized without rewriting numbers, dates or abbreviations. Sentence boundaries and bounded chunks preserve reading order. The dominant script across the full story selects its voice once: Nepali model/`ne` phonemizer or English model/`en-us` phonemizer. Short embedded words, source names and section labels keep the story’s voice. Unread stories play Nepali first, then English, preserving section order and Top rank within each language. Numeric-only text inherits the story language. Romanized Nepali cannot be detected reliably and is treated as English. Pronunciation of numbers, names and abbreviations depends on eSpeak and the model; there is no translation or Hindi substitution.

## Architecture and files

The existing application is Rust/Axum with server-rendered HTML and plain JavaScript. News article headlines and body blocks render in `static/app.js`'s `openNewsReader` overlay. Settings use `templates/settings.html`. Existing browser UI preferences already use local storage. There is no frontend framework/bundler or previous inference/WASM worker to replace.

| Path | Role |
| --- | --- |
| `static/app.js` | Small lazy player facade, audio unlocking during a click, article text extraction and lifecycle. Replaces device speech synthesis. |
| `static/tts/player.js` | Web Audio playback, bounded buffering, pause/resume/stop, speed and compact controls. |
| `static/tts/worker.js` | Model downloads and integrity checks, WASM initialization, Nepali/English phonemization and inference. |
| `static/tts/text.js` | Unicode-preserving sentence chunks and story language selection. |
| `static/tts/background.js` | Single WAV track, native media playback and Media Session controls. |
| `static/tts/storage.js` | Asynchronous IndexedDB storage, Cache Storage fallback, transferable asset buffers. |
| `static/tts/preferences.js`, `settings.js` | Browser preferences, cached model status and removal. No inference downloads on settings load. |
| `static/tts/player.css` | Compact responsive controls with light/dark styling. |
| `static/tts/THIRD_PARTY_NOTICES.md`, `licenses/*` | Model/runtime attribution and complete license texts. |
| `modular-dash-core/src/tts_assets.rs` | Streams a whitelist of public assets from disk; embeds small player modules. No text input or synthesis endpoint. |
| `modular-dash-core/src/handlers.rs` | Ranked, section-grouped unread queue and static route dispatch. |
| `modular-dash-core/src/main.rs`, `pwa.rs` | Static module registration and service-worker cache ownership. |
| `templates/settings.html` | Enable/disable audio, speaker, speed and cache controls. |
| `scripts/prepare-nepali-tts.py` | Reproducible asset preparation using Python's standard library. |
| `Dockerfile`, `.dockerignore`, `.gitignore` | Separate asset preparation stage; generated binaries stay out of Git/build contexts. |
| `tests/news-offline-tts.cjs` | Real browser/model/PCM, Web Audio controls, cache reuse and buffering checks. |
| `tests/news-unread-speech.cjs`, `news-speech.cjs` | Unread grouping/rank/pagination and text/settings regression tests. |
| `tests/news-page.cjs`, `news-reader.cjs` | Existing page and reader regressions; audio fixture delegates to the real offline test. |

No Cargo or npm production dependency was added. The browser artifacts depend on Sherpa-ONNX 1.13.8, its bundled ONNX Runtime, Piper phonemization and eSpeak-NG. Inference is single-threaded inside a Web Worker, so SharedArrayBuffer and cross-origin isolation are not required. SIMD is checked before downloading assets. Native Rust APIs are not compiled into browser WASM.

## Model and asset sizes

Models are pinned by SHA-256 to the official Sherpa release archives; the Piper configuration reference is pinned to Hugging Face revision `c10ece1aade47bb51c153c893d14e5bf8e5b7117`.

| Asset | Bytes | Download behavior |
| --- | ---: | --- |
| Nepali `ne_NP-google-x_low` float32 ONNX | 27,693,330 | Exact requested model; 18 speakers, 16 kHz. |
| Nepali model and tokens (`ne.data`) | 27,694,093 | Only when Nepali is requested. |
| English `en_US-ljspeech-high` quantized ONNX | 38,107,117 | Separate English voice, 22.05 kHz. |
| English model and tokens (`en.data`) | 38,108,057 | Only when English is requested. |
| Inference WASM | 13,403,088 | Shared between both models. |
| Phonemizer WASM | 405,867 | Shared, including real Nepali and English phonemization. |
| eSpeak/phonemizer data | 17,991,651 | Shared pronunciation resources from the matching release. |
| Shared WASM, pronunciation data and JS combined | 32,049,969 | About 32.05 MB, only after Listen. |
| First Nepali use, including shared assets | 59,744,062 | About 59.74 MB before compression; not just the 28 MB model. |
| First English use, including shared assets | 70,158,026 | About 70.16 MB before compression. |
| eSpeak corresponding source archive | 18,011,501 | Served for redistribution/source access, never loaded for inference. |
| Piper phonemizer corresponding source archive | 9,805,962 | Served for redistribution/source access, never loaded for inference. |

The manifest records every generated asset's size and hash. Both models share the runtime and pronunciation data. Only one ONNX engine/model is resident at once; switching languages replaces its virtual model files and engine. Speaker switching uses the same Nepali model, with no duplicate model download.

## Build and run

From the repository root:

```sh
python3 scripts/prepare-nepali-tts.py
SQLX_OFFLINE=true cargo build -p modular-dash-core
SQLX_OFFLINE=true cargo run -p modular-dash-core --bin modular-dash
```

Use the application's existing database and environment setup described in the root README. `docker compose up --build` prepares the public assets in a separate image stage automatically. There is no Python, model execution or TTS service in the application container at runtime.

Preparation downloads pinned binary/model archives once to a temporary download cache. `--downloads /path/to/cache` reuses them, including offline rebuilds after they are present. Checksums are checked before extraction, partial downloads are not accepted, and there are no pip dependencies. The matching JS/WASM artifacts come from one Sherpa release. Scoped loader factories keep the inference and phonemizer runtimes separate within one worker. Nepali ONNX weights are unchanged from that release; model/configuration/tokens and the matching phonemizer data are included.

Generated files live under `static/tts/assets/` and are ignored by Git. Use `--output /path/to/assets` and `TTS_ASSET_DIR=/path/to/assets` for another deployment location. Otherwise the server uses `$STATIC_DIR/tts/assets`, with `STATIC_DIR=./static` by default. Use `--version your-new-version` when changing prepared assets; the manifest selects the version and cache identity. Update pinned archive URLs/hashes to change model/runtime versions, then rerun the real browser checks before exposing new speakers. Keep the runtime bindings and binary versions matched.

## Loading, storage and cleanup

Opening a page or article downloads no runtime/model assets. Listen dynamically imports the player and creates its worker. Audio is unlocked during the explicit click, before network or inference work. Unread playback unlocks before fetching section pages too.

IndexedDB database `nepal-glance-tts-v1` stores versioned public assets and small metadata records. Cache Storage is a fallback when IndexedDB writes fail. A small worker-to-page storage broker transfers ArrayBuffers; hashing and inference remain in the worker. Completed assets are verified by size and SHA-256 before use or storage. Manifest fetch failures fall back to the stored manifest. Interrupted downloads do not create complete cached records. If both storage methods fail, the current session can still synthesize and the player reports that downloads were not saved.

Listen requests persistent browser storage where available, reducing automatic eviction when the browser grants it. Settings reports whether persistence was granted. Loading saved assets is labeled separately from network downloads; WASM initialization and article synthesis still happen after reopening the app.

The service worker excludes large TTS assets from its general static cache, and activation removes only its own `nepal-glance-*` versions. It preserves TTS storage. Settings can remove all TTS model/runtime caches and metadata without deleting unrelated app caches. Old asset versions remain removable through this control.

The engine persists across articles when idle. There is at most one generated chunk buffered ahead. Stop, cache removal, article switching and navigation cancel work; a busy worker is terminated to interrupt synchronous inference. Idle workers are released after two minutes. Playback sources are stopped/disconnected, temporary script URLs revoked, and the AudioContext closed on page exit. Article text and generated audio are never persisted to model storage. Web Audio rate controls also change pitch; seeking/whole-article duration are deliberately not shown because audio is generated incrementally.

A previously downloaded model can work without network access. Reading an uncached news article offline still depends on whether its text is available; this change does not cache private articles or replace the application's offline-page policy.

## Background listening on phones

Choose **Background listening** in Unread, or **Background** on an article. Keep the app open until preparation finishes. Tap Play on the native audio player, then lock the phone or switch apps. This mode renders the entire selected transcript before playback; it takes longer to start than normal Listen. Source, title and excerpt remain the only unread transcript content.

A single WAV Blob plays through an HTML audio element, with native seeking, duration and speed. Media Session handlers provide play, pause, stop and seeking where supported, and Audio Session requests the playback category where available. Playback needs no worker synthesis, JavaScript timers or chunk handoffs after preparation. The inference worker is released before playback. Audio stays in memory, is not uploaded or persisted, and is released on Stop or navigation. Preparation is cancelable and sequential, retaining compact 16-bit PCM instead of all floating-point output. Both sample rates are resampled to 22.05 kHz for the single track. A 128 MiB PCM limit bounds memory; larger selections show an error asking for fewer stories or ordinary Listen.

Browser processes can be suspended while locked, so generating new speech in the background is not reliable. Do not lock during preparation. Physical iPhone Safari and installed-app lock-screen playback have not been tested here; desktop WebKit testing does not establish that support. Page navigation still stops playback.

References: [WebKit background media handoff issue](https://bugs.webkit.org/show_bug.cgi?id=173332), [Audio Session explainer](https://github.com/w3c/audio-session/blob/main/explainer.md), [Media Session specification](https://www.w3.org/TR/mediasession/).

## Verification

Prepare assets, then run:

```sh
node tests/news-speech.cjs
node tests/news-unread-speech.cjs
node tests/news-background.cjs
TTS_BACKGROUND_TEST=1 node tests/news-offline-tts.cjs
node tests/news-reader.cjs
SQLX_OFFLINE=true cargo build --offline -p modular-dash-core
```

The browser tests require Playwright and an installed browser. Existing page tests still accept `NEWS_BROWSER_EXECUTABLE`; the offline suite accepts `TTS_BROWSER=chromium`, `firefox`, or `webkit`. `tests/news-page.cjs --audio-fixture` also runs the offline suite. No running dashboard/database is required for these fixture servers. For another Playwright installation, set `NODE_PATH`; for another browser install location, set `PLAYWRIGHT_BROWSERS_PATH`.

The proof of concept used the requested Nepali paragraph and generated real PCM with the exact Nepali model before UI work. All speaker IDs 0–17 produced finite, non-silent 16 kHz audio in Chromium, Firefox and WebKit. The user listened to the generated paragraph and confirmed the pronunciation was understandable.

Real browser integration checks cover both languages and switching between them, all exposed speakers, every speed option, pause/resume/stop, mobile control width, no initial TTS download, language-specific lazy models, page reload with model network requests refused by the fixture server, cache removal, preserved unrelated caches, bounded long-article buffering, responsive main-thread heartbeat and Stop cancellation. Model network failure is simulated by the server rather than browser interception, to avoid changing WebKit cache behavior during the test.

The prepared single-track mode generated and played real WAV audio in desktop Chromium and WebKit. Checks cover complete duration, pause/resume, native seeking, speed, Stop cleanup and no additional synthesis during playback. `tests/news-background.cjs` checks sample-rate conversion, WAV headers, clipping and cancellation during preparation. Use `TTS_BACKGROUND_TEST=1` to include the native-track checks in the real-browser suite, or add `TTS_CACHE_ONLY=1` to finish after the cache/background checks. These checks do not simulate an iPhone lock screen.

Recorded per-speaker PCM statistics and inference timings are in `docs/nepali-tts-browser-results.json`. Final integration runs passed in all three desktop engines.

The existing article display, escaping and Retry checks pass. Text/settings and unread section/rank/pagination/source/filter/cancellation/failure checks pass. The Rust application builds with cached SQLx metadata. The asset whitelist/path-traversal regression test also passes. The full production Docker image was not built locally; its asset preparation command was executed successfully outside Docker. Repository-wide formatting has existing unrelated differences and was not rewritten.

## Browser limits

The tested desktop engines are Playwright Chromium, Firefox and WebKit on this Mac. These tests generate real audio and schedule Web Audio playback; they are not a claim of testing branded Safari/Chrome releases or physical Android/iOS hardware. No physical mobile browser was available. The mobile layout was checked at 390 px in Chromium. Safari on macOS and Safari on iOS still need device testing before being advertised as supported.

Firefox synthesis was substantially slower than Chromium/WebKit in the proof of concept, so it can have longer waits and gaps. The official inference build initially reserves 512 MiB of WASM memory and can grow; memory-constrained mobile browsers can fail to initialize. Worker/runtime failures surface a retryable error. Storage may be denied, evicted or cleared by private browsing or device policy. A secure context (HTTPS or localhost), Web Workers, WebAssembly SIMD, Web Audio and Web Crypto are required. Romanized Nepali, uncommon names and mixed punctuation can still be imperfect. Speed changes use Web Audio playback rate and alter pitch.

## Licenses and attribution

See `static/tts/THIRD_PARTY_NOTICES.md` and the included full license texts. Nepali dataset/model attribution is Google/OpenSLR 43 under the model card's CC BY-SA 4.0 terms. English LJSpeech is public domain. Sherpa is Apache-2.0, ONNX Runtime and Piper phonemizer code include MIT notices, and eSpeak-NG is GPL-3.0-or-later. The prepared deployment includes the pinned phonemizer and eSpeak source archives alongside binaries; keep those and the notices when redistributing. Sherpa's pinned build scripts and this repository's asset preparation script document the loader/packaging changes.
