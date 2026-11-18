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

// The page opens on Timeline for a new browser; these checks start from Sections.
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

// Without ?tab= the page opens on the unread backlog by section, ranked, or on Top when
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
        if (url.pathname === '/api/news/topics' || url.pathname === '/api/news') {
            if (url.searchParams.get('limit') === '1') order.push('counts');
            else { deskRequests.push(url.searchParams.get('desk')); statuses.push(url.searchParams.get('status')); }
            const none = marketEmpty && url.searchParams.get('desk') === 'business';
            return send({ ...payload(unread && !none ? topics : []), counts: { ...counts, unread: none ? 0 : unread }, items: [] });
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
    await page.locator('#section-sports .g-story').waitFor();
    assert.equal(await page.locator('[data-view="topics"]:checked').count(), 1);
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
    await page.locator('#section-sports .g-story').waitFor();
    assert.equal(deskRequests.at(-1), 'business', 'the desk is kept on the opening view');
    marketEmpty = true;
    statuses.length = 0;
    await page.reload();
    await page.getByText('No unread stories').waitFor();
    assert.deepEqual([...new Set(statuses)], ['unread'], 'a desk with nothing unread keeps Unread when other desks have some');
    assert.deepEqual(errors, []);
    await page.close();
}

(async () => {
    const browser = await chromium.launch({ headless: true, executablePath: process.env.NEWS_BROWSER_EXECUTABLE });
    try {
        if (process.argv.includes('--audio-fixture')) { await require('./news-offline-tts.cjs').run(browser); return; }
        const page = await newPage(browser);
        await startInSections(page);
        const errors = [];
        const writes = [];
        page.on('pageerror', error => errors.push(error.message));
        let delayedResponse;
        let holdSectionRequest = false;
        await page.route('**/api/**', async route => {
            const request = route.request();
            const url = new URL(request.url());
            const send = value => route.fulfill({ json: value });
            if (request.method() !== 'GET') {
                writes.push({ path: url.pathname, body: request.postDataJSON() });
                return send({ success: true });
            }
            if (url.pathname === '/api/news/topics') {
                return send(payload(url.searchParams.get('q') === 'no results' ? [] : topics));
            }
            if (url.pathname === '/api/news') {
                if (url.searchParams.has('section')) {
                    assert.equal(url.searchParams.get('section'), 'sports');
                    assert.equal(url.searchParams.get('offset'), '1');
                    assert.equal(url.searchParams.get('status'), 'unread');
                    const respond = () => send({ items: [extra, more], counts: { all: 3, unread: 3 }, has_more: false });
                    if (holdSectionRequest) { delayedResponse = respond; return; }
                    return respond();
                }
                return send({ ...payload([]), items: [politics, sports, older], has_more: false });
            }
            if (url.pathname === '/api/nepse/parliament-live') return route.fulfill({ body: '' });
            return send({});
        });

        await page.goto(origin + '/news?tab=all');
        await page.locator('#section-sports .g-story').waitFor();
        await filter(page, '[data-sort="latest"]');
        await page.locator('#section-sports .g-story').waitFor();
        assert.equal(await page.locator('.g-topic').count(), 2);
        assert.equal(await page.locator('#section-sports .g-topic-t').textContent(), 'Sports');
        await page.locator('[data-section-more="sports"]').click();
        await page.waitForFunction(() => document.querySelectorAll('#section-sports .g-story').length === 3);
        assert.equal(await page.locator('#section-sports .g-day').count(), 2);
        assert.equal(await page.locator('#section-sports [data-section-more]').count(), 0);
        // Done covers only the stories on screen, not the ones still behind "More in Politics".
        assert.equal(await page.locator('[data-done]').count(), 1);
        await page.locator('#section-sports [data-topic-ids]').click();
        await page.waitForFunction(() => document.querySelectorAll('#section-sports .g-story').length === 1);
        const marked = writes.find(write => write.path === '/api/news/read-topic');
        assert.deepEqual(marked.body.ids, [301, 302, 303]);

        // A section response arriving after a search must not replace the search result.
        holdSectionRequest = true;
        await page.locator('[data-section-more="sports"]').click();
        await page.locator('#news-search').fill('no results');
        await page.getByText('No news matching “no results”.', { exact: true }).waitFor();
        assert.ok(delayedResponse);
        await delayedResponse();
        await page.getByText('No news matching “no results”.', { exact: true }).waitFor();
        assert.equal(await page.locator('.g-topic').count(), 0);
        await page.locator('#news-search').fill('');
        await page.locator('#section-sports .g-story').waitFor();
        await filter(page, '[data-view="timeline"]');
        await page.locator('.g-daygroup').first().waitFor();
        assert.equal(await page.locator('.g-topic').count(), 0);
        assert.equal(await page.locator('.g-daygroup').count(), 2);
        assert.equal(await page.locator('.g-daygroup').first().locator('.g-day-section').count(), 2);
        assert.equal(await page.locator('.g-daygroup').first().locator('[data-url="https://example.com/303"]').count(), 0);
        await filter(page, '[data-sort="top"]');
        await page.waitForFunction(() => document.querySelector('[data-sort="top"]:checked') && document.querySelector('.g-story') && !document.querySelector('.g-day-section'));
        // Top keeps the day groups but ranks each day as one list, without section headings.
        assert.equal(await page.locator('.g-daygroup').count(), 2);
        assert.equal(await page.locator('.g-day-section').count(), 0);
        assert.equal(await page.locator('.g-story').first().getAttribute('data-url'), 'https://example.com/1');
        await page.reload();
        await page.locator('.g-story').first().waitFor();
        assert.equal(await page.locator('[data-sort="top"]:checked').count(), 1);
        await filter(page, '[data-view="topics"]');
        await page.locator('#section-sports .g-story').waitFor();
        await page.setViewportSize({ width: 390, height: 844 });
        // Sections are disclosures; a closed one opens from its heading.
        await page.locator('#section-sports').evaluate(d => { d.open = false; });
        await page.locator('#section-sports > summary').click();
        assert.equal(await page.locator('#section-sports').getAttribute('open'), '');
        assert.deepEqual(errors, []);
        await page.close();
        console.log('News page fixture checks passed: sections, pagination, read IDs, stale responses, search, timeline, mobile controls.');
        await openingChecks(browser, 303);
        await openingChecks(browser, 0);
        console.log('Opening checks passed: unread opens All by section ranked, none opens Top, desks narrow requests.');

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
        assert.ok(labels.includes('Sports'));
        assert.ok(labels.includes('Technology and AI'));
        assert.ok(labels.every(label => !label.startsWith('More ')));
        await live.locator('#section-technology').evaluate(d => { d.open = true; d.scrollIntoView(); });
        const before = await live.locator('#section-technology .g-story').count();
        await live.locator('[data-section-more="technology"]').click();
        await live.waitForFunction(n => document.querySelectorAll('#section-technology .g-story').length > n, before);
        if (process.env.NEWS_SCREENSHOT_PATH) await live.screenshot({ path: process.env.NEWS_SCREENSHOT_PATH, fullPage: true });
        assert.deepEqual(errors, []);
        console.log(`Live page checks passed: ${labels.length} sections; technology pagination loads more stories.`);
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
