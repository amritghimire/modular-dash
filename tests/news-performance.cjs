// Run with Playwright available to Node and the local dashboard running (NEWS_TEST_URL,
// NEWS_TEST_COOKIE="md_session=<token>"). News APIs are mocked; the page is the real one.
const assert = require('node:assert/strict');
const { chromium } = require('playwright');

const origin = process.env.NEWS_TEST_URL || 'http://localhost:8087';
const item = {id: 1, title: 'Read recent story', url: 'https://example.com/1', source_key: 'setopati',
    source_name: 'Setopati', section: 'politics', section_label: 'Politics', day: '2026-09-26', date: 'Today', is_read: true};
(async () => {
    const browser = await chromium.launch({headless: true, executablePath: process.env.NEWS_BROWSER_EXECUTABLE});
    try {
        const context = await browser.newContext();
        const cookie = process.env.NEWS_TEST_COOKIE;
        if (cookie) {
            const [name, ...value] = cookie.split('=');
            await context.addCookies([{name, value: value.join('='), url: origin}]);
        }
        const page = await context.newPage();
        await page.addInitScript(() => { localStorage.setItem('mdNewsView', 'timeline'); localStorage.setItem('mdNewsSort', 'latest'); });
        const errors = [], requests = [];
        page.on('pageerror', e => errors.push(e.message));
        await page.route('**/api/**', async route => {
            const url = new URL(route.request().url());
            if (route.request().method() !== 'GET') return route.fulfill({json: {success: true}});
            if (url.pathname === '/api/news/briefing') { requests.push('briefing'); return route.fulfill({json: {items: [item]}}); }
            if (url.pathname === '/api/news/days') {
                requests.push(url.search);
                assert.equal(url.searchParams.get('sort'), 'latest');
                await new Promise(r => setTimeout(r, 80));
                return route.fulfill({json: {days: [{day: item.day, count: 2, unread: 1, source_count: 1, has_more: true, items: [item]}],
                    counts: {all: 2, unread: 1, new: 0}, sources: [], since: '2026-09-26T00:00:00Z'}});
            }
            if (url.pathname === '/api/news') {
                const overview = url.searchParams.get('limit') === '1';
                if (!overview) requests.push(url.search);
                assert.ok(overview || url.searchParams.get('sort') === 'latest');
                assert.ok(['30d', 'all'].includes(url.searchParams.get('window')));
                await new Promise(r => setTimeout(r, 80));
                const more = url.searchParams.get('offset') !== '0' && !overview;
                return route.fulfill({json: {items: [{...item, id: more ? 2 : 1}], has_more: !more,
                    counts: {all: 2, unread: 1, new: 0}, sources: [], since: '2026-09-26T00:00:00Z'}});
            }
            return route.fulfill({json: {}});
        });
        const idle = () => page.waitForFunction(() => !document.querySelector('#news-panel').hasAttribute('aria-busy'));
        await page.goto(origin + '/news?tab=all');
        await page.locator('#news-panel .g-story').waitFor();
        const listRequests = () => requests.filter(r => r !== 'briefing').length;
        assert.equal(listRequests(), 1);
        const filters = async () => { if (!await page.locator('[data-news-filters]').evaluate(d => d.open)) await page.locator('[data-news-filters] summary').click(); };
        await filters();
        await page.locator('#news-unread').uncheck();
        await idle();
        assert.equal(listRequests(), 2);
        await page.locator('#news-unread').check();
        await idle();
        assert.equal(listRequests(), 2, 'recent filter response should be reused');
        await page.evaluate(() => { const now = Date.now; Date.now = () => now() + 16000; });
        await page.locator('#news-unread').uncheck();
        await idle();
        assert.equal(listRequests(), 3, 'expired filters must fetch fresh data');
        await page.evaluate(() => document.dispatchEvent(new Event('news-state-changed')));
        await page.locator('#news-unread').check();
        await page.locator('#news-unread').uncheck();
        await idle();
        assert.equal(listRequests(), 5, 'reading must invalidate cached filters');
        await page.keyboard.press('Escape');
        await page.locator('[data-day-more]').click();
        await page.waitForFunction(() => document.querySelectorAll('#news-panel .g-story').length === 2);
        assert.match(requests.at(-1), /metadata=false/);
        assert.ok(requests.filter(r => r === 'briefing').length <= 1, 'filters must not reload briefing');
        await filters();
        await page.locator('#news-window').selectOption('all');
        await idle();
        assert.match(requests.at(-1), /window=all/);
        const before = requests.length;
        await page.locator('#news-window').selectOption('30d');
        await idle();
        assert.equal(requests.length, before, 'the recent 30-day list is reused');
        await page.locator('#news-panel .g-dayblock').first().waitFor();
        assert.equal(await page.locator('[data-filter-count]').isHidden(), false, 'Unread off counts as a changed filter');
        assert.deepEqual(errors, []);
        console.log('News filter cache, invalidation, lightweight pagination and the Filters menu passed.');
    } finally { await browser.close(); }
})().catch(error => { console.error(error); process.exitCode = 1; });
