// Shruti 0.9.0 inference, adapted from the selected extension. Playback stays in player.js.
self.createShrutiEngine = async function(asset, script, base) {
    const urls = [];
    const blob = async (name, type = 'application/javascript') => {
        const url = URL.createObjectURL(new Blob([await asset(name)], {type}));
        urls.push(url); return url;
    };
    try {
        const ort = await import(await blob('ort.mjs'));
        ort.env.wasm.numThreads = self.crossOriginIsolated ? Math.min(4, Math.max(1, (navigator.hardwareConcurrency || 1) - 1)) : 1;
        ort.env.wasm.proxy = false;
        ort.env.wasm.wasmPaths = {mjs:await blob('ort-wasm-simd-threaded.mjs'), wasm:await blob('ort-wasm-simd-threaded.wasm', 'application/wasm')};
        // Pyodide fetches these by URL internally. Route them through the verified offline cache.
        const networkFetch = self.fetch.bind(self);
        const pythonFiles = ['pyodide.asm.wasm', 'python_stdlib.zip', 'pyodide-lock.json'];
        const cachedPython = new Map(await Promise.all(pythonFiles.map(async name => [new URL(name, base).href, await asset(name)])));
        self.fetch = (input, options) => {
            const url = typeof input === 'string' ? input : input.url || String(input);
            const bytes = cachedPython.get(url);
            return bytes ? Promise.resolve(new Response(bytes, {headers:{'Content-Type':url.endsWith('.wasm') ? 'application/wasm' : 'application/octet-stream'}})) : networkFetch(input, options);
        };
        let python;
        try {
            await script('pyodide.asm.js');
            const {loadPyodide} = await import(await blob('pyodide.mjs'));
            python = await loadPyodide({indexURL:base.href, stdout:() => {}, stderr:console.warn});
        } finally { self.fetch = networkFetch; }
        python.unpackArchive(await asset('shruti-frontend.zip'), 'zip', {extractDir:'/'});
        python.runPython(`import sys
from pathlib import Path
sys.path.insert(0, '/frontend')
from nepali_frontend import data as frontend_data
frontend_data.DATA_DIR = Path('/frontend/data/frontend')
from real_nepali.align import analyze
def shruti_phonemize(text):
    return analyze(text, profile='real_nepali_v0.3').ipa
`);
        const phonemize = python.globals.get('shruti_phonemize');
        phonemize('ॐ');
        const vocab = JSON.parse(new TextDecoder().decode(await asset('shruti-vocab.json')));
        const sessions = {};
        for (const name of ['front', 'acoustic', 'decoder']) {
            sessions[name] = await ort.InferenceSession.create(await asset('shruti-' + name + '.onnx'), {
                executionProviders:['wasm'], graphOptimizationLevel:'all', enableCpuMemArena:false, enableMemPattern:false
            });
        }
        const f32 = (data, shape) => new ort.Tensor('float32', data, shape);
        const i64 = (data, shape) => new ort.Tensor('int64', BigInt64Array.from(data, x => BigInt(x)), shape);
        async function render(text, style) {
            const ids = [0];
            for (const c of phonemize(text)) {
                if (vocab[c] === undefined) throw new Error('Unsupported Nepali phoneme: ' + c);
                ids.push(vocab[c]);
            }
            ids.push(0);
            if (ids.length > 510) return split(text, style);
            const inputs = {tokens:i64(ids, [1, ids.length]), product:i64([style], [1])};
            const allocated = Object.values(inputs);
            let tooLong = false;
            try {
                const {prosody} = await sessions.front.run(inputs); allocated.push(prosody);
                const {frames, indices, positions} = timeline(prosody.data);
                if (frames > 2200) tooLong = true;
                else {
                    const extra = {indices:i64(indices, [frames]), positions:f32(positions, [1, frames, 3]), noise:f32(normalNoise(frames * 192, 7301), [1, frames, 192])};
                    allocated.push(...Object.values(extra));
                    const acoustic = await sessions.acoustic.run({...inputs, prosody, ...extra}); allocated.push(...Object.values(acoustic));
                    const excitation = f32(normalNoise(frames * 480, 7302), [1, frames * 480, 1]); allocated.push(excitation);
                    const decoded = await sessions.decoder.run({...acoustic, excitation}); allocated.push(...Object.values(decoded));
                    const raw = new Float32Array(decoded.audio.data);
                    if (!raw.length || !raw.every(Number.isFinite)) throw new Error('Shruti produced invalid audio');
                    return trimSilence(raw, 24000);
                }
            } finally { for (const tensor of allocated) tensor.dispose(); }
            if (tooLong) return split(text, style);
        }
        async function split(text, style) {
            const spaces = [...text.matchAll(/\s+/gu)];
            if (!spaces.length) throw new Error('This Nepali word or number is too long to read. Please shorten it.');
            const middle = spaces.reduce((best, match) => Math.abs(match.index - text.length / 2) < Math.abs(best.index - text.length / 2) ? match : best);
            const left = await render(text.slice(0, middle.index), style);
            const right = await render(text.slice(middle.index + middle[0].length), style);
            const audio = new Float32Array(left.length + right.length); audio.set(left); audio.set(right, left.length);
            return audio;
        }
        // Trimmed chunks would run together; leave a sentence-sized pause after each one.
        return {generate:async (text, style) => {
            const speech = await render(text, style), samples = new Float32Array(speech.length + 24000 * 0.25);
            samples.set(speech);
            return {samples, sampleRate:24000};
        }};
    } finally { for (const url of urls) URL.revokeObjectURL(url); }
};
function roundEven(x) { const b = Math.floor(x); return x - b === 0.5 ? b + (b % 2) : Math.round(x); }
function timeline(prosody) {
    const n = prosody.length / 4, durations = [];
    for (let i = 0; i < n; i++) durations.push(Math.max(1, Math.min(24, roundEven(Math.exp(prosody[i * 4])))));
    const sum = durations.reduce((a, b) => a + b, 0), frames = roundEven(sum * 2.5), indices = [], positions = new Float32Array(frames * 3);
    let cumulative = 0, last = 0, j = 0;
    for (let t = 0; t < n; t++) {
        cumulative += durations[t];
        const edge = roundEven(Math.fround(Math.fround(cumulative / sum) * frames)), duration = edge - last; last = edge;
        for (let k = 0; k < duration; k++, j++) { indices.push(t); positions[j * 3] = j / Math.max(frames - 1, 1); positions[j * 3 + 1] = t / Math.max(n - 1, 1); positions[j * 3 + 2] = k / Math.max(duration - 1, 1); }
    }
    return {frames, indices, positions};
}
function normalNoise(size, seed) {
    let state = seed | 0;
    const uniform = () => { state ^= state << 13; state ^= state >>> 17; state ^= state << 5; return ((state >>> 0) + 1) / 4294967297; };
    const noise = new Float32Array(size);
    for (let i = 0; i < size; i += 2) { const r = Math.sqrt(-2 * Math.log(uniform())), v = 2 * Math.PI * uniform(); noise[i] = r * Math.cos(v); if (i + 1 < size) noise[i + 1] = r * Math.sin(v); }
    return noise;
}
function trimSilence(audio, rate) {
    let peak = 0; for (const value of audio) peak = Math.max(peak, Math.abs(value));
    if (!peak) return audio;
    let first = 0, last = audio.length - 1;
    while (first < audio.length && Math.abs(audio[first]) < peak * 0.02) first++;
    while (last > first && Math.abs(audio[last]) < peak * 0.02) last--;
    if (first >= last) return audio;
    const margin = Math.round(rate * 0.015);
    return audio.subarray(Math.max(0, first - margin), Math.min(audio.length, last + 1 + margin));
}
