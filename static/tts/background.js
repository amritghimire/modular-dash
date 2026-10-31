// One complete WAV lets the media player continue without JavaScript chunk handoffs.
export const BACKGROUND_RATE = 22050;
export const MAX_BACKGROUND_BYTES = 128 * 1024 * 1024;
export function pcm16(samples, sampleRate) {
    const length = Math.floor(samples.length * BACKGROUND_RATE / sampleRate);
    const bytes = new ArrayBuffer(length * 2), view = new DataView(bytes);
    for (let i = 0; i < length; i++) {
        const position = i * sampleRate / BACKGROUND_RATE, index = Math.floor(position);
        const fraction = position - index;
        const value = samples[index] * (1 - fraction) + samples[Math.min(index + 1, samples.length - 1)] * fraction;
        const clipped = Math.max(-1, Math.min(1, value));
        view.setInt16(i * 2, Math.round(clipped * (clipped < 0 ? 32768 : 32767)), true);
    }
    return bytes;
}
export function waveHeader(bytes) {
    const header = new ArrayBuffer(44), view = new DataView(header);
    const tag = (offset, value) => [...value].forEach((c, i) => view.setUint8(offset + i, c.charCodeAt(0)));
    tag(0, 'RIFF'); view.setUint32(4, 36 + bytes, true); tag(8, 'WAVE'); tag(12, 'fmt ');
    view.setUint32(16, 16, true); view.setUint16(20, 1, true); view.setUint16(22, 1, true);
    view.setUint32(24, BACKGROUND_RATE, true); view.setUint32(28, BACKGROUND_RATE * 2, true);
    view.setUint16(32, 2, true); view.setUint16(34, 16, true); tag(36, 'data'); view.setUint32(40, bytes, true);
    return header;
}
export class BackgroundTrack {
    constructor(parts, bytes, speed, onState, onStop) {
        this.onState = onState;
        this.root = document.createElement('section');
        this.root.dataset.backgroundPlayer = '';
        this.root.className = 'g-bgtrack';
        this.root.setAttribute('aria-label', 'Background news audio');
        const label = this.label = document.createElement('p');
        this.message = 'अडियो तयार छ। Play थिचेर फोन लक गर्नुहोस्। / Ready: tap Play, then lock your phone.';
        label.textContent = this.message;
        this.audio = document.createElement('audio');
        this.audio.preload = 'auto';
        this.load(parts, bytes, speed);
        this.audio.onplay = () => this.state('playing');
        this.audio.onpause = () => { if (!this.audio.ended) this.state('paused'); };
        this.audio.onended = onStop;
        this.audio.onerror = () => onState('error', 'अडियो बजेन। / Could not play the prepared audio.');
        // Pages with the shell's mini-player show the audio there; the panel is the fallback.
        const shellPlayer = document.querySelector('[data-g-player]');
        const stop = document.createElement('button'); stop.type = 'button'; stop.textContent = 'Stop'; stop.onclick = onStop;
        this.audio.controls = !shellPlayer;
        this.root.hidden = Boolean(shellPlayer);
        this.root.append(label, this.audio, stop); document.body.appendChild(this.root);
        try { if (navigator.audioSession) navigator.audioSession.type = 'playback'; } catch (_) {}
        const session = navigator.mediaSession;
        if (session) {
            try { if (globalThis.MediaMetadata) session.metadata = new MediaMetadata({title:'News at a Glance',artist:'Nepali and English news'}); } catch (_) {}
            const handlers = {play:()=>this.play(),pause:()=>this.pause(),stop:onStop,
                seekbackward:event=>this.seek(this.audio.currentTime - (event.seekOffset || 10)),
                seekforward:event=>this.seek(this.audio.currentTime + (event.seekOffset || 10)),
                seekto:event=>this.seek(event.seekTime)};
            for (const [action, handler] of Object.entries(handlers)) { try { session.setActionHandler(action, handler); } catch (_) {} }
        }
    }
    load(parts, bytes, speed) {
        const previous = this.url;
        this.url = URL.createObjectURL(new Blob([waveHeader(bytes), ...parts], {type:'audio/wav'}));
        this.audio.src = this.url; this.audio.playbackRate = speed;
        if (previous) URL.revokeObjectURL(previous);
    }
    setMessage(message) { this.message = message; this.label.textContent = message; }
    state(state) {
        try { if (navigator.mediaSession) navigator.mediaSession.playbackState = state; } catch (_) {}
        this.onState(state);
    }
    async play() {
        try { await this.audio.play(); }
        catch (_) { this.onState('ready', '▶ Play थिच्नुहोस् / Tap Play on the audio player.'); }
    }
    pause() { this.audio.pause(); }
    seek(time) { if (Number.isFinite(this.audio.duration)) this.audio.currentTime = Math.max(0, Math.min(time, this.audio.duration)); }
    dispose() {
        this.audio.onplay = this.audio.onpause = this.audio.onended = this.audio.onerror = null;
        this.audio.pause(); this.audio.removeAttribute('src'); this.audio.load(); this.root.remove();
        URL.revokeObjectURL(this.url);
        const session = navigator.mediaSession;
        if (session) {
            for (const action of ['play','pause','stop','seekbackward','seekforward','seekto']) { try { session.setActionHandler(action,null); } catch (_) {} }
            try { session.metadata = null; session.playbackState = 'none'; } catch (_) {}
        }
    }
}


// Retain the playing track and one prepared batch; never synthesize the whole feed ahead.
export class BatchPlaylist {
    constructor(batches, render, createTrack, onState, onComplete, current) {
        this.batches = batches; this.render = render; this.createTrack = createTrack;
        this.onState = onState; this.onComplete = onComplete; this.current = current;
        this.index = 0; this.active = true;
    }
    range(index) { const batch = this.batches[index]; return 'Stories ' + batch.start + '–' + batch.end; }
    valid() { return this.active && this.current(); }
    async start() {
        const first = await this.render(this.batches[0], 0);
        if (!this.valid()) return;
        this.track = this.createTrack(first);
        this.track.audio.onended = () => { void this.advance(); };
        const onplay = this.track.audio.onplay;
        this.track.audio.onplay = () => {
            if (this.waiting) { this.track.audio.pause(); void this.advance(); }
            else onplay?.();
        };
        this.onState('ready', this.range(0) + ' ready. Tap Play.');
        this.prefetch();
    }
    prefetch() {
        if (!this.valid()) return;
        if (this.index + 1 >= this.batches.length) { this.next = null; this.track.setMessage(this.range(this.index) + ' ready. Final batch.'); return; }
        const index = this.index + 1;
        this.track.setMessage(this.range(this.index) + ' ready. Preparing ' + this.range(index).toLowerCase() + ' next. iPhone may pause preparation when locked.');
        this.next = this.render(this.batches[index], index).then(data => {
            if (this.valid() && index === this.index + 1) this.track.setMessage(this.range(this.index) + ' ready · ' + this.range(index) + ' ready next.');
            return {data};
        }, error => {
            if (this.valid()) this.track.setMessage(this.range(this.index) + ' ready. Next batch could not be prepared; tap Play after this batch to retry.');
            return {error};
        });
    }
    async advance() {
        if (!this.valid() || this.advancing) return;
        if (this.index + 1 >= this.batches.length) { this.onComplete(); return; }
        this.advancing = true;
        let shouldPlay = false;
        try {
            if (!this.next) this.prefetch();
            this.onState('loading', 'Preparing ' + this.range(this.index + 1).toLowerCase() + '…');
            const result = await this.next;
            if (!this.valid()) return;
            if (result.error) {
                this.next = null;
                this.waiting = true;
                this.onState('ready', 'Next batch failed. Tap Play to retry.');
                return;
            }
            this.index++;
            this.track.load(result.data.parts, result.data.bytes, this.track.audio.playbackRate);
            this.track.marks = result.data.marks;
            this.next = null; this.waiting = false;
            this.prefetch();
            shouldPlay = true;
        } finally { this.advancing = false; }
        if (shouldPlay && this.valid()) await this.track.play();
    }
    dispose() { this.active = false; this.next = null; }
}
