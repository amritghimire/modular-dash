# Offline English and Nepali news speech

## Behavior

Article Listen reads the displayed headline and full body. Nepali articles show **🔊 समाचार सुन्नुहोस्**; English articles show **Listen**. The compact player provides pause/resume, stop, 0.75×/1×/1.25×/1.5× speed, and 20 Nepali voices. Nepali Voice 1–18 are the Piper `ne_NP-google-x_low` speakers; Voice 1 is the default. The last two are Shruti 0.9.0's News and Audiobook styles: clearer, but about five times slower to prepare, so they are opt-in. English is read by a Nepali woman's voice: speaker 16 of Piper `ne_NP-google-medium`. eSpeak produces the English sounds and `worker.js` maps each to the nearest Nepali one (`NEPALI_SOUNDS`), which gives a Nepali accent.

**Listen to unread** prepares and plays 20 stories at a time, while preparing at most the next 20. It reads **Main stories** first, once per story: the newest unread report, then up to three earlier headlines in the same language after “Earlier:” or “यसअघि:”. Single reports follow by section, both in the server's Top order. It speaks **section name → source → title → excerpt**, with up to 20 reports from each section. Hearing a story marks its earlier reports read. Source, search and date filters remain active. It does not request full article bodies. This grouping/ranking applies even when the visible list uses Timeline or Latest.

Text is normalized without rewriting numbers, dates or abbreviations. Sentence boundaries and bounded chunks preserve reading order. The dominant script across the full story selects its voice once: the chosen Nepali voice, or the English model with the `en-us` phonemizer. Short embedded words, source names and section labels keep the story’s voice. Unread stories play Nepali first, then English, preserving section order and Top rank within each language. Numeric-only text inherits the story language. Romanized Nepali cannot be detected reliably and is treated as English. Piper voices pronounce numbers, names and abbreviations through eSpeak. Shruti uses its own Nepali frontend, which runs in Pyodide. There is no translation or Hindi substitution.

## Nepali pronunciation labels

`static/tts/pronunciation.js` holds editable speech-only mappings for every configured section and source. Nepali section narration uses Nepali labels, including the requested “Society and public services” → “सामाजिक तथा सर्वसाधारण सुबिधा”. Source names are pronounced in Nepali, including both “onlinekhabar” and “Online Khabar” → “अनलाईनखबर”. Matching ignores case and ordinary whitespace. Brand replacements match whole names rather than substrings of unrelated words. English narration bypasses these replacements.

In English stories, `ENGLISH_NAMES` in the same file lists common Nepali names, places, months and parties as they sound (`Ghimire ghimire`, `Kathmandu kaathmaandu`). `text.js` replaces each with the voice's own sounds inside `[[ ]]`, and the worker passes those through while eSpeak reads the words around them. Names not listed are still read by eSpeak's English rules; add a pair to fix one.

Displayed text, article storage, source attribution and language ordering are unchanged. Unknown labels remain intact. Tests check the configured registry so newly added labels require a pronunciation mapping.

## Architecture and files

The existing application is Rust/Axum with server-rendered HTML and plain JavaScript. News article headlines and body blocks render in `static/app.js`'s `openNewsReader` overlay. Settings use `templates/settings.html`. Existing browser UI preferences already use local storage. There is no frontend framework/bundler or previous inference/WASM worker to replace.

| Path | Role |
| --- | --- |
| `static/app.js` | Small lazy player facade, audio unlocking during a click, article text extraction and lifecycle. Replaces device speech synthesis. |
| `static/tts/player.js` | Web Audio playback, bounded buffering, pause/resume/stop, speed and compact controls. |
| `static/tts/worker.js` | Model downloads and integrity checks, WASM initialization, Nepali/English phonemization and inference. Loads Shruti only when a Shruti voice is chosen. |
| `static/tts/shruti.js` | Shruti Nepali inference: ONNX Runtime sessions, the Pyodide Nepali frontend, long-text splitting and silence trimming. |
| `static/tts/pronunciation.js` | Nepali section labels and source-name pronunciations for speech only. |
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

The default Nepali voice and English use Sherpa-ONNX with Piper models, pinned to the official release archives. The optional Shruti 0.9.0 voice comes from `vendor/shruti-0.9.0.zip`, a copy of the Chrome extension's runtime and models, pinned by SHA-256.

| Asset | Bytes | Download behavior |
| --- | ---: | --- |
| Nepali `ne_NP-google-x_low` model and tokens (`ne.data`) | 27,694,093 | Default Nepali voice; 18 speakers, 16 kHz. |
| First Piper Nepali use, including shared Sherpa assets | about 59.7 MB | Before compression. |
| Shruti models (`shruti-front/acoustic/decoder.onnx`) | 20,146,840 | Only when a Shruti voice is chosen. 24 kHz output. |
| Shruti frontend and vocabulary | 891,062 | Only with Shruti. |
| ONNX Runtime web (`ort*.mjs`, `ort-wasm-simd-threaded.wasm`) | 14,036,189 | Only with Shruti. |
| Pyodide runtime and standard library | 13,848,106 | Only with Shruti. Runs its Nepali text frontend. |
| First Shruti use | about 48.9 MB | Before compression. Does not need the Sherpa assets. |
| English `ne_NP-google-medium` quantized ONNX and tokens (`en.data`) | 22,101,906 | Only when English is requested. 22.05 kHz. |
| Sherpa inference WASM, phonemizer WASM and eSpeak data | 31,800,606 | Shared by Piper Nepali and English. |
| First English use | about 54.2 MB | Before compression. |
| eSpeak and Piper phonemizer source archives | 27,817,463 | Served for redistribution/source access, never loaded for inference. |

The manifest records every generated asset's size and hash. Shruti and Sherpa can both be resident in one worker when a Shruti voice reads Nepali and the queue then reads English.

Without cross-origin isolation, ONNX Runtime runs Shruti on one thread. On an M4 Max, Shruti needed about 0.44 seconds of work per second of audio, against 0.07 for Piper. Preparing the first three unread stories took about 20 seconds with Shruti and 4 seconds with Piper. Four threads brought Shruti to about 6.5 seconds, but isolation needs COOP/COEP headers that would block the news images and YouTube embeds, so the app does not set them.

## Build and run

From the repository root:

```sh
python3 scripts/prepare-nepali-tts.py
SQLX_OFFLINE=true cargo build -p modular-dash-core
SQLX_OFFLINE=true cargo run -p modular-dash-core --bin modular-dash
```

Use the application's existing database and environment setup described in the root README. `docker compose up --build` prepares the public assets in a separate image stage automatically. There is no Python, model execution or TTS service in the application container at runtime.

Preparation downloads pinned binary/model archives once to a temporary download cache. `--downloads /path/to/cache` reuses them, including offline rebuilds after they are present. Checksums are checked before extraction, partial downloads are not accepted, and there are no pip dependencies. The matching JS/WASM artifacts come from one Sherpa release. Scoped loader factories keep the inference and phonemizer runtimes separate within one worker. Nepali ONNX weights are unchanged from that release; model/configuration/tokens and the matching phonemizer data are included.

`vendor/shruti-0.9.0.zip` must be present; the Docker asset stage copies it in. Generated files live under `static/tts/assets/` and are ignored by Git. Use `--output /path/to/assets` and `TTS_ASSET_DIR=/path/to/assets` for another deployment location. Otherwise the server uses `$STATIC_DIR/tts/assets`, with `STATIC_DIR=./static` by default. Use `--version your-new-version` when changing prepared assets; the manifest selects the version and cache identity. Update pinned archive URLs/hashes to change model/runtime versions, then rerun the real browser checks before exposing new speakers. Keep the runtime bindings and binary versions matched.

## Loading, storage and cleanup

Opening a page or article downloads no runtime/model assets. Listen dynamically imports the player and creates its worker. Audio is unlocked during the explicit click, before network or inference work. Unread playback unlocks before fetching section pages too.

IndexedDB database `nepal-glance-tts-v1` stores versioned public assets and small metadata records. Cache Storage is a fallback when IndexedDB writes fail. A small worker-to-page storage broker transfers ArrayBuffers; hashing and inference remain in the worker. Completed assets are verified by size and SHA-256 before use or storage. Manifest fetch failures fall back to the stored manifest. Interrupted downloads do not create complete cached records. If both storage methods fail, the current session can still synthesize and the player reports that downloads were not saved.

Listen requests persistent browser storage where available, reducing automatic eviction when the browser grants it. Settings reports whether persistence was granted. Loading saved assets is labeled separately from network downloads; WASM initialization and article synthesis still happen after reopening the app.

The service worker excludes large TTS assets from its general static cache, and activation removes only its own `nepal-glance-*` versions. It preserves TTS storage. Settings can remove all TTS model/runtime caches and metadata without deleting unrelated app caches. Old asset versions remain removable through this control.

The engine persists across articles when idle. There is at most one generated chunk buffered ahead. Stop, cache removal, article switching and navigation cancel work; a busy worker is terminated to interrupt synchronous inference. Idle workers are released after two minutes. Playback sources are stopped/disconnected, temporary script URLs revoked, and the AudioContext closed on page exit. Article text and generated audio are never persisted to model storage. Web Audio rate controls also change pitch; seeking/whole-article duration are deliberately not shown because audio is generated incrementally.

A previously downloaded model can work without network access. Reading an uncached news article offline still depends on whether its text is available; this change does not cache private articles or replace the application's offline-page policy.

## Background listening on phones

Choose **Listen to unread** to prepare the first story, then play it while the next batches are prepared. Batches grow as 1, 3, 6 and 12 stories, then 20, and each plays as one uninterrupted WAV track. Playback starts automatically where the browser permits it; otherwise tap Play once when ready. During that track, the worker prepares only the next 20 stories. Batches advance in order automatically when the next track is ready, waiting if necessary. The final batch contains the remainder. Source, title and excerpt remain the only unread transcript content. Section headings repeat at batch boundaries for context and do not count toward the 20-story limit.

An article's **Background** button still prepares its complete text as one track. Both modes use an HTML audio element with native seeking, duration and speed. Media Session handlers provide play, pause, stop and seeking where supported, and Audio Session requests the playback category where available. Each complete track can play without synthesis or JavaScript chunk handoffs within that track. Unread retains the current batch and one upcoming batch, with a 64 MiB PCM limit per batch (128 MiB total), rather than generating the entire feed before starting. Audio stays in memory and is released on Stop or navigation. Stop also cancels pending preparation. A failed next batch leaves the current track usable and offers retry at the boundary.

The **Listen** button on a day's summary in News prepares the summary in batches of 2, 4 and then 6 paragraphs.

The progress label names story ranges and a percentage rather than displaying ambiguous chunk fractions. Short sentences are combined into chunks of up to 480 Unicode characters without crossing voice boundaries; generation stays on one worker. Nepali stories still precede English, preserving section and rank order within each language.

On iPhone, iOS may suspend the worker or JavaScript when locked. The current 20-story track is self-contained; preparation of later batches and automatic track changes cannot be guaranteed while locked. If preparation or advancement stops, return to the app to continue. Physical iPhone Safari and installed-app lock-screen playback have not been tested here; desktop WebKit testing does not establish that support. No server TTS or hidden audio keep-alive is used.

References: [WebKit background media handoff issue](https://bugs.webkit.org/show_bug.cgi?id=173332), [Audio Session explainer](https://github.com/w3c/audio-session/blob/main/explainer.md), [Media Session specification](https://www.w3.org/TR/mediasession/).

## Verification

Prepare assets, then run:

```sh
node tests/news-speech.cjs
node tests/news-unread-speech.cjs
node tests/news-background.cjs
TTS_BATCH_TEST=1 TTS_BACKGROUND_TEST=1 node tests/news-offline-tts.cjs
node tests/benchmark-tts-chunks.cjs
node tests/news-reader.cjs
SQLX_OFFLINE=true cargo build --offline -p modular-dash-core
```

The browser tests require Playwright and an installed browser. Existing page tests still accept `NEWS_BROWSER_EXECUTABLE`; the offline suite accepts `TTS_BROWSER=chromium`, `firefox`, or `webkit`. `tests/news-page.cjs --audio-fixture` also runs the offline suite. No running dashboard/database is required for these fixture servers. For another Playwright installation, set `NODE_PATH`; for another browser install location, set `PLAYWRIGHT_BROWSERS_PATH`.

The proof of concept used the requested Nepali paragraph and generated real PCM with the exact Nepali model before UI work. All speaker IDs 0–17 produced finite, non-silent 16 kHz audio in Chromium, Firefox and WebKit. The user listened to the generated paragraph and confirmed the pronunciation was understandable.

Shruti was checked in headless Chromium only: both styles produced finite, non-silent audio, a Shruti voice and English work in one worker, and the default Nepali voice downloads no Shruti files. Nepali text with English words, abbreviations, money and percentages synthesized without errors. The batch test crashes the whole browser on installed Chrome 156 headless, with either engine; it passes on Playwright's bundled Chromium. Firefox and WebKit were not rerun.

Real browser integration checks cover both languages and switching between them, all exposed speakers, every speed option, pause/resume/stop, mobile control width, no initial TTS download, language-specific lazy models, page reload with model network requests refused by the fixture server, cache removal, preserved unrelated caches, bounded long-article buffering, responsive main-thread heartbeat and Stop cancellation. Model network failure is simulated by the server rather than browser interception, to avoid changing WebKit cache behavior during the test.

The prepared single-track mode generated and played real WAV audio in desktop Chromium and WebKit. Checks cover complete duration, pause/resume, native seeking, speed, Stop cleanup and no additional synthesis during playback. `tests/news-background.cjs` checks sample-rate conversion, WAV headers, clipping and cancellation during preparation. Use `TTS_BACKGROUND_TEST=1` to include the native-track checks in the real-browser suite, or add `TTS_CACHE_ONLY=1` to finish after the cache/background checks. These checks do not simulate an iPhone lock screen.

Recorded per-speaker PCM statistics and inference timings for the old 18-speaker Piper voice are in `docs/nepali-tts-browser-results.json`. Final integration runs passed in all three desktop engines.

The existing article display, escaping and Retry checks pass. Text/settings and unread section/rank/pagination/source/filter/cancellation/failure checks pass. The Rust application builds with cached SQLx metadata. The asset whitelist/path-traversal regression test also passes. The full production Docker image was not built locally; its asset preparation command was executed successfully outside Docker. Repository-wide formatting has existing unrelated differences and was not rewritten.

## Larger chunk benchmark

`tests/benchmark-tts-chunks.cjs` compares the existing sentence-based 240-character chunks with packed 480- and 960-character chunks, using identical Nepali/English text, real PCM, per-language warmup and two trials in alternating order. Desktop Chromium results are recorded in `docs/tts-chunk-benchmark.json`; these are not iPhone estimates. Some other local browser tests overlapped the trials, so small timing differences should not be treated as reliable gains.

| Language | Existing 240 (calls / mean time) | Packed 480 | Packed 960 |
| --- | --- | --- | --- |
| Nepali | 8 / 2.715 s | 2 / 2.657 s | 1 / 2.674 s |
| English | 8 / 43.741 s | 1 / 44.004 s | 1 / 43.845 s |

Packing reduced synthesis calls substantially but did not produce a meaningful overall speedup. The implementation uses 480 as a conservative bound, avoiding the larger individual buffers of 960. The main startup improvement is preparing only the first 20 stories, rather than every unread story. No server upgrade changes on-device inference time.

The English row above is the earlier `en_US-ljspeech-high` voice, which was slower than playback. `en_US-ljspeech-medium`, from the same recordings, replaced it: the same text took 5.463 s, 5.532 s and 5.502 s at the three limits, for about 27 s of audio. `ne_NP-google-medium`, used now, runs at a similar speed: about 5.4 s of work for 26 s of audio.

Real native playback across 20/20/5-story batches passed in Chromium and WebKit, including bounded prefetch, automatic source changes and final cleanup. Unit checks also cover failure/retry and cancellation while a next batch is pending. Physical iPhone lock-screen preparation and batch changes remain unverified and subject to iOS suspension.

## Browser limits

The tested desktop engines are Playwright Chromium, Firefox and WebKit on this Mac. These tests generate real audio and schedule Web Audio playback; they are not a claim of testing branded Safari/Chrome releases or physical Android/iOS hardware. No physical mobile browser was available. The mobile layout was checked at 390 px in Chromium. Safari on macOS and Safari on iOS still need device testing before being advertised as supported.

Firefox synthesis was substantially slower than Chromium/WebKit in the proof of concept, so it can have longer waits and gaps. The official inference build initially reserves 512 MiB of WASM memory and can grow; memory-constrained mobile browsers can fail to initialize. Worker/runtime failures surface a retryable error. Storage may be denied, evicted or cleared by private browsing or device policy. A secure context (HTTPS or localhost), Web Workers, WebAssembly SIMD, Web Audio and Web Crypto are required. Romanized Nepali, uncommon names and mixed punctuation can still be imperfect. Speed changes use Web Audio playback rate and alter pitch.

## Licenses and attribution

See `static/tts/THIRD_PARTY_NOTICES.md` and the included full license texts. Nepali dataset/model attribution is Google/OpenSLR 43 under the model card's CC BY-SA 4.0 terms. The English voice uses the same Google/OpenSLR 43 data and terms. Sherpa is Apache-2.0, ONNX Runtime and Piper phonemizer code include MIT notices, and eSpeak-NG is GPL-3.0-or-later. The prepared deployment includes the pinned phonemizer and eSpeak source archives alongside binaries; keep those and the notices when redistributing. Sherpa's pinned build scripts and this repository's asset preparation script document the loader/packaging changes.
