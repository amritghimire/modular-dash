import {preferences, savePreferences, SPEAKERS, SPEAKER_NAMES, SPEEDS} from './preferences.js';
import {textChunks, storyChunks, storyBatches} from './text.js';
import {BackgroundTrack, BatchPlaylist, pcm16, MAX_BACKGROUND_BYTES, BACKGROUND_RATE} from './background.js';
import {handleCacheRequest, requestPersistentStorage} from './storage.js';

export function supported() {
    return Boolean(window.isSecureContext && window.Worker && window.WebAssembly && (window.AudioContext || window.webkitAudioContext) && window.crypto?.subtle);
}
export class NewsPlayer {
    constructor(context, notify) {
        this.context = context; this.notify = notify; this.state = 'idle'; this.generation = 0;
        this.pending = new Map(); this.nextId = 1; this.target = null; this.source = null; this.ready = false;
        this.speed = preferences().speed;
        this.settingsChanged = event => { this.setSpeed(event.detail.speed); if (!event.detail.enabled) this.stop(true); };
        window.addEventListener('tts-preferences', this.settingsChanged);
        this.cacheCleared = () => this.stop(true);
        window.addEventListener('tts-cache-cleared', this.cacheCleared);
    }
    dispose() {
        this.stop(true);
        window.removeEventListener('tts-preferences', this.settingsChanged);
        window.removeEventListener('tts-cache-cleared', this.cacheCleared);
    }
    emit(state, message = '') {
        this.state = state;
        this.notify({target:this.target, state, message, warning:this.storageWarning ? 'डाउनलोड सुरक्षित भएन। / Downloads could not be saved; this visit only.' : ''});
    }
    terminate(reason = new DOMException('Stopped', 'AbortError')) {
        clearTimeout(this.idleTimer);
        this.worker?.terminate(); this.worker = null; this.ready = false;
        for (const pending of this.pending.values()) { clearTimeout(pending.timer); pending.reject(reason); }
        this.pending.clear(); this.busy = false;
    }
    stop(dispose = false) {
        this.generation++;
        this.playlist?.dispose(); this.playlist = null;
        this.backgroundTrack?.dispose(); this.backgroundTrack = null;
        const source = this.source; this.source = null;
        if (source) { source.onended = null; try { source.stop(); } catch (_) {} source.disconnect(); }
        this.buffered = null;
        if (dispose || this.busy || !this.ready) this.terminate();
        else { clearTimeout(this.idleTimer); this.idleTimer = setTimeout(() => this.terminate(), 120000); }
        this.context.suspend().catch(() => {});
        this.emit('idle');
    }
    request(message, id) {
        this.busy = true;
        return new Promise((resolve, reject) => {
            const timer = setTimeout(() => { this.terminate(new Error('Audio initialization or generation timed out')); }, 180000);
            this.pending.set(id, {resolve, reject, timer});
            this.worker.postMessage(message);
        });
    }
    async initialize(language) {
        clearTimeout(this.idleTimer);
        if (this.ready) return;
        this.usedCachedAssets = false;
        this.storageWarning = false;
        const worker = this.worker = new Worker(new URL('./worker.js', import.meta.url));
        this.worker.onerror = error => {
            this.terminate(new Error(error.message || 'Worker failed'));
        };
        this.worker.onmessage = ({data}) => {
            if (data.type === 'cache-request') { handleCacheRequest(worker, data); return; }
            if (data.type === 'progress') {
                if (data.stage === 'storage-unavailable') this.storageWarning = true;
                if (data.stage === 'cached') this.usedCachedAssets = true;
                if (!this.backgroundTrack && this.state !== 'paused' && this.state !== 'playing') {
                    const assetLabel = data.name === 'ne.data' || data.name?.startsWith('shruti-') ? 'नेपाली / Nepali voice' : data.name === 'en.data' ? 'English voice' : 'Speech runtime';
                    const percent = data.total ? Math.round(data.loaded / data.total * 100) + '%' : '';
                    this.emit('loading', data.stage === 'download' ? 'डाउनलोड हुँदैछ… / Downloading ' + assetLabel + '… ' + percent : this.usedCachedAssets ? 'सुरक्षित आवाज लोड हुँदैछ… / Loading saved voice…' : 'आवाज तयार हुँदैछ… / Preparing voice…');
                }
                return;
            }
            const key = data.type === 'ready' || (data.type === 'error' && data.id == null) ? 'init' : data.id;
            const pending = this.pending.get(key);
            if (!pending && data.type === 'error') { this.terminate(); return; }
            if (!pending) return;
            clearTimeout(pending.timer); this.pending.delete(key); this.busy = this.pending.size > 0;
            if (data.type === 'error') pending.reject(new Error(data.message));
            else pending.resolve(data);
        };
        await this.request({type:'init', language, speaker:preferences().speaker}, 'init'); this.ready = true;
    }
    async generate(chunk, speaker = preferences().speaker) {
        const id = this.nextId++;
        return this.request({type:'synthesize', id, ...chunk, speaker}, id);
    }
    setSpeed(speed) {
        this.speed = SPEEDS.includes(speed) ? speed : 1;
        if (this.source) this.source.playbackRate.value = this.speed;
        if (this.backgroundTrack) this.backgroundTrack.audio.playbackRate = this.speed;
    }
    async prepareBackground(input, token, options) {
        const batches = storyBatches(input, options.batchSize || 20, options.ramp || []);
        const speaker = preferences().speaker;
        const render = async (batch, index) => {
            const stories = storyChunks(batch.entries, 480);
            const chunks = stories.flatMap((list, story) => list.map(chunk => ({...chunk, story})));
            const parts = [], marks = []; let bytes = 0;
            for (let i = 0; i < chunks.length; i++) {
                if (marks[chunks[i].story] == null) marks[chunks[i].story] = bytes / 2 / BACKGROUND_RATE;
                if (token !== this.generation) throw new DOMException('Stopped', 'AbortError');
                const message = 'Preparing stories ' + batch.start + '–' + batch.end + ': ' + Math.round(i / chunks.length * 100) + '%';
                if (!this.backgroundTrack || this.backgroundTrack.audio.ended) this.emit('loading', message);
                else this.backgroundTrack.setMessage('Playing or ready · ' + message + ' next. Keep app open to prepare.');
                const audio = await this.generate({text:chunks[i].text, language:chunks[i].language}, speaker);
                if (token !== this.generation) throw new DOMException('Stopped', 'AbortError');
                const part = pcm16(audio.samples, audio.sampleRate);
                bytes += part.byteLength;
                if (bytes > MAX_BACKGROUND_BYTES / 2) throw new Error('background_too_large');
                parts.push(part);
            }
            return {parts, bytes, marks: marks.filter(mark => mark != null)};
        };
        this.playlist = new BatchPlaylist(batches, render, data => {
            this.backgroundTrack = new BackgroundTrack(data.parts, data.bytes, this.speed,
                (state, message = '') => this.emit(state, message), () => this.stop(true));
            this.backgroundTrack.marks = data.marks;
            return this.backgroundTrack;
        }, (state, message) => this.emit(state, message), () => this.stop(true), () => token === this.generation);
        await this.playlist.start();
        if (options.autoPlay && token === this.generation) await this.backgroundTrack?.play();
    }
    // Where the prepared queue is: story n of m, counted across batches.
    progress() {
        const playlist = this.playlist, track = this.backgroundTrack;
        if (!playlist || !track) return null;
        const batch = playlist.batches[playlist.index], marks = track.marks || [0];
        const time = track.audio.currentTime || 0;
        let index = 0;
        marks.forEach((mark, i) => { if (mark <= time + 0.05) index = i; });
        return {story: batch.start + index, total: playlist.batches[playlist.batches.length - 1].end,
            batch: playlist.index, batches: playlist.batches.length, time, message: track.message || ''};
    }
    // Skip to the next story: seek within the prepared batch, or move to the next batch.
    async nextStory() {
        const playlist = this.playlist, track = this.backgroundTrack;
        if (!playlist || !track) return;
        const time = track.audio.currentTime || 0;
        const next = (track.marks || []).find(mark => mark > time + 0.5);
        if (next != null) { track.seek(next); if (track.audio.paused) await track.play(); return; }
        await playlist.advance();
    }
    async toggle(target, text, options = {}) {
        if (target === this.target && this.backgroundTrack && (!options.background || this.state === 'ready')) {
            if (this.playlist?.waiting) { await this.playlist.advance(); return; }
            if (this.state === 'playing') this.backgroundTrack.pause(); else await this.backgroundTrack.play();
            return;
        }
        if (!options.background && target === this.target && this.state === 'playing') {
            await this.context.suspend(); this.emit('paused'); return;
        }
        if (!options.background && target === this.target && this.state === 'paused') {
            await this.context.resume(); this.emit('playing'); return;
        }
        this.stop(); this.target = target;
        if (!preferences().enabled) { this.emit('error', 'अडियो बन्द छ। Settings मा सक्षम गर्नुहोस्।'); return; }
        void requestPersistentStorage();
        const chunks = textChunks(text);
        if (!chunks.length) { this.emit('idle'); return; }
        const token = this.generation;
        this.setSpeed(preferences().speed);
        this.emit('loading', 'आवाज तयार हुँदैछ…');
        try {
            await this.initialize(chunks[0].language);
            if (token !== this.generation) return;
            if (options.background) {
                await this.context.suspend();
                await this.prepareBackground(text, token, options);
                return;
            }
            await this.context.resume();
            if (this.context.state !== 'running') { this.emit('ready', '▶ अडियो बजाउनुहोस् / Play audio'); return; }
            let index = 0;
            const next = () => {
                const chunk = chunks[index++];
                return chunk ? this.generate(chunk) : Promise.resolve(null);
            };
            let pending = next();
            const play = async () => {
                const audio = await pending;
                if (token !== this.generation) return;
                if (!audio) { this.stop(); return; }
                pending = next();
                // Observe a prefetch rejection immediately, even while the current buffer is playing.
                pending.catch(() => {});
                const buffer = this.context.createBuffer(1, audio.samples.length, audio.sampleRate);
                buffer.copyToChannel(audio.samples, 0);
                const source = this.context.createBufferSource();
                source.buffer = buffer; source.playbackRate.value = this.speed; source.connect(this.context.destination);
                this.source = source;
                source.onended = () => { source.disconnect(); this.source = null; play().catch(failed); };
                source.start();
                if (this.state !== 'paused') this.emit('playing', '');
            };
            const failed = error => {
                if (token !== this.generation || error.name === 'AbortError') return;
                this.stop(true);
                this.emit('error', 'अडियो तयार भएन। इन्टरनेट, खाली ठाउँ वा ब्राउजर जाँचेर फेरि प्रयास गर्नुहोस्।');
                console.warn('Offline TTS:', error.message);
            };
            await play().catch(failed);
        } catch (error) {
            if (token !== this.generation || error.name === 'AbortError') return;
            this.stop(true); this.emit('error', error.message === 'background_too_large' ? 'धेरै समाचार भए। कम समाचार छान्नुहोस् वा सामान्य Listen प्रयोग गर्नुहोस्। / Too much audio: select fewer stories or use Listen.' : 'अडियो तयार भएन। डाउनलोड वा ब्राउजर जाँचेर फेरि प्रयास गर्नुहोस्।');
            console.warn('Offline TTS:', error.message);
        }
    }
}

export function mountArticleControls(overlay, player) {
    let controls = overlay.querySelector('[data-tts-controls]');
    if (controls) return;
    const link = document.createElement('link'); link.rel = 'stylesheet'; link.href = '/static/tts/player.css'; document.head.appendChild(link);
    controls = document.createElement('section'); controls.dataset.ttsControls = '';
    controls.className = 'news-audio'; controls.setAttribute('aria-label', 'समाचार अडियो / News audio');
    controls.innerHTML = '<button type="button" data-tts-toggle>Play / Pause</button><button type="button" data-tts-stop>रोक्नुहोस् / Stop</button><label>गति / Speed <select data-tts-speed></select></label><label>नेपाली आवाज / Nepali voice <select data-tts-speaker></select></label><p role="status" aria-live="polite" data-tts-status></p>';
    overlay.querySelector('[data-reader-content]').before(controls);
    const speed = controls.querySelector('[data-tts-speed]'), speaker = controls.querySelector('[data-tts-speaker]');
    SPEEDS.forEach(value => speed.add(new Option(value + '×', value)));
    SPEAKERS.forEach(id => speaker.add(new Option(SPEAKER_NAMES[id], id)));
    const prefs = preferences(); speed.value = prefs.speed; speaker.value = prefs.speaker;
    speed.onchange = () => { savePreferences({speed:Number(speed.value)}); player.setSpeed(Number(speed.value)); };
    speaker.onchange = () => {
        savePreferences({speaker:Number(speaker.value)});
        // Restart explicitly so buffered chunks cannot retain the previous speaker.
        player.stop();
    };
    controls.querySelector('[data-tts-toggle]').onclick = () => overlay.querySelector('[data-reader-listen]').click();
    controls.querySelector('[data-tts-stop]').onclick = () => player.stop();
}
