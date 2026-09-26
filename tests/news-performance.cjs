// Run with Playwright available to Node. Uses the actual page template and mocked APIs.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const source = fs.readFileSync(path.join(__dirname, '../modular-dash-core/src/handlers.rs'), 'utf8');
const html = source.split('pub async fn news_page_handler')[1].split('Html(r##"')[1].split('"##.replace')[0]
    .replace('/*MD_JS*/', source.split('pub(crate) const MD_JS: &str = r#"')[1].split('"#;')[0]);
const item = {id: 1, title: 'Read recent story', url: 'https://example.com/1', source_key: 'setopati',
    source_name: 'Setopati', section: 'politics', section_label: 'Politics', day: '2026-09-26', date: 'Today', is_read: true};
(async () => {
    const browser = await chromium.launch({headless: true, executablePath: process.env.NEWS_BROWSER_EXECUTABLE});
    try {
        const page = await browser.newPage();
        const errors = [], requests = [];
        page.on('pageerror', e => errors.push(e.message));
        await page.route('**/*', async route => {
            const url = new URL(route.request().url());
            if (url.pathname === '/news') return route.fulfill({contentType: 'text/html', body: html});
            if (url.pathname === '/api/news/briefing') { requests.push('briefing'); return route.fulfill({json: {items: [item]}}); }
            if (url.pathname === '/api/news') {
                requests.push(url.search);
                assert.equal(url.searchParams.get('sort'), 'latest');
                assert.ok(['30d', 'all'].includes(url.searchParams.get('window')));
                await new Promise(r => setTimeout(r, 80));
                const more = url.searchParams.get('offset') !== '0';
                return route.fulfill({json: {items: [{...item, id: more ? 2 : 1}], has_more: !more,
                    counts: {all: 2, unread: 1, new: 0}, sources: [], since: '2026-09-26T00:00:00Z'}});
            }
            return route.fulfill({json: {}});
        });
        await page.goto('http://news.test/news');
        await page.locator('#main .story').waitFor();
        assert.match(await page.locator('#intel-body').innerText(), /last 24 hours/);
        assert.match(await page.locator('#intel-body').innerText(), /Read recent story/);
        const listRequests = () => requests.filter(r => r !== 'briefing').length;
        assert.equal(listRequests(), 1);
        await page.locator('[data-f="all"]').click();
        await page.waitForFunction(() => !document.querySelector('#main').hasAttribute('aria-busy'));
        assert.equal(listRequests(), 2);
        await page.locator('[data-f="unread"]').click();
        await page.waitForFunction(() => !document.querySelector('#main').hasAttribute('aria-busy'));
        assert.equal(listRequests(), 2, 'recent filter response should be reused');
        await page.evaluate(() => { const now = Date.now; Date.now = () => now() + 16000; });
        await page.locator('[data-f="all"]').click();
        await page.waitForFunction(() => !document.querySelector('#main').hasAttribute('aria-busy'));
        assert.equal(listRequests(), 3, 'expired filters must fetch fresh data');
        await page.evaluate(() => document.dispatchEvent(new Event('news-state-changed')));
        await page.locator('[data-f="all"]').click();
        await page.waitForFunction(() => !document.querySelector('#main').hasAttribute('aria-busy'));
        assert.equal(listRequests(), 4, 'reading must invalidate cached filters');
        await page.locator('#loadmore').click();
        await page.waitForFunction(() => document.querySelectorAll('#main .story').length === 2);
        assert.match(requests.at(-1), /metadata=false/);
        assert.equal(requests.filter(r => r === 'briefing').length, 1, 'filters must not reload briefing');
        await page.locator('#news-window').selectOption('all');
        await page.waitForFunction(() => !document.querySelector('#main').hasAttribute('aria-busy'));
        assert.match(requests.at(-1), /window=all/);
        await page.locator('#news-window').selectOption('30d');
        await page.waitForFunction(() => !document.querySelector('#main').hasAttribute('aria-busy'));
        assert.match(requests.at(-1), /window=30d/);
        assert.deepEqual(errors, []);
        console.log('News briefing, filter cache, invalidation, and lightweight pagination passed.');
    } finally { await browser.close(); }
})().catch(error => { console.error(error); process.exitCode = 1; });
