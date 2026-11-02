import {storageInfo, clearStorage} from './storage.js';
// Nepali Shruti styles, sent to the model as its `product` input.
export const SPEAKERS = [0, 1];
export const SPEAKER_NAMES = ['समाचार / News', 'कथा / Audiobook'];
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
    return {available, persistent, nepali:entries.some(entry=>entry.url.endsWith('/shruti-decoder.onnx')), english:entries.some(entry=>entry.url.endsWith('/en.data')), bytes:entries.reduce((sum,entry)=>sum+entry.bytes,0)};
}
export async function clearCache() {
    window.dispatchEvent(new Event('tts-cache-cleared'));
    await clearStorage();
}
