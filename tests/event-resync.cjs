const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const source = fs.readFileSync(path.join(__dirname, '../static/app.js'), 'utf8');
const start = source.indexOf('function initializeLiveEvents()');
const end = source.indexOf('function showAlertToast(', start);
assert.ok(start >= 0 && end > start);

const calls = [];
let eventRequests = 0;
let refreshes = 0;
let notificationsFail = true;
const document = {
    visibilityState: 'visible',
    addEventListener() {},
    dispatchEvent(event) { calls.push('event:' + event.type); },
};
const window = {
    location: { reload() { calls.push('reload'); } },
    async refreshDashboardNotifications() {
        calls.push('/api/notifications');
        if (notificationsFail) { notificationsFail = false; return false; }
        refreshes++;
        return true;
    },
};
const handled = [];
async function fetch(url) {
    eventRequests++;
    calls.push(url);
    // 1: first poll, resync with the current cursor. 2: a real event. 3: a gap (queue
    // overflow or restart) with a new cursor. 4+: quiet polls until the test stops.
    const data = eventRequests === 1 ? { cursor: 5, events: [], resync: true }
        : eventRequests === 2 ? { cursor: 6, events: [{ type: 'price_updated' }], resync: false }
        : eventRequests === 3 ? { cursor: 300, events: [], resync: true }
        : { cursor: 300 + eventRequests, events: [], resync: false };
    if (eventRequests >= 5) document.visibilityState = 'hidden';
    return { ok: true, status: 200, json: async () => data };
}
class Event { constructor(type) { this.type = type; } }
const context = { document, window, fetch, setTimeout, Event, handlePluginEvent(message) { handled.push(message.type); } };
vm.runInNewContext(source.slice(start, end), context);
context.initializeLiveEvents();

(async () => {
    for (let i = 0; i < 100 && document.visibilityState === 'visible'; i++) await new Promise(resolve => setTimeout(resolve, 10));
    assert.equal(document.visibilityState, 'hidden', 'polling should continue until the tab hides');
    assert.ok(!calls.includes('reload'), 'a resync must never reload the page');
    assert.deepEqual(handled, ['price_updated'], 'events after a resync are still delivered');
    assert.equal(refreshes, 2, 'the failed first refresh is retried before the next poll, and the gap refreshes again');
    assert.deepEqual(calls, [
        '/api/events', '/api/notifications',
        '/api/notifications', '/api/events?after=5',
        '/api/events?after=6', '/api/notifications', 'event:live-events-resync',
        '/api/events?after=300', '/api/events?after=304',
    ]);
    console.log('Event resync reloads notifications and asks the page to refetch, without a page reload.');
})().catch(error => { console.error(error); process.exitCode = 1; });
