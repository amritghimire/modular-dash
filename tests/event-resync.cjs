const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const source = fs.readFileSync(path.join(__dirname, '../static/app.js'), 'utf8');
const start = source.indexOf('function initializeLiveEvents()');
const end = source.indexOf('function showAlertToast(', start);
assert.ok(start >= 0 && end > start);

const calls = [];
let visible = true;
let eventRequests = 0;
let refreshes = 0;
const document = {
    get visibilityState() { return visible ? 'visible' : 'hidden'; },
    addEventListener() {},
};
const window = {
    location: { reload() { calls.push('reload'); visible = false; } },
    async refreshDashboardNotifications() {
        const response = await fetch('/api/notifications');
        const data = await response.json();
        assert.ok(data.items.some(item => item.kind === 'price_alert'));
        refreshes++;
        return response.ok;
    },
};
async function fetch(url) {
    if (url.startsWith('/api/events')) {
        eventRequests++;
        calls.push(url);
        const data = eventRequests === 1
            ? { cursor: 5, events: [], resync: true }
            : { cursor: 300, events: [], resync: true };
        return { ok: true, status: 200, json: async () => data };
    }
    assert.equal(url, '/api/notifications');
    calls.push(url);
    return { ok: true, json: async () => ({ items: [{ kind: 'price_alert' }] }) };
}
const context = { document, window, fetch, setTimeout, handlePluginEvent() { throw Error('stale event rendered'); } };
vm.runInNewContext(source.slice(start, end), context);
context.initializeLiveEvents();

(async () => {
    for (let i = 0; i < 50 && visible; i++) await new Promise(resolve => setTimeout(resolve, 10));
    assert.equal(visible, false, 'expired cursor should reload current page state');
    assert.equal(refreshes, 2, 'lost initial alert and later gap both reload durable notifications');
    assert.deepEqual(calls, [
        '/api/events', '/api/notifications',
        '/api/events?after=5', '/api/notifications', 'reload',
    ]);
    console.log('Event resync reloads notifications and current page state.');
})().catch(error => { console.error(error); process.exitCode = 1; });
