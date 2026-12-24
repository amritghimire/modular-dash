import {englishSpeechText, nepaliSpeechText} from './pronunciation.js';

// Choose once per story, so names and short embedded phrases keep the story's voice.
export function storyLanguage(text) {
    const value = String(text || '');
    const nepali = (value.match(/\p{Script=Devanagari}/gu) || []).length;
    const english = (value.match(/[A-Za-z]/g) || []).length;
    return nepali > 0 && nepali >= english ? 'ne' : 'en';
}

// Keep numbers, dates, punctuation and abbreviations intact; eSpeak normalizes them.
export function textChunks(input, limit = 240) {
    const entries = Array.isArray(input) ? input : [input];
    const chunks = [];
    const defaultLanguage = storyLanguage(entries.map(entry => typeof entry === 'object' && entry ? entry.text || '' : entry || '').join(' '));
    for (const entry of entries) {
        const language = entry && ['ne','en'].includes(entry.language) ? entry.language : defaultLanguage;
        let text = String(entry && typeof entry === 'object' ? entry.text || '' : entry || '').normalize('NFC').replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, '').replace(/\s+/gu,' ').trim();
        if (!text) continue;
        if (language === 'ne') text = nepaliSpeechText(text, entry?.kind);
        else text = englishSpeechText(text);
        const sentences = [];
        let start = 0;
        for (let i = 0; i < text.length; i++) {
            const c = text[i];
            let period = false;
            if (c === '.' && !/\d/.test(text[i-1] || '')) {
                const word = text.slice(start, i).match(/([\p{L}.]+)$/u)?.[1] || '';
                period = !/^(?:Mr|Mrs|Ms|Dr|Prof|Sr|Jr|St|vs|etc|e\.g|i\.e|[A-Za-z])$/i.test(word);
            }
            if ((/[।!?]/u.test(c) || period) && (!text[i+1] || /\s/.test(text[i+1]))) {
                sentences.push(text.slice(start, i+1)); start = i+1;
            }
        }
        if (text.slice(start).trim()) sentences.push(text.slice(start));
        for (const sentence of sentences) {
            const chars = Array.from(sentence.trim());
            let offset = 0;
            while (offset < chars.length) {
                let end = Math.min(offset + limit, chars.length);
                if (end < chars.length) { const space = chars.slice(offset, end).lastIndexOf(' '); if (space > 0) end = offset + space; }
                const part = chars.slice(offset, end).join('').trim();
                if (/[\p{L}\p{N}]/u.test(part)) chunks.push({text:part, language});
                offset = end; while (chars[offset] === ' ') offset++;
            }
        }
    }
    return chunks;
}

// Combine short sentences without changing their order or crossing a voice boundary.
export function packedChunks(input, limit = 480) {
    const chunks = textChunks(input, limit), packed = [];
    for (const chunk of chunks) {
        const previous = packed[packed.length - 1];
        if (previous && previous.language === chunk.language && Array.from(previous.text + ' ' + chunk.text).length <= limit) previous.text += ' ' + chunk.text;
        else packed.push({...chunk});
    }
    return packed;
}

// `ramp` sets the first batch sizes (e.g. [3, 6, 12]) so playback starts after a few
// stories and later batches are prepared while earlier ones play.
export function storyBatches(entries, size = 20, ramp = []) {
    if (!Array.isArray(entries) || !entries.some(entry => entry?.storyId != null)) return [{entries, start:1, end:1}];
    const batches = [];
    let current, section, lastSection, count = 0;
    const limit = () => ramp[batches.length - 1] || size;
    for (const entry of entries) {
        if (entry.kind === 'section') { section = entry; continue; }
        if (entry.storyId == null) continue;
        if (!current || current.end - current.start + 1 >= limit()) { current = {entries:[],start:count + 1,end:count}; batches.push(current); lastSection = null; }
        if (section && lastSection !== section) { current.entries.push(section); lastSection = section; }
        current.entries.push(entry); count++; current.end = count;
    }
    return batches;
}

// Pack each story on its own (with the section heading before it), so the player knows
// where every story starts in the prepared audio.
export function storyChunks(entries, limit = 480) {
    const stories = [];
    let pending = [];
    for (const entry of entries) {
        if (entry?.kind === 'section') { pending.push(entry); continue; }
        pending.push(entry);
        if (entry?.storyId != null) { stories.push(packedChunks(pending, limit)); pending = []; }
    }
    if (pending.length && stories.length) stories[stories.length - 1].push(...packedChunks(pending, limit));
    else if (pending.length) stories.push(packedChunks(pending, limit));
    return stories;
}
