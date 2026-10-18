const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync('static/app.js', 'utf8');
const speechCode = source.slice(source.indexOf('window.readerSpeech ='), source.indexOf('\nwindow.openNewsReader'));
function fixture(voices = []) {
    const spoken = [], listeners = new Map();
    const synth = { getVoices: () => voices, speak: u => spoken.push(u), cancel() {}, pause() {}, resume() {},
        addEventListener: (name, fn) => listeners.set(name, fn), removeEventListener: name => listeners.delete(name) };
    const window = { speechSynthesis: synth, SpeechSynthesisUtterance: function() {}, addEventListener() {} };
    vm.runInNewContext(speechCode, { window, SpeechSynthesisUtterance: function(text) { this.text = text; }, setTimeout, clearTimeout });
    return { speech: window.readerSpeech, spoken, ready(next) { voices = next; listeners.get('voiceschanged')?.(); } };
}
(async () => {
    const unsupported = {addEventListener() {}};
    vm.runInNewContext(speechCode, {window:unsupported});
    assert.equal(unsupported.readerSpeech.available, false);
    await unsupported.readerSpeech.toggle({}, 'Not supported');
    const f = fixture(), button = {};
    const waiting = f.speech.toggle(button, 'English headline.');
    assert.equal(button.textContent, 'Loading voices…');
    f.ready([]);
    assert.equal(f.spoken.length, 0);
    f.ready([{ lang: 'en-US' }]); await waiting;
    assert.equal(f.spoken[0].voice.lang, 'en-US');
    await f.speech.toggle(button, 'unused'); assert.equal(button.textContent, '▶ Resume');
    await f.speech.toggle(button, 'unused'); assert.equal(button.textContent, '⏸ Pause');
    const stale = f.spoken[0]; f.speech.stop(); stale.onend(); assert.equal(f.spoken.length, 1);
    for (const voices of [[{ lang: 'ne-NP' }], [{ lang: 'hi-IN' }], [{ lang: 'en-US' }], []]) {
        const x = fixture(voices);
        await x.speech.toggle({}, 'नेपाल समाचार।');
        assert.equal(x.spoken[0].lang, voices[0]?.lang === 'en-US' ? 'ne-NP' : voices[0]?.lang || 'ne-NP');
        x.spoken[0].onerror({ error: 'language-unavailable' });
    }
    const x = fixture([{ lang: 'en-US' }, { lang: 'ne-NP' }]);
    await x.speech.toggle({}, ['English headline.', 'नेपाल समाचार।', 'word '.repeat(150)]);
    for (let i = 0; i < x.spoken.length; i++) {
        assert.ok(x.spoken[i].text.length <= 200);
        x.spoken[i].onend();
    }
    assert.equal(x.spoken[1].lang, 'ne-NP');
    // Splitting must preserve all non-whitespace characters, including multiline Unicode.
    const longText = 'first line\nsecond line ' + 'नेपाल '.repeat(100) + '😀'.repeat(230);
    const multiline = fixture([{lang:'en-US'}, {lang:'ne-NP'}]);
    await multiline.speech.toggle({}, longText);
    for (let i = 0; i < multiline.spoken.length; i++) multiline.spoken[i].onend();
    assert.equal(multiline.spoken.map(u => u.text).join('').replace(/\s/gu,''), longText.replace(/\s/gu,''));
    assert.ok(multiline.spoken.every(u => Array.from(u.text).length <= 200));
    const canceled = fixture();
    const pending = canceled.speech.toggle({}, 'Do not speak'); canceled.speech.stop();
    await pending; canceled.ready([{lang:'en-US'}]); assert.equal(canceled.spoken.length, 0);
    const states = [];
    const observed = fixture([{lang:'en-US'}]); observed.speech.subscribe(s => states.push(s.state));
    await observed.speech.toggle({}, 'Retry me'); observed.spoken[0].onerror({error:'not-allowed'});
    assert.equal(observed.speech.getState().state, 'ready');
    assert.ok(states.includes('playing'));
    console.log('Speech voice loading, fallback, controls, text preservation, errors, and cancellation passed.');
})().catch(error => { console.error(error); process.exitCode = 1; });
