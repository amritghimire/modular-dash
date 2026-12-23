// Run with Playwright available to Node; no running app or database is required.
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright');

(async () => {
    const browser = await chromium.launch({ headless: true, executablePath: process.env.NEWS_BROWSER_EXECUTABLE });
    try {
        const page = await browser.newPage();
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
                    success: true, title: 'Short report', partial: url.pathname.includes('/4/'),
                    blocks: url.pathname.includes('/3/') ? [
                        {type:'paragraph', text:'Bold and italic.', formatted:{tag:'p',children:[{tag:'strong',children:[{text:'Bold'}]},{text:' and '},{tag:'em',children:[{text:'italic.'}]}]}},
                        {type:'list', text:'First\nNested\nSecond', formatted:{tag:'ol',start:3,children:[{tag:'li',children:[{text:'First'},{tag:'ul',children:[{tag:'li',children:[{text:'Nested'}]}]}]},{tag:'li',children:[{text:'Second'}]}]}},
                        {type:'quote',text:'A quote.',formatted:{tag:'blockquote',children:[{tag:'p',children:[{text:'A quote.'}]}]}},
                        {type:'attachment',text:'Notice.pdf',url:'https://example.com/notice.pdf'},
                        {type:'attachment',text:'bad',url:'javascript:alert(1)'},
                        {type:'paragraph',text:'Unsafe markup.',formatted:{tag:'script',onclick:'alert(1)',children:[{text:'Unsafe markup.'}]}},
                    ] : [{ type: 'paragraph', text: 'Available <script>text</script>.' }],
                } });
            }
            if (url.pathname.startsWith('/api/')) return route.fulfill({ json: { success: true } });
            return route.fulfill({ contentType: 'text/html', body: '<html><body></body></html>' });
        });
        await page.route('https://example.com/**', route => route.fulfill({contentType:'text/html',body:'<h1>Original page</h1><p>Full original content</p>'}));
        await page.goto('http://reader.test/');
        await page.addScriptTag({ path: path.resolve(__dirname, '../static/app.js') });
        await page.evaluate(() => window.openNewsReader(1, 'https://example.com/article'));
        const status = page.locator('[data-reader-status]');
        const content = page.locator('[data-reader-content]');
        assert.equal(await status.isVisible(), false);
        assert.match(await content.textContent(), /Available <script>text<\/script>\./);
        assert.equal(await content.locator('script').count(), 0);
        assert.deepEqual(requests, ['/api/news/items/1/content']);

        await page.evaluate(() => window.openNewsReader(2, 'https://example.com/another'));
        assert.match(await status.textContent(), /Could not fetch article/);
        assert.equal(await content.locator('iframe').getAttribute('src'), 'https://example.com/another');
        await status.getByRole('button', { name: 'Retry' }).click();
        await status.waitFor({ state: 'hidden' });
        assert.equal(requests.at(-1), '/api/news/items/2/content?retry=true');
        assert.equal(requests.length, 3);
        await page.evaluate(() => {
            window.readerSpeech = {available:true,stop(){},toggle(_button,text){window.narration=text;}};
            return window.openNewsReader(3, 'https://example.com/formatted');
        });
        assert.equal(await content.locator('strong').textContent(), 'Bold');
        assert.equal(await content.locator('em').textContent(), 'italic.');
        assert.equal(await content.locator('ol').getAttribute('start'), '3');
        assert.equal(await content.locator('ol > li').count(), 2);
        assert.equal(await content.locator('ol > li > ul > li').textContent(), 'Nested');
        assert.equal(await content.locator('blockquote p').textContent(), 'A quote.');
        assert.equal(await content.locator('script, [onclick]').count(), 0);
        assert.equal(await content.locator('a').count(), 1);
        assert.equal(await content.getByRole('link', { name: 'Open Notice.pdf' }).getAttribute('href'), 'https://example.com/notice.pdf');
        await page.locator('[data-reader-listen]').click();
        assert.deepEqual(await page.evaluate(() => window.narration), ['Short report', 'Bold and italic.', 'First\nNested\nSecond', 'A quote.', 'Unsafe markup.']);
        await page.evaluate(() => window.openNewsReader(4, 'https://example.com/unextractable'));
        assert.match(await status.textContent(), /Showing the original page/);
        assert.equal(await content.locator('iframe').getAttribute('src'), 'https://example.com/unextractable');
        assert.equal(await content.locator('h1').count(), 0);
        assert.equal(await page.locator('[data-reader-listen]').isVisible(), false);
        assert.equal(await page.locator('[data-reader-summary]').isDisabled(), true);
        assert.deepEqual(errors, []);
        console.log('Reader formatting, safe rendering, narration, fallback, and Retry checks passed.');
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exit(1); });
