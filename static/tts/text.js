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
        const text = String(entry && typeof entry === 'object' ? entry.text || '' : entry || '').normalize('NFC').replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, '').replace(/\s+/gu,' ').trim();
        if (!text) continue;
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
