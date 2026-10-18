// Keep numbers, dates, punctuation and abbreviations intact; eSpeak normalizes them.
export function textChunks(input, limit = 240) {
    const entries = Array.isArray(input) ? input : [input];
    const chunks = [];
    for (const entry of entries) {
        const text = String(entry || '').normalize('NFC').replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, '').replace(/\s+/gu,' ').trim();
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
            // Select the phonemizer/model by script runs, including English phrases in Nepali articles.
            const runs = sentence.match(/[\p{Script=Devanagari}]+|[A-Za-z]+|[^\p{Script=Devanagari}A-Za-z]+/gu) || [];
            let current = '', language = /[\p{Script=Devanagari}]/u.test(sentence) ? 'ne' : 'en';
            const flush = () => {
                const chars = Array.from(current.trim());
                let offset = 0;
                while (offset < chars.length) {
                    let end = Math.min(offset + limit, chars.length);
                    if (end < chars.length) { const space = chars.slice(offset, end).lastIndexOf(' '); if (space > 0) end = offset + space; }
                    const part = chars.slice(offset, end).join('').trim();
                    if (/[\p{L}\p{N}]/u.test(part)) chunks.push({text:part, language});
                    offset = end; while (chars[offset] === ' ') offset++;
                }
                current = '';
            };
            for (const run of runs) {
                const next = /[\p{Script=Devanagari}]/u.test(run) ? 'ne' : /[A-Za-z]/.test(run) ? 'en' : language;
                if (next !== language && current.trim()) flush();
                language = next; current += run;
            }
            flush();
        }
    }
    return chunks;
}
