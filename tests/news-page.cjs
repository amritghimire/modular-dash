// Run with Playwright available to Node and the local dashboard running.
const assert = require('node:assert/strict');
const { chromium } = require('playwright');

const origin = process.env.NEWS_TEST_URL || 'http://localhost:8087';
const story = (id, section, title, language = 'english') => ({
    id, section, title, language, url: `https://example.com/${id}`, source_key: 'setopati',
    source_name: 'Setopati', day: '2025-01-01', date: 'Jan 01, 12:00 NPT', is_read: false,
});
const politics = story(1, 'politics', 'Parliament debates legislation');
const sports = story(301, 'sports', 'नेपाल भलिबल लिग', 'nepali');
const extra = story(302, 'sports', 'Football tournament begins');
const more = story(303, 'sports', 'Cricket championship begins');
const older = story(304, 'politics', 'Older parliament report');
older.day = '2024-12-31';
const counts = { all: 303, unread: 303, new: 2 };
const topics = [
    { key: 'politics', label: 'Politics and government', count: 300, source_count: 1, has_more: true, items: [politics] },
    { key: 'sports', label: 'Sports', count: 3, source_count: 1, has_more: true, items: [sports] },
];
const payload = items => ({ success: true, counts, sources: [{ key: 'setopati', name: 'Setopati', count: 303 }],
    since: '2025-01-01T00:00:00Z', topics: items });

// NEWS_TEST_COOKIE ("md_session=<token>") signs the pages in, since /news needs an account.
async function newPage(browser, options = {}) {
    const context = await browser.newContext(options);
    const cookie = process.env.NEWS_TEST_COOKIE;
    if (cookie) {
        const [name, ...value] = cookie.split('=');
        await context.addCookies([{ name, value: value.join('='), url: origin }]);
    }
    return context.newPage();
}

// The page opens on main stories for a new browser; these checks start from Sections.
const SPORTS = '.g-topic[data-section-day="2025-01-01"][data-section-key="sports"]';
const startInSections = page => page.addInitScript(() => {
    if (!localStorage.getItem('mdNewsView')) localStorage.setItem('mdNewsView', 'topics');
});
// Sort, grouping and Unread live in the one Filters menu.
const filter = async (page, selector, checked = true) => {
    const menu = page.locator('[data-news-filters]');
    if (!await menu.evaluate(d => d.open)) await menu.locator('summary').click();
    await (checked ? page.locator(selector).check() : page.locator(selector).uncheck());
    await page.keyboard.press('Escape');
};

// Without ?tab= the page opens on the unread backlog, main stories first, ranked, or on Top when
// nothing is unread. Picking a desk narrows the All requests.
async function openingChecks(browser, unread) {
    const page = await newPage(browser);
    const errors = [], order = [], deskRequests = [], statuses = [];
    let marketEmpty = false;
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/api/**', async route => {
        const request = route.request();
        const url = new URL(request.url());
        const send = value => route.fulfill({ json: value });
        if (request.method() !== 'GET') { order.push(url.pathname); return send({ success: true }); }
        if (url.pathname === '/api/news/sources') {
            return send({ sources: [
                { key: 'merolagani', name: 'Merolagani', desk: 'business', opt_in: true, muted: true },
                { key: 'sharesansar', name: 'ShareSansar', desk: 'business', opt_in: true, muted: false },
                { key: 'setopati', name: 'Setopati', desk: 'nepal', opt_in: false, muted: false },
            ] });
        }
        if (url.pathname === '/api/news/threads') return send({ items: unread ? [politics] : [], total: 1, has_more: false });
        if (['/api/news/topics', '/api/news/days', '/api/news'].includes(url.pathname)) {
            if (url.searchParams.get('limit') === '0') order.push('counts');
            else { deskRequests.push(url.searchParams.get('desk')); statuses.push(url.searchParams.get('status')); }
            const none = marketEmpty && url.searchParams.get('desk') === 'business';
            const days = unread && !none ? [{ day: '2025-01-01', count: unread, unread, source_count: 1, has_more: true, items: [politics] }] : [];
            return send({ ...payload(unread && !none ? topics : []), counts: { ...counts, unread: none ? 0 : unread }, items: [], days });
        }
        if (url.pathname === '/api/nepse/parliament-live') return route.fulfill({ body: '' });
        return send({});
    });
    await page.goto(origin + '/news');
    if (!unread) {
        await page.locator('#tab-top[aria-selected="true"]').waitFor();
        assert.ok(await page.locator('[data-news-desks]').isHidden());
        assert.deepEqual(errors, []);
        await page.close();
        return;
    }
    await page.locator('#tab-all[aria-selected="true"]').waitFor();
    await page.locator(SPORTS).waitFor();
    assert.equal(await page.locator('[data-view="stories"]:checked').count(), 1);
    assert.equal(await page.locator('[data-sort="top"]:checked').count(), 1);
    assert.ok(await page.locator('#news-unread').isChecked());
    assert.equal(await page.evaluate(() => localStorage.getItem('mdNewsView')), null, 'the opening view is not saved');
    assert.ok(order.indexOf('counts') >= 0 && order.indexOf('counts') < order.indexOf('/api/news/seen'), 'seen moves after counting');
    assert.equal(deskRequests.at(-1), null);
    await page.locator('[data-desk="business"]').click();
    await page.waitForFunction(() => document.querySelector('[data-desk="business"]').getAttribute('aria-pressed') === 'true');
    await page.getByText('More market sources are available: Merolagani.').waitFor();
    assert.equal(deskRequests.at(-1), 'business');
    assert.equal(await page.locator('[data-desk-note] a').getAttribute('href'), '/settings#news-sources');
    await page.reload();
    await page.locator('[data-desk="business"][aria-pressed="true"]').waitFor();
    await page.locator(SPORTS).waitFor();
    assert.equal(deskRequests.at(-1), 'business', 'the desk is kept on the opening view');
    marketEmpty = true;
    statuses.length = 0;
    await page.reload();
    await page.getByText('No unread stories').waitFor();
    assert.deepEqual([...new Set(statuses)], ['unread'], 'a desk with nothing unread keeps Unread when other desks have some');
    assert.deepEqual(errors, []);
    await page.close();
}

// Main stories come first, one row per thread; single-outlet reports sit in closed sections below.
async function storyChecks(browser) {
    const page = await newPage(browser, { serviceWorkers: 'block' });
    const errors = [], writes = [];
    page.on('pageerror', error => errors.push(error.message));
    const report = (id, hour, extra) => ({ ...story(id, 'politics', 'Madhesh government ' + id), thread_id: 10, thread_total: 3, published_at: `2025-01-01T${hour}:00:00+05:45`, ...extra });
    const reports = [report(12, '12'), report(11, '11'), report(10, '10', { is_read: true })];
    let mainRequests = 0;
    await page.route('**/api/**', async route => {
        const request = route.request(), url = new URL(request.url()), params = url.searchParams;
        const send = value => route.fulfill({ json: value });
        if (request.method() !== 'GET') { writes.push({ path: url.pathname, params, body: request.postDataJSON() }); return send({ success: true, updated: 3 }); }
        if (url.pathname === '/api/news/days') return send({ ...payload([]), days: [{ day: '2025-01-01', count: 6, unread: 6, source_count: 1, has_more: true, items: [politics] }] });
        if (url.pathname === '/api/news/threads') {
            mainRequests++;
            assert.equal(params.get('day'), '2025-01-01');
            assert.equal(params.get('coverage'), params.get('q') ? null : 'main', 'a search looks through every story');
            return send(params.get('offset') === '0' ? { items: reports.slice(0, 2), total: 21, has_more: true } : { items: [extra], total: 21, has_more: false });
        }
        if (url.pathname === '/api/news/topics') { assert.equal(params.get('coverage'), 'rest'); return send(payload([topics[1]])); }
        if (params.has('thread')) { assert.equal(params.get('status'), 'all'); return send({ items: reports }); }
        if (url.pathname === '/api/nepse/parliament-live') return route.fulfill({ body: '' });
        return send({});
    });
    await page.goto(origin + '/news?tab=all');
    const day = page.locator('#day-2025-01-01'), thread = day.locator('.g-thread');
    await thread.waitFor();
    assert.equal(await day.locator(':scope > .g-stories-list > .g-story').count(), 1, 'one row for the thread');
    assert.equal(await page.locator(SPORTS).getAttribute('open'), null, 'smaller reports start closed');
    assert.match(await page.locator('[data-day-toggle]').innerText(), /21 main stories · 3 smaller reports/);
    assert.deepEqual(await page.evaluate(() => window.ngStoryList.map(n => n.id)), [12], 'Next story skips folded reports');
    // Opening the thread brings in the report that was already read.
    await thread.locator('> summary').click();
    await page.waitForFunction(() => document.querySelectorAll('.g-thread .g-story').length === 2);
    // Reading the middle report reads the ones before it, not the newest.
    await page.evaluate(() => { window.openNewsReader = () => {}; });
    await day.locator('[data-open-story="11"]').click();
    assert.ok(await day.locator('[data-id="11"].read').count() && !await day.locator('[data-id="12"].read').count());
    await day.locator('[data-open-story="12"]').click();
    assert.equal(await day.locator('[data-id="12"].read').count(), 1);
    await page.locator('[data-main-more]').click();
    await day.locator('[data-id="302"]').waitFor();
    assert.equal(mainRequests, 2);
    // One story can be marked read from its menu without opening it.
    await day.locator('[data-id="302"] .g-more > summary').click();
    await day.locator('[data-id="302"] [data-mark-read]').click();
    assert.equal(await day.locator('[data-id="302"].read').count(), 1);
    await page.locator('[data-smaller-read]').click();
    await page.locator(SPORTS).waitFor({ state: 'detached' });
    const cleared = writes.find(write => write.path === '/api/news/read-day');
    assert.equal(cleared.params.get('coverage'), 'rest', 'main stories stay unread');
    assert.ok(await page.locator('[data-main-read]').isVisible());
    await page.locator('[data-done]').click();
    await page.waitForFunction(() => document.querySelector('.g-thread'));
    assert.equal(writes.find(write => write.path === '/api/news/read-topic').body.thread, true);
    await page.locator('[data-main-read]').click();
    await page.getByText('No main stories here.').waitFor();
    assert.equal(writes.filter(write => write.path === '/api/news/read-day').at(-1).params.get('coverage'), 'main', 'smaller reports stay unread');
    await page.locator('#news-search').fill('budget');
    await page.waitForFunction(() => document.querySelector('.g-stories-list') && !document.querySelector('.g-smaller'));
    assert.deepEqual(errors, []);
    await page.close();
}

(async () => {
    const browser = await chromium.launch({ headless: true, executablePath: process.env.NEWS_BROWSER_EXECUTABLE });
    try {
        if (process.argv.includes('--audio-fixture')) { await require('./news-offline-tts.cjs').run(browser); return; }
        const page = await newPage(browser, { serviceWorkers: 'block' });
        await startInSections(page);
        const errors = [];
        const writes = [];
        const scriptPart = { day: '2025-01-01', state: 'writing', text: 'Here is the news.', covered: 1, total: 2, missed: [], error: null };
        page.on('pageerror', error => errors.push(error.message));
        let delayedResponse;
        let holdSectionRequest = false;
        await page.route('**/api/**', async route => {
            const request = route.request();
            const url = new URL(request.url());
            const send = value => route.fulfill({ json: value });
            if (request.method() !== 'GET') {
                writes.push({ path: url.pathname, params: url.searchParams });
                if (url.pathname === '/api/news/day-script') return send(scriptPart);
                return send({ success: true, updated: 3 });
            }
            if (url.pathname === '/api/me') return send({ is_admin: true });
            if (url.pathname === '/api/news/day-script') return send({ ...scriptPart, state: 'done', covered: 2, text: 'Here is the news.\n\n<b>Parliament</b> met.' });
            if (url.pathname === '/api/news/days') {
                if (url.searchParams.get('q') === 'no results') return send({ ...payload([]), days: [] });
                return send({ ...payload([]), days: [
                    { day: '2025-01-01', count: 303, unread: 303, source_count: 1, has_more: true, items: [politics] },
                    { day: '2024-12-31', count: 1, unread: 1, source_count: 1, has_more: false, items: [older] },
                ] });
            }
            if (url.pathname === '/api/news/topics') {
                assert.ok(url.searchParams.get('day'), 'sections load for one day');
                return send(payload(url.searchParams.get('day') === '2025-01-01' ? topics : [{ ...topics[0], count: 1, has_more: false, items: [older] }]));
            }
            if (url.pathname === '/api/news' && url.searchParams.has('section')) {
                assert.equal(url.searchParams.get('section'), 'sports');
                assert.equal(url.searchParams.get('day'), '2025-01-01');
                assert.equal(url.searchParams.get('offset'), '1');
                assert.equal(url.searchParams.get('status'), 'unread');
                const respond = () => send({ items: [extra, more], has_more: false });
                if (holdSectionRequest) { delayedResponse = respond; return; }
                return respond();
            }
            if (url.pathname === '/api/news' && url.searchParams.has('day')) {
                assert.equal(url.searchParams.get('offset'), '1');
                return send({ items: [sports, extra], has_more: false });
            }
            if (url.pathname === '/api/nepse/parliament-live') return route.fulfill({ body: '' });
            return send({});
        });

        await page.route('**/static/tts/player.js*', route => route.fulfill({ contentType: 'application/javascript', body: `
            export class NewsPlayer {
                constructor(context, notify) { this.notify = notify; }
                emit(state) { this.state = state; this.notify({ target: this.target, state, message: '' }); }
                stop() { this.emit('idle'); }
                dispose() {}
                progress() { return null; }
                toggle(target, text, options = {}) {
                    if (target === this.target && !options.background) return this.emit(this.state === 'playing' ? 'paused' : 'playing');
                    this.target = target;
                    window.spoken = text.map(entry => entry.text);
                    this.emit('playing');
                }
            }` }));

        // By section: days on the outside, each day's sections inside.
        await page.goto(origin + '/news?tab=all');
        await page.locator(SPORTS + ' .g-story').waitFor();
        await filter(page, '[data-sort="latest"]');
        await page.locator(SPORTS + ' .g-story').waitFor();
        assert.equal(await page.locator('#day-2025-01-01 .g-topic').count(), 2);
        assert.equal(await page.locator(SPORTS + ' .g-topic-t').textContent(), 'Sports');
        assert.ok(await page.locator('#day-2024-12-31').isHidden(), 'older days start closed');
        await page.locator(SPORTS + ' [data-section-more]').click();
        await page.waitForFunction(s => document.querySelectorAll(s + ' .g-story').length === 3, SPORTS);
        assert.equal(await page.locator(SPORTS + ' .g-day').count(), 2, 'Nepali and English split under Latest');
        assert.equal(await page.locator(SPORTS + ' [data-section-more]').count(), 0);
        // Done covers only the stories on screen, not the ones still behind "More in Politics".
        assert.equal(await page.locator('[data-done]').count(), 1);
        await page.locator(SPORTS + ' [data-section-read]').click();
        await page.waitForFunction(s => !document.querySelector(s), SPORTS);
        const marked = writes.find(write => write.path === '/api/news/read-day');
        assert.equal(marked.params.get('section'), 'sports');
        assert.equal(marked.params.get('day'), '2025-01-01');

        // An older day loads its sections when opened.
        await page.locator('[data-day-toggle="2024-12-31"]').click();
        await page.locator('#day-2024-12-31 .g-topic').waitFor();

        // A section response arriving after a search must not replace the search result.
        await page.reload();
        await filter(page, '[data-sort="latest"]');
        await page.locator(SPORTS + ' .g-story').waitFor();
        holdSectionRequest = true;
        await page.locator(SPORTS + ' [data-section-more]').click();
        await page.locator('#news-search').fill('no results');
        await page.getByText('No news matching “no results”.', { exact: true }).waitFor();
        assert.ok(delayedResponse);
        await delayedResponse();
        await page.getByText('No news matching “no results”.', { exact: true }).waitFor();
        assert.equal(await page.locator('.g-topic').count(), 0);
        holdSectionRequest = false;
        await page.locator('#news-search').fill('');
        await page.locator(SPORTS + ' .g-story').waitFor();

        // One list: each day is a single list.
        await filter(page, '[data-view="timeline"]');
        await page.waitForFunction(() => !document.querySelector('.g-topic') && document.querySelector('#day-2025-01-01 .g-story'));
        assert.equal(await page.locator('.g-dayblock').count(), 2);
        assert.equal(await page.locator('[data-day-toggle="2025-01-01"]').getAttribute('aria-expanded'), 'true');
        await page.locator('[data-day-more="2025-01-01"]').click();
        await page.waitForFunction(() => document.querySelectorAll('#day-2025-01-01 .g-story').length === 3);
        // The day's summary covers the list on screen and arrives in parts.
        await page.locator('[data-day-script="2025-01-01"]').click();
        await page.getByText('1 of 2 stories covered').waitFor();
        await page.getByText('AI summary of 2 of 2 stories.').waitFor();
        assert.equal(await page.locator('[data-day="2025-01-01"] [data-day-script-out] .g-prose').innerText(), 'Here is the news.\n\n<b>Parliament</b> met.');
        // Listen reads the summary by paragraph; a stub stands in for the voice models.
        const listen = page.locator('[data-day-listen="2025-01-01"]');
        const listenSays = label => page.locator('[data-day-listen]', { hasText: label }).waitFor();
        await page.evaluate(() => localStorage.setItem('ngListenQueue', 'kept'));
        await listen.click();
        await listenSays('Pause');
        assert.deepEqual(await page.evaluate(() => window.spoken), ['Here is the news.', '<b>Parliament</b> met.']);
        assert.ok(await page.locator('[data-g-player]').isVisible(), 'the mini-player controls the summary');
        await listen.click();
        await listenSays('Resume');
        await listen.click();
        await listenSays('Pause');
        await page.locator('[data-g-player-close]').click();
        await listenSays('Listen');
        assert.equal(await page.evaluate(() => localStorage.getItem('ngListenQueue')), 'kept', 'closing it keeps the place in the story queue');
        await page.evaluate(() => localStorage.removeItem('ngListenQueue'));
        // The text folds away, stays folded when the day is drawn again, and Listen stays in reach.
        const summaryText = page.locator('[data-day="2025-01-01"] [data-day-script-text] .g-prose');
        await page.locator('[data-day-script-text] > summary').click();
        await summaryText.waitFor({ state: 'hidden' });
        assert.ok(await listen.isVisible());
        const scripted = writes.find(write => write.path === '/api/news/day-script');
        assert.equal(scripted.params.get('day'), '2025-01-01');
        assert.equal(scripted.params.get('status'), 'unread');
        await page.locator('.g-dayhead [data-day-read="2025-01-01"]').click();
        await page.locator('[data-day="2025-01-01"].done').waitFor();
        assert.equal(await page.locator('[data-day="2025-01-01"] [data-day-script-text]').getAttribute('open'), null, 'the summary stays folded when the day is drawn again');
        assert.equal(await page.evaluate(() => document.activeElement.dataset.dayRead), '2024-12-31', 'focus moves to the next day');
        await filter(page, '[data-view="topics"]');
        await page.locator(SPORTS).waitFor();
        await page.setViewportSize({ width: 390, height: 844 });
        // Sections are disclosures; a closed one opens from its heading.
        await page.locator(SPORTS).evaluate(d => { d.open = false; });
        await page.locator(SPORTS + ' > summary').click();
        assert.equal(await page.locator(SPORTS).getAttribute('open'), '');
        assert.deepEqual(errors, []);
        await page.close();
        console.log('News page fixture checks passed: days with sections, section and day pagination, mark section and day read, stale responses, search, one list, mobile controls.');
        await storyChecks(browser);
        console.log('Story checks passed: one row per thread, whole story on demand, smaller reports apart, search across all.');
        await openingChecks(browser, 303);
        await openingChecks(browser, 0);
        console.log('Opening checks passed: unread opens All by day and section, ranked; none opens Top; desks narrow requests.');

        const live = await newPage(browser, { viewport: { width: 1280, height: 900 } });
        live.on('pageerror', error => errors.push(error.message));
        await startInSections(live);
        // Opening the page normally advances last-seen. Keep live read state unchanged.
        await live.route('**/api/**', route => route.request().method() === 'GET'
            ? route.continue() : route.fulfill({ json: { success: true } }));
        await live.goto(origin + '/news?tab=all');
        await live.locator('.g-listhead').waitFor();
        await Promise.all([
            live.waitForResponse(response => response.url().includes('/api/news/topics?status=all')),
            filter(live, '#news-unread', false),
        ]);
        await live.locator('.g-topic').first().waitFor();
        const labels = await live.locator('.g-topic-t').allTextContents();
        assert.ok(labels.length > 0);
        assert.ok(labels.every(label => !label.startsWith('More ')));
        const section = live.locator('.g-topic:has([data-section-more])').first();
        await section.evaluate(d => { d.open = true; d.scrollIntoView(); });
        const before = await section.locator('.g-story').count();
        await section.locator('[data-section-more]').click();
        await live.waitForFunction(([day, key, n]) => document.querySelectorAll('.g-topic[data-section-day="' + day + '"][data-section-key="' + key + '"] .g-story').length > n,
            [await section.getAttribute('data-section-day'), await section.getAttribute('data-section-key'), before]);
        if (process.env.NEWS_SCREENSHOT_PATH) await live.screenshot({ path: process.env.NEWS_SCREENSHOT_PATH, fullPage: true });
        assert.deepEqual(errors, []);
        console.log(`Live page checks passed: ${labels.length} sections in the newest day; a section loads more stories.`);
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
