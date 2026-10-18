// Run with Playwright available to Node; no running app or database is required.
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright');

(async () => {
    const browser = await chromium.launch({ headless: true, executablePath: process.env.NEWS_BROWSER_EXECUTABLE });
    try {
        const page = await browser.newPage();
        await page.addInitScript(() => {
            window.__readerSpoken = [];
            window.SpeechSynthesisUtterance = function(text) { this.text = text; };
            Object.defineProperty(window, 'speechSynthesis', {value: {
                getVoices: () => [{lang:'en-US'}], cancel() {}, pause() {}, resume() {},
                speak(u) { window.__readerSpoken.push(u); }
            }});
        });
        const requests = [];
        const errors = [];
        page.on('pageerror', error => errors.push(error.message));
        await page.route('http://reader.test/**', async route => {
            const url = new URL(route.request().url());
            if (url.pathname.endsWith('/content')) {
                requests.push(url.pathname + url.search);
                if (url.pathname.includes('/2/') && !url.searchParams.has('retry')) {
                    return route.fulfill({ status: 422, json: { error: 'Could not fetch article.' } });
                }
                return route.fulfill({ json: {
                    success: true, title: 'Short report', partial: !url.searchParams.has('retry'),
                    blocks: [{ type: 'paragraph', text: 'Available <script>text</script>.' }],
                } });
            }
            if (url.pathname.startsWith('/api/')) return route.fulfill({ json: { success: true } });
            return route.fulfill({ contentType: 'text/html', body: '<html><body></body></html>' });
        });
        await page.goto('http://reader.test/');
        await page.addScriptTag({ path: path.resolve(__dirname, '../static/app.js') });
        await page.evaluate(() => window.openNewsReader(1, 'https://example.com/article'));
        const status = page.locator('[data-reader-status]');
        const content = page.locator('[data-reader-content]');
        assert.match(await status.textContent(), /Showing available text/);
        assert.match(await content.textContent(), /Available <script>text<\/script>\./);
        assert.equal(await content.locator('script').count(), 0);
        await status.getByRole('button', { name: 'Retry' }).click();
        await status.waitFor({ state: 'hidden' });
        assert.deepEqual(requests, ['/api/news/items/1/content', '/api/news/items/1/content?retry=true']);

        await page.evaluate(() => window.openNewsReader(2, 'https://example.com/another'));
        assert.match(await status.textContent(), /Could not fetch article/);
        await status.getByRole('button', { name: 'Retry' }).click();
        await status.waitFor({ state: 'hidden' });
        assert.equal(requests.at(-1), '/api/news/items/2/content?retry=true');
        assert.equal(requests.length, 4);
        await page.locator('[data-reader-listen]').click();
        assert.match(await page.locator('[data-reader-listen]').textContent(), /Pause/);
        await page.locator('[data-reader-listen]').click();
        assert.match(await page.locator('[data-reader-listen]').textContent(), /Resume/);
        await page.locator('[data-reader-listen]').click();
        await page.locator('[data-reader-close]').click();
        const count = await page.evaluate(() => {
            const before = window.__readerSpoken.length;
            window.__readerSpoken.at(-1).onend();
            return [before, window.__readerSpoken.length];
        });
        assert.equal(count[0], count[1]);
        assert.deepEqual(errors, []);
        console.log('Reader fallback display, text escaping, and Retry checks passed.');
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exit(1); });
