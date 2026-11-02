import {storageInfo, clearStorage} from './storage.js';
// 0–17 are the Piper Nepali voices. 18 and 19 are Shruti's news and audiobook styles:
// clearer, but about five times slower to prepare.
export const SPEAKERS = Array.from({length:20}, (_, id) => id);
export const SPEAKER_NAMES = SPEAKERS.map(id => id < 18 ? 'Nepali Voice ' + (id + 1) : 'Shruti ' + (id === 18 ? 'News' : 'Audiobook') + ' (clearer, slower)');
export const SPEEDS = [0.75, 1, 1.25, 1.5];
// Which stories the unread queue reads: Nepali, English or both. Set from the welcome card.
export const LANGUAGES = ['ne', 'en', 'both'];
const KEY = 'mdOfflineTts';
export function preferences() {
    let saved = {};
    try { saved = JSON.parse(localStorage.getItem(KEY) || '{}'); } catch (_) {}
    if (!saved || typeof saved !== 'object') saved = {};
    return {enabled:saved.enabled !== false, speaker:SPEAKERS.includes(saved.speaker) ? saved.speaker : 0, speed:SPEEDS.includes(saved.speed) ? saved.speed : 1, language:LANGUAGES.includes(saved.language) ? saved.language : 'both'};
}
export function savePreferences(values) {
    const next = {...preferences(), ...values};
    if (!SPEAKERS.includes(next.speaker) || !SPEEDS.includes(next.speed) || !LANGUAGES.includes(next.language)) throw new Error('Invalid speech preference');
    try { localStorage.setItem(KEY, JSON.stringify(next)); } catch (_) {}
    window.dispatchEvent(new CustomEvent('tts-preferences', {detail:next}));
    return next;
}
export async function cacheStatus() {
    const {available, entries, persistent} = await storageInfo();
    return {available, persistent, nepali:entries.some(entry=>/\/(ne\.data|shruti-decoder\.onnx)$/.test(entry.url)), english:entries.some(entry=>entry.url.endsWith('/en.data')), bytes:entries.reduce((sum,entry)=>sum+entry.bytes,0)};
}
export async function clearCache() {
    window.dispatchEvent(new Event('tts-cache-cleared'));
    await clearStorage();
}
