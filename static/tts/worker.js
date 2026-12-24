/* Public model assets are cached here. Article text and generated audio are never cached. */
let manifest, base, cacheName, inference, phonemizer, engine, activeLanguage, sherpaLoading, shrutiLoading;
let chain = Promise.resolve();
const progress = (stage, fields = {}) => self.postMessage({type:'progress', stage, ...fields});
const storageRequests = new Map();
let storageId = 0;
function storage(operation, cacheName, url, buffer) {
    const requestId = ++storageId;
    return new Promise(resolve => {
        storageRequests.set(requestId, resolve);
        self.postMessage({type:'cache-request', requestId, operation, cacheName, url, buffer}, buffer ? [buffer] : []);
    });
}
async function loadManifest() {
    const url = new URL('./assets/manifest.json', self.location.href).href;
    let buffer;
    try {
        const response = await fetch(url, {cache:'no-store'});
        if (!response.ok) throw new Error('TTS assets are not installed');
        const stored = await storage('write', 'news-tts-manifest-v1', url, await response.arrayBuffer());
        buffer = stored.buffer;
        if (stored.error) progress('storage-unavailable');
    } catch (error) {
        buffer = (await storage('read', 'news-tts-manifest-v1', url)).buffer;
        if (!buffer) throw error;
    }
    manifest = JSON.parse(new TextDecoder().decode(buffer));
    if (!/^[a-zA-Z0-9._-]+$/.test(manifest.version) || !manifest.models?.ne || !manifest.models?.en) throw new Error('Invalid TTS manifest');
    base = new URL('./assets/' + manifest.version + '/', self.location.href);
    cacheName = 'news-tts-' + manifest.version;
}
async function asset(name) {
    const expected = manifest.assets[name];
    if (!expected || !/^[a-zA-Z0-9._-]+$/.test(name)) throw new Error('Unknown TTS asset');
    const url = new URL(name, base).href;
    const verify = async buffer => {
        if (buffer.byteLength !== expected.bytes) return false;
        const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', buffer));
        return Array.from(hash, n => n.toString(16).padStart(2,'0')).join('') === expected.sha256;
    };
    const cached = await storage('read', cacheName, url);
    if (cached.buffer) {
        if (await verify(cached.buffer)) { progress('cached', {name, loaded:expected.bytes, total:expected.bytes}); return cached.buffer; }
        await storage('delete', cacheName, url);
    }
    const response = await fetch(url, {cache:'no-store'});
    if (!response.ok) throw new Error('Could not download ' + name);
    let buffer;
    if (response.body?.getReader) {
        const reader = response.body.getReader(), bytes = new Uint8Array(expected.bytes);
        let loaded = 0;
        while (true) {
            const {value, done} = await reader.read();
            if (done) break;
            if (loaded + value.length > bytes.length) { await reader.cancel(); throw new Error('Unexpected asset size'); }
            bytes.set(value, loaded); loaded += value.length;
            progress('download', {name, loaded, total:expected.bytes});
        }
        if (loaded !== bytes.length) throw new Error('Interrupted download');
        buffer = bytes.buffer;
    } else buffer = await response.arrayBuffer();
    if (!await verify(buffer)) throw new Error('TTS asset checksum mismatch');
    const stored = await storage('write', cacheName, url, buffer);
    buffer = stored.buffer;
    if (stored.error) progress('storage-unavailable');
    return buffer;
}
async function script(name) {
    const bytes = await asset(name);
    const url = URL.createObjectURL(new Blob([bytes], {type:'application/javascript'}));
    try { importScripts(url); } finally { URL.revokeObjectURL(url); }
}
async function withTimeout(promise) {
    let timer;
    const timeout = new Promise((_, reject) => { timer = setTimeout(() => reject(new Error('WASM initialization timed out')), 90000); });
    try { return await Promise.race([promise, timeout]); } finally { clearTimeout(timer); }
}
function loadSherpa() {
    sherpaLoading ||= (async () => {
        for (const name of ['sherpa-runtime.js', 'sherpa-bindings.js', 'phonemizer-runtime.js', 'phonemizer-bindings.js']) await script(name);
        const [wasm, phonemeWasm, phonemeData] = await Promise.all(['sherpa.wasm', 'phonemizer.wasm', 'phonemizer.data'].map(asset));
        progress('initialize');
        const [sherpa, piper] = await withTimeout(Promise.all([
            self.createNepaliInferenceModule({wasmBinary:wasm, getPreloadedPackage:() => new ArrayBuffer(0), print:() => {}, printErr:console.warn}),
            self.createNepaliPhonemeModule({wasmBinary:phonemeWasm, getPreloadedPackage:() => phonemeData, print:() => {}, printErr:console.warn})
        ]));
        inference = sherpa; phonemizer = self.createNepaliPhonemizer(piper);
        if (phonemizer.initialize() < 0) throw new Error('Phonemizer initialization failed');
    })().catch(error => { sherpaLoading = null; throw error; });
    return sherpaLoading;
}
function loadShruti() {
    shrutiLoading ||= (async () => {
        importScripts(new URL('./shruti.js', self.location.href).href);
        progress('initialize');
        return withTimeout(self.createShrutiEngine(asset, script, base));
    })().catch(error => { shrutiLoading = null; throw error; });
    return shrutiLoading;
}
// Shruti is an optional Nepali voice: it sounds better but takes about five times longer.
const usesShruti = (language, speaker) => language === 'ne' && Boolean(manifest.shruti?.speakers.includes(speaker));
async function languageModel(language, speaker) {
    const config = manifest.models[language];
    if (!config) throw new Error('Unsupported language');
    if (usesShruti(language, speaker)) return loadShruti();
    if (activeLanguage === language) return;
    progress('model', {language});
    await loadSherpa();
    const bytes = await asset(config.file);
    if (engine) { engine.free(); engine = null; }
    if (activeLanguage) { inference.FS_unlink('/model.onnx'); inference.FS_unlink('/tokens.txt'); }
    inference.FS_createDataFile('/', 'model.onnx', new Uint8Array(bytes, 0, config.modelBytes), true, true, true);
    inference.FS_createDataFile('/', 'tokens.txt', new Uint8Array(bytes, config.modelBytes), true, true, true);
    activeLanguage = language;
    engine = createOfflineTts(inference, {
        offlineTtsModelConfig: {offlineTtsVitsModelConfig: {model:'./model.onnx', tokens:'./tokens.txt', noiseScale:0.667, noiseScaleW:0.8, lengthScale:1}, numThreads:1, debug:0, provider:'cpu'},
        ruleFsts:'', ruleFars:'', maxNumSentences:1
    });
    if (!engine.handle || engine.numSpeakers !== config.speakers.length || engine.sampleRate !== config.sampleRate || engine.lang.split('-')[0] !== (config.modelLanguage || config.phonemeVoice)) throw new Error('Unexpected TTS model configuration: ' + JSON.stringify({language, speakers:engine.numSpeakers, rate:engine.sampleRate, voice:engine.lang}));
}
// The English voice is a Nepali speaker, so eSpeak's English sounds become the nearest Nepali ones.
const NEPALI_SOUNDS = {
    'ɑːɹ':'aːɾ', 'ɔːɹ':'oːɾ', 'ɜː':'ʌɾ', 'ɚ':'əɾ', 'aɪ':'aːɪ', 'aʊ':'aːʊ', 'ɔɪ':'oːɪ', 'eɪ':'eː', 'oʊ':'oː', 'iː':'iː', 'uː':'uː',
    'ɑː':'ʌ', 'ɔː':'oː', 'ɔ':'oː', 'æ':'ɛː', 'ɛ':'eː', 'ɐ':'ə', 'ᵻ':'ɪ', 'ʊ':'u', 'tʃ':'c', 'dʒ':'ɟ', 'ʒ':'ɟ', 't':'ʈ', 'd':'ɖ',
    'ɾ':'ʈ', 'ʔ':'ʈ', 'θ':'tʰ', 'ð':'d', 'ɹ':'ɾ', 'f':'pʰ', 'v':'bʰ', 'z':'s', '\u0329':'',
};
const NEPALI_SOUND = new RegExp(Object.keys(NEPALI_SOUNDS).join('|'), 'gu');
const nepaliAccent = sounds => sounds.replace(/(^|[^\p{L}ˈˌ])([ˈˌ]?)æ/gu, '$1$2e').replace(NEPALI_SOUND, sound => NEPALI_SOUNDS[sound]);
// Names marked [[…]] already hold the voice's sounds; eSpeak reads the text between them.
function phonemesFor(text, voice) {
    const codes = value => Array.from(value, char => char.codePointAt(0));
    const sentences = [[]];
    for (const piece of text.split(/(\[\[.*?\]\])/)) {
        if (piece.startsWith('[[')) { sentences.at(-1).push(...codes(piece.slice(2, -2))); continue; }
        const [, possessive, marks, rest] = piece.match(/^(['’]s(?!\p{L}))?([\s,.;:!?()"“”‘’—–-]*)([^]*)$/u);
        if (possessive) sentences.at(-1).push(...codes('s'));
        if (marks && sentences.at(-1).length) sentences.at(-1).push(...codes((marks.match(/[,.;:!?]/)?.[0] || '') + ' '));
        if (/[.!?]["”’)]*(\s|$)/.test(marks)) sentences.push([]);
        if (!/[\p{L}\p{N}]/u.test(rest)) continue;
        (phonemizer.phonemize(rest.trim(), voice) || []).forEach((sentence, i) => {
            if (i) sentences.push([]);
            sentences.at(-1).push(...codes(nepaliAccent(String.fromCodePoint(...sentence))));
        });
        if (/[.!?]["”’)]*\s*$/.test(rest)) sentences.push([]);
        else if (/[^\p{L}\p{N}]$/u.test(rest)) sentences.at(-1).push(32);
    }
    return sentences.filter(sentence => sentence.length);
}
async function handle(data) {
    if (data.type === 'init') {
        const simd = new Uint8Array([0,97,115,109,1,0,0,0,1,4,1,96,0,0,3,2,1,0,10,23,1,21,0,253,12,...new Array(16).fill(0),26,11]);
        if (!WebAssembly.validate(simd)) throw new Error('Update your browser: WASM SIMD is required');
        await loadManifest();
        await languageModel(data.language || 'ne', data.speaker);
        self.postMessage({type:'ready', models:manifest.models, version:manifest.version});
    } else if (data.type === 'synthesize') {
        const speaker = data.language === 'ne' ? data.speaker : manifest.models.en.speaker;
        const model = await languageModel(data.language, speaker);
        const config = manifest.models[data.language];
        if (usesShruti(data.language, speaker)) {
            const audio = await model.generate(data.text, manifest.shruti.speakers.indexOf(speaker));
            self.postMessage({type:'audio', id:data.id, language:data.language, speaker, samples:audio.samples, sampleRate:audio.sampleRate}, [audio.samples.buffer]);
            return;
        }
        if (!config.speakers.includes(speaker)) throw new Error('Invalid speaker');
        const phonemes = data.language === 'en' ? phonemesFor(data.text, config.phonemeVoice)
            : (phonemizer.phonemize(data.text, config.phonemeVoice) || []).filter(sentence => sentence.length);
        if (!phonemes.length) throw new Error('No phonemes');
        const audio = engine.generateWithConfig('', {phonemeCodepoints:phonemes, sid:speaker, speed:1});
        if (!audio.samples.length || !audio.samples.every(Number.isFinite)) throw new Error('Invalid generated audio');
        self.postMessage({type:'audio', id:data.id, language:data.language, speaker, samples:audio.samples, sampleRate:audio.sampleRate}, [audio.samples.buffer]);
    }
}
self.onmessage = ({data}) => {
    if (data.type === 'cache-result') {
        storageRequests.get(data.requestId)?.(data); storageRequests.delete(data.requestId); return;
    }
    chain = chain.then(() => handle(data)).catch(error => {
        console.warn('TTS worker:', error.message);
        self.postMessage({type:'error', id:data.id, message:String(error.message || error)});
    });
};
