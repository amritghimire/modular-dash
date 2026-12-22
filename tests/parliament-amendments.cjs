// Run with Playwright available to Node: node tests/parliament-amendments.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { chromium } = require('playwright');
const script = fs.readFileSync('static/parliament.js', 'utf8');
const pdf = name => 'https://hr.parliament.gov.np/uploads/attachments/' + name + '.pdf';
const waste = {title: 'फोहोरमैला व्यवस्थापन विधेयक, २०८३', notices: 21, url: pdf('qdbua28eubypgr2f'), analyzed: false};
const customs = {title: 'भन्सार विधेयक, २०८०', notices: 14, url: pdf('g5ss3u9enyhylysk'), analyzed: true};
const billUrl = 'https://hr.parliament.gov.np/np/bills/kuO8xbll';
(async () => {
    const browser = await chromium.launch({headless: true, executablePath: process.env.TEST_BROWSER_EXECUTABLE});
    try {
        const page = await browser.newPage();
        const errors = [], asked = [];
        page.on('pageerror', error => errors.push(error.message));
        await page.route('http://parliament.test/**', route => {
            const url = new URL(route.request().url());
            if (url.pathname.endsWith('/parliament.js')) return route.fulfill({contentType: 'text/javascript; charset=utf-8', body: script});
            if (url.pathname.endsWith('/parliament-live')) return route.fulfill({body: ''});
            if (url.pathname.endsWith('/bill-analyze')) {
                asked.push(url.searchParams.get('url') + (url.searchParams.get('refresh') ? ' again' : ''));
                return url.searchParams.get('url') === customs.url
                    ? route.fulfill({status: 502, json: {error: "Today's AI limit is used up. Try again tomorrow."}})
                    : route.fulfill({json: {analysis: 'Clause 5 changes', cached: false}});
            }
            if (url.pathname.endsWith('/bills')) return route.fulfill({json: {new_count: 0, amendments: [waste, customs], bills: [
                {title: waste.title, houses: [{house: 'hr', house_np: 'प्रतिनिधि सभा', code: 'kuO8xbll', url: billUrl}], amendments: [waste]},
                {title: 'भवन विधेयक, २०८३', houses: [], amendments: []},
            ]}});
            if (url.pathname.startsWith('/api/')) return route.fulfill({json: {}});
            const tabs = ['official', 'bills', 'amendments'].map(t => '<button type="button" role="tab" data-parl-tab="' + t + '">' + t + '</button>').join('');
            return route.fulfill({contentType: 'text/html; charset=utf-8', body: '<div role="tablist">' + tabs + '</div><div id="view" data-icons="/i.svg"></div><script>const mdToHtml = s => "<p>" + s + "</p>";</script><script src="/static/parliament.js"></script>'});
        });

        await page.goto('http://parliament.test/parliament?tab=amendments');
        const rows = page.locator('#view li');
        await rows.first().waitFor();
        assert.equal(await rows.count(), 2);
        assert.ok((await rows.first().textContent()).includes('21 notices from members'));
        // The AI failing leaves the official amendments in place.
        await rows.nth(1).getByRole('button', {name: 'Show the AI summary of amendments'}).click();
        await rows.nth(1).getByText("Today's AI limit is used up. Try again tomorrow.").waitFor();
        assert.equal(await rows.nth(1).getByRole('link', {name: 'Read the amendments'}).getAttribute('href'), customs.url);

        await page.getByRole('tab', {name: 'Bills'}).click();
        const bill = rows.first();
        await bill.getByRole('link', {name: 'Read the bill'}).waitFor();
        assert.equal(await page.getByRole('link', {name: 'Read the amendments'}).count(), 1);
        await bill.getByRole('button', {name: 'Summarise the amendments with AI'}).click();
        await bill.getByText('Clause 5 changes').waitFor();
        assert.equal(await bill.getByText('Your holdings').count(), 0);
        // "Analyse again" must re-read the amendments, not the bill in the same row.
        await bill.getByRole('button', {name: 'Analyse again'}).click();
        await bill.getByText('Clause 5 changes').waitFor();
        assert.deepEqual(asked, [customs.url, waste.url, waste.url + ' again']);
        assert.deepEqual(errors, []);
        console.log('Parliament amendments: tab, bill row, AI failure and re-run passed.');
    } finally { await browser.close(); }
})().catch(error => { console.error(error); process.exitCode = 1; });
