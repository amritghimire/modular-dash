const assert = require('node:assert/strict');
const fs = require('node:fs');
const { JSDOM } = require('jsdom');
const script = fs.readFileSync('static/page-layout.js', 'utf8');
const attr = state => JSON.stringify(state).replace(/"/g, '&quot;');
const html = state => `<button data-layout-open="nepse">Reorder</button>
<div class="np-container" data-layout="nepse" data-layout-state="${attr(state)}">
  <p class="np-intro">Intro</p><div class="np-section-label">Today</div>
  <div id="market-block"><div id="market-wrap" class="lay-headwrap"><section><h2>📊 Market <span class="np-ts">(session 1)</span></h2><p>Index</p></section></div></div>
  <section id="eod-block"><h2>EOD</h2><p class="body">Report</p></section>
  <section id="alerts-block" style="display:none"><h2>🔔 Alerts</h2></section>
  <details id="daily-brief"><summary>Brief <span class="np-note">AI</span></summary><details id="inner" open><summary>Inner</summary></details></details>
</div>`;
const load = (state = {}, legacy) => {
  const dom = new JSDOM(html(state), { runScripts: 'outside-only', url: 'http://localhost/nepse' });
  const saves = [];
  dom.window.fetch = (url, opts) => { saves.push({ url, body: JSON.parse(opts.body) }); return Promise.resolve({ ok: true }); };
  if (legacy) dom.window.localStorage.setItem('nepse-layout-order', legacy);
  dom.window.eval(script);
  return { dom, doc: dom.window.document, saves };
};
const order = doc => [...doc.querySelectorAll('.np-container > [data-block]')].map(b => b.id);
const key = (doc, target, name, extra = {}) =>
  target.dispatchEvent(new doc.defaultView.KeyboardEvent('keydown', { key: name, bubbles: true, ...extra }));
const rows = doc => [...doc.querySelectorAll('.lay-list li')].map(r => r.dataset.id);
const defaults = ['market-block', 'eod-block', 'alerts-block', 'daily-brief'];

// Reorder panel: small rows, keyboard moves, Done applies and saves.
let { doc, saves } = load();
assert.deepEqual(order(doc), defaults);
doc.querySelector('[data-layout-open]').click();
assert.deepEqual(rows(doc), defaults);
assert.deepEqual([...doc.querySelectorAll('.lay-name')].map(n => n.textContent),
  ['📊 Market', 'EOD', '🔔 Alerts (shown when needed)', 'Brief']);
let first = doc.querySelector('.lay-list li');
assert.equal(doc.activeElement, first, 'the first row takes focus');
key(doc, first, 'ArrowDown');
const eodRow = doc.activeElement;
assert.equal(eodRow.dataset.id, 'eod-block', 'arrows move focus when nothing is lifted');
key(doc, eodRow, ' ');
key(doc, eodRow, 'End');
key(doc, eodRow, ' ');
assert.deepEqual(rows(doc), ['market-block', 'alerts-block', 'daily-brief', 'eod-block']);
key(doc, doc.querySelector('[data-id="daily-brief"]'), 'ArrowUp', { altKey: true });
assert.deepEqual(rows(doc), ['market-block', 'daily-brief', 'alerts-block', 'eod-block']);
doc.querySelector('[data-id="market-block"] [data-move="1"]').click();
assert.deepEqual(rows(doc), ['daily-brief', 'market-block', 'alerts-block', 'eod-block']);
assert.deepEqual(order(doc), defaults, 'nothing moves on the page before Done');
doc.querySelector('[data-act="done"]').click();
assert.equal(doc.querySelector('.lay-overlay'), null);
assert.deepEqual(order(doc), ['daily-brief', 'market-block', 'alerts-block', 'eod-block']);
assert.ok(doc.querySelector('.np-container').classList.contains('lay-custom'));
assert.equal(saves.at(-1).url, '/api/layout/nepse');
assert.deepEqual(saves.at(-1).body.order, ['daily-brief', 'market-block', 'alerts-block', 'eod-block']);

// Cancel and Escape leave the page alone; Reset + Done goes back to the default.
doc.querySelector('[data-layout-open]').click();
doc.querySelector('[data-id="eod-block"] [data-move="-1"]').click();
key(doc, doc, 'Escape');
assert.equal(doc.querySelector('.lay-overlay'), null);
assert.deepEqual(order(doc), ['daily-brief', 'market-block', 'alerts-block', 'eod-block']);
doc.querySelector('[data-layout-open]').click();
doc.querySelector('[data-act="reset"]').click();
doc.querySelector('[data-act="done"]').click();
assert.deepEqual(order(doc), defaults);
assert.equal(doc.querySelector('.np-container').children[1].className, 'np-section-label');
assert.equal(saves.at(-1).body.order, null);

// Collapsing a section is saved, including one whose heading is re-rendered.
const eodToggle = doc.querySelector('#eod-block > h2 > .lay-toggle');
eodToggle.click();
assert.ok(doc.querySelector('#eod-block').classList.contains('lay-collapsed'));
assert.equal(eodToggle.getAttribute('aria-expanded'), 'false');
assert.deepEqual(saves.at(-1).body.collapsed, { 'eod-block': true });
assert.ok(doc.querySelector('#market-block > .lay-toggle.lay-corner'), 'market toggle sits outside the swapped heading');
assert.equal(doc.querySelector('#daily-brief .lay-toggle'), null, 'details use their own summary');

// Saved state from the server is applied on load.
({ doc, saves } = load({ order: ['eod-block', 'gone', 'market-block'], collapsed: { 'eod-block': true, 'daily-brief': false, inner: true } }));
assert.deepEqual(order(doc), ['eod-block', 'market-block', 'alerts-block', 'daily-brief'], 'a block missing from the order keeps its place');
assert.ok(doc.querySelector('#eod-block').classList.contains('lay-collapsed'));
assert.equal(doc.querySelector('#daily-brief').open, true);
assert.equal(doc.querySelector('#inner').open, false, 'nested details are remembered too');
assert.equal(saves.length, 0);

// The order this page kept in localStorage moves to the account once.
({ doc, saves } = load({}, JSON.stringify(['daily-brief', 'market-block'])));
assert.deepEqual(order(doc), ['daily-brief', 'eod-block', 'alerts-block', 'market-block']);
assert.deepEqual(saves[0].body.order, order(doc));
assert.equal(doc.defaultView.localStorage.getItem('nepse-layout-order'), null);

({ doc } = load('broken'));
assert.deepEqual(order(doc), defaults);

(async () => {
  // Opening and closing <details> is saved; the load-time toggle of an open one is not.
  ({ doc, saves } = load());
  const win = doc.defaultView;
  await new Promise(r => win.setTimeout(r, 0));
  assert.equal(saves.length, 0);
  doc.querySelector('#daily-brief').open = true;
  await new Promise(r => win.setTimeout(r, 0));
  assert.deepEqual(saves.at(-1)?.body.collapsed, { 'daily-brief': false });
  console.log('Page layout ordering and collapsing passed');
})().catch(e => { console.error(e); process.exit(1); });
