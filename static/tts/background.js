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
        this.root.setAttribute('aria-label', 'Background news audio');
        this.root.style.cssText = 'position:fixed;bottom:calc(12px + env(safe-area-inset-bottom));left:12px;right:12px;z-index:9100;padding:12px;background:#f5f3ff;color:#1f2937;border:1px solid #a78bfa;border-radius:12px;font:14px system-ui;box-shadow:0 2px 12px #0003';
        const label = document.createElement('p');
        label.textContent = 'अडियो तयार छ। Play थिचेर फोन लक गर्नुहोस्। / Ready: tap Play, then lock your phone.';
        label.style.margin = '0 0 8px';
        this.audio = document.createElement('audio');
        this.audio.controls = true; this.audio.preload = 'auto'; this.audio.style.cssText = 'width:min(100%,600px);vertical-align:middle';
        this.url = URL.createObjectURL(new Blob([waveHeader(bytes), ...parts], {type:'audio/wav'}));
        this.audio.src = this.url; this.audio.playbackRate = speed;
        this.audio.onplay = () => this.state('playing');
        this.audio.onpause = () => { if (!this.audio.ended) this.state('paused'); };
        this.audio.onended = onStop;
        this.audio.onerror = () => onState('error', 'अडियो बजेन। / Could not play the prepared audio.');
        const stop = document.createElement('button'); stop.textContent = '■ Stop'; stop.onclick = onStop;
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
