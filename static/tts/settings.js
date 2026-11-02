import {preferences, savePreferences, SPEAKERS, SPEAKER_NAMES, SPEEDS, cacheStatus, clearCache} from './preferences.js';
const root = document.querySelector('[data-tts-settings]');
if (root) {
    const prefs = preferences(), enabled = root.querySelector('[data-tts-enabled]');
    const speaker = root.querySelector('[data-tts-speaker]'), speed = root.querySelector('[data-tts-speed]');
    const status = root.querySelector('[data-tts-cache-status]');
    enabled.checked = prefs.enabled;
    SPEAKERS.forEach(id => speaker.add(new Option(SPEAKER_NAMES[id], id)));
    SPEEDS.forEach(value => speed.add(new Option(value+'×', value)));
    speaker.value = prefs.speaker; speed.value = prefs.speed;
    const save = () => savePreferences({enabled:enabled.checked, speaker:Number(speaker.value), speed:Number(speed.value)});
    enabled.onchange = save; speaker.onchange = save; speed.onchange = save;
    const refresh = async () => {
        const state = await cacheStatus();
        status.textContent = state.available ? 'नेपाली / Nepali: ' + (state.nepali ? 'cached' : 'not downloaded') + ' · English: ' +
            (state.english ? 'cached' : 'not downloaded') + ' · ' + (state.bytes/1048576).toFixed(1) + ' MiB cached. ' + (state.persistent ? 'Persistent storage enabled.' : 'Storage is managed by the browser and may be cleared by the device.') : 'Persistent storage is unavailable. Audio can still work for this visit.';
    };
    root.querySelector('[data-tts-clear]').onclick = async event => {
        const button = event.currentTarget; button.disabled = true;
        try { await clearCache(); await refresh(); }
        catch (_) { status.textContent = 'क्यास हटेन। / Could not clear cached voices.'; }
        finally { button.disabled = false; }
    };
    refresh();
}
