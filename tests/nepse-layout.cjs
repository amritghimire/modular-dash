const assert = require('node:assert/strict');
const fs = require('node:fs');
const { JSDOM } = require('jsdom');
const script = fs.readFileSync('static/nepse-layout.js', 'utf8');
const html = `<div class="np-container"><p class="np-intro"><button id="np-layout-reset" hidden>Reset</button></p><div class="np-section-label">Today</div><div id="market-block">M</div><section id="eod-block"><h2>EOD</h2></section><details id="daily-brief"><summary>Brief</summary></details></div>`;
const order = dom => [...dom.window.document.querySelectorAll('.np-container > [data-block]')].map(b => b.id);
const load = stored => {
  const dom = new JSDOM(html, { runScripts: 'dangerously', url: 'http://localhost/nepse' });
  if (stored) dom.window.localStorage.setItem('nepse-layout-order', stored);
  dom.window.eval(script);
  dom.window.document.dispatchEvent(new dom.window.Event('DOMContentLoaded'));
  return dom;
};
const key = (dom, id, name) => dom.window.document.querySelector(`#${id} .np-drag-handle`)
  .dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: name, bubbles: true }));

let dom = load();
const doc = dom.window.document;
assert.deepEqual(order(dom), ['market-block', 'eod-block', 'daily-brief']);
assert.equal(doc.querySelectorAll('.np-drag-handle').length, 3);
assert.ok(doc.querySelector('#daily-brief > summary > .np-drag-handle'), 'details handle sits in the summary');
assert.equal(doc.querySelector('#np-layout-reset').hidden, true);

key(dom, 'daily-brief', 'ArrowUp');
assert.deepEqual(order(dom), ['market-block', 'daily-brief', 'eod-block']);
assert.ok(doc.querySelector('.np-container').classList.contains('np-custom-order'));
assert.equal(doc.querySelector('#np-layout-reset').hidden, false);
assert.deepEqual(JSON.parse(dom.window.localStorage.getItem('nepse-layout-order')), ['market-block', 'daily-brief', 'eod-block']);

doc.querySelector('#np-layout-reset').click();
assert.deepEqual(order(dom), ['market-block', 'eod-block', 'daily-brief']);
assert.equal(doc.querySelector('.np-container').children[1].className, 'np-section-label');
assert.equal(dom.window.localStorage.getItem('nepse-layout-order'), null);

dom = load(JSON.stringify(['daily-brief', 'gone-block', 'market-block']));
assert.deepEqual(order(dom), ['daily-brief', 'eod-block', 'market-block'], 'saved order applies; a block missing from it keeps its place');

dom = load('not json');
assert.deepEqual(order(dom), ['market-block', 'eod-block', 'daily-brief']);
console.log('NEPSE layout reordering passed');
