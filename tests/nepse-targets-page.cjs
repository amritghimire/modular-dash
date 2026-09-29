// Run with Playwright available to Node: node tests/nepse-targets-page.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const template = fs.readFileSync(path.join(__dirname, '../templates/nepse-targets.html'), 'utf8');
const script = fs.readFileSync(path.join(__dirname, '../static/nepse-targets.js'), 'utf8');
const holdings = [{ symbol: 'NABIL', quantity: 100, purchase_price: 500 },
    { symbol: 'IPO', quantity: 10, purchase_price: 100 },
    { symbol: 'WACC', quantity: 100, purchase_price: 503.37 }];
const transactions = holdings.map(h => ({ symbol: h.symbol, quantity: h.quantity,
    price: h.purchase_price, kind: 'buy', acquisition_type: h.symbol === 'NABIL' ? '' : h.symbol.toLowerCase() }));

(async () => {
    const browser = await chromium.launch({ headless: true, executablePath: process.env.NEPSE_BROWSER_EXECUTABLE });
    try {
        const page = await browser.newPage();
        const errors = [];
        const writes = [];
        let calculatorReads = 0;
        let snapshotReads = 0;
        page.on('pageerror', error => errors.push(error.message));
        let empty = false;
        let fail = false;
        await page.route('https://nepse.test/**', route => {
            const request = route.request();
            if (request.method() !== 'GET') writes.push(request.method() + ' ' + request.url());
            const pathname = new URL(request.url()).pathname;
            if (pathname === '/static/nepse-targets.js') return route.fulfill({ contentType: 'application/javascript', body: script });
            if (pathname.startsWith('/api/nepse/holding-snapshot/')) {
                snapshotReads += 1;
                return route.fulfill({ json: { done: true, data: { market_open: true,
                    status_as_of: '2026-09-29T14:32:00', fetched_at: '2026-09-29T08:47:00Z', holdings: {
                    NABIL: {high: 568, low: 563, trade_date: '2026-09-29', depth_state: 'available',
                        buy: [{price: 565, quantity: 1531, orders: 17}],
                        sell: [{price: 566.1, quantity: 19, orders: 1}, {price: 565.1, quantity: 300, orders: 1}], errors: []},
                    IPO: {high: null, low: null, trade_date: null, depth_state: 'empty', buy: [], sell: [], errors: []},
                    WACC: {high: 700, low: 650, trade_date: '2026-09-28', depth_state: 'unavailable', buy: [], sell: [], errors: ['Market depth source failed']}
                } } } });
            }
            if (pathname.startsWith('/api/')) {
                calculatorReads += 1;
                if (fail) return route.fulfill({ status: 500, json: { error: 'Unavailable' } });
                return route.fulfill({ json: pathname.endsWith('/portfolio')
                    ? { holdings: empty ? [] : holdings }
                    : pathname.endsWith('/transactions')
                        ? { transactions: empty ? [] : transactions }
                        : { quotes: empty ? {} : { NABIL: { ltp: 700, pct: 1.2 }, IPO: { ltp: 80, pct: -2 }, WACC: { ltp: 700, pct: 1 } } } });
            }
            return route.fulfill({ contentType: 'text/html', body: '<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>body{margin:0;background:#f3f4f6;font:14px system-ui;color:#1f2937}main{max-width:900px;margin:20px auto;padding:0 16px}.np-block{background:white;padding:16px 18px;border-radius:10px}.np-note{color:#6b7280;font-size:12px}</style></head><body><main>' + template + '</main></body></html>' });
        });
        await page.goto('https://nepse.test/nepse');
        const calculator = page.locator('#profit-calculator');
        const toggle = calculator.locator('> summary');
        assert.equal(await calculator.getAttribute('open'), null);
        assert.equal(await page.locator('#profit-target').isVisible(), false);
        assert.equal(calculatorReads, 0);
        assert.equal(snapshotReads, 0);
        await toggle.focus();
        await page.keyboard.press('Enter');
        const nabil = page.locator('.profit-stock[data-symbol="NABIL"]');
        await nabil.waitFor();
        assert.equal(await page.locator('.profit-stock').count(), 3);
        await nabil.locator('[data-market]').getByText('Day high 568.00', {exact: false}).waitFor();
        assert.match(await nabil.locator('[data-market]').textContent(), /Buy depth.*Sell depth/);
        assert.match(await page.locator('.profit-stock[data-symbol="WACC"] [data-market]').textContent(), /last available session 2026-09-28/);
        assert.equal(await nabil.locator('[data-out="ltp"]').textContent(), '700.00');
        assert.ok(await nabil.evaluate(el => el.classList.contains('profit-above-target')));
        const ipo = page.locator('.profit-stock[data-symbol="IPO"]');
        assert.ok(await ipo.evaluate(el => el.classList.contains('profit-below-target')));
        const initialTarget = await nabil.locator('[data-out="target"]').textContent();
        await page.locator('#profit-target').fill('20');
        assert.notEqual(await nabil.locator('[data-out="target"]').textContent(), initialTarget);
        await toggle.click();
        assert.equal(await page.locator('#profit-target').isVisible(), false);
        await toggle.click();
        assert.equal(await page.locator('#profit-target').inputValue(), '20');
        assert.equal(calculatorReads, 4); // portfolio, transactions, quotes, bank rates
        assert.equal(snapshotReads, 1);

        await nabil.locator('[data-field="price"]').fill('600');
        assert.equal(await nabil.locator('[data-out="profit"]').textContent(), '8,599.95');
        assert.equal(await nabil.locator('[data-out="percent"]').textContent(), '17.13%');
        await nabil.locator('[data-field="quantity"]').fill('20');
        assert.equal(await nabil.locator('[data-out="profit"]').textContent(), '1,698.75');
        await nabil.locator('summary').click();
        await nabil.locator('[data-field="tax"]').fill('7.5');
        assert.equal(await nabil.locator('[data-out="profit"]').textContent(), '1,745.94');
        await page.locator('#profit-basis').selectOption('included');
        assert.equal(await nabil.locator('[data-out="profit"]').textContent(), '1,785.25');
        await nabil.locator('[data-field="buy-fees"]').fill('100');
        assert.equal(await nabil.locator('[data-out="profit"]').textContent(), '1,766.75');

        // An invalid target must not block profit from an explicit sale price.
        await page.locator('#profit-target').fill('');
        assert.equal(await nabil.locator('[data-out="target"]').textContent(), '—');
        assert.equal(await nabil.locator('[data-out="profit"]').textContent(), '1,766.75');
        await page.locator('#profit-target').fill('20');
        await nabil.locator('[data-field="quantity"]').fill('101');
        assert.match(await nabil.locator('.profit-error').textContent(), /whole number/);
        assert.equal(await nabil.locator('[data-out="profit"]').textContent(), '—');
        assert.equal(await nabil.locator('.profit-breakdown').isVisible(), false);
        await nabil.locator('[data-field="quantity"]').fill('20');
        await nabil.locator('[data-field="price"]').fill('400');
        assert.match(await nabil.locator('[data-out="profit"]').textContent(), /^-/);
        assert.match(await nabil.locator('.profit-breakdown').textContent(), /Capital gains tax \(7.5%\)NPR 0.00/);
        await nabil.locator('[data-field="price"]').fill('');
        assert.ok(Number((await nabil.locator('[data-out="percent"]').textContent()).replace('%', '')) >= 20);

        await page.locator('#profit-filter').fill('ipo');
        assert.equal(await page.locator('.profit-stock:visible').count(), 1);
        await page.locator('#profit-filter').fill('');
        await page.reload();
        assert.equal(await calculator.getAttribute('open'), null);
        await toggle.click();
        await nabil.waitFor();
        assert.equal(await page.locator('#profit-target').inputValue(), '20');
        assert.equal(await page.locator('#profit-basis').inputValue(), 'included');
        assert.equal(await nabil.locator('[data-field="tax"]').inputValue(), '7.5');
        assert.equal(await nabil.locator('[data-field="buy-fees"]').inputValue(), '100');
        assert.equal(await nabil.locator('[data-field="quantity"]').inputValue(), '100');
        assert.equal(await nabil.locator('[data-field="price"]').inputValue(), '');

        await page.setViewportSize({ width: 390, height: 844 });
        await nabil.locator('summary').click();
        assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
        if (process.env.NEPSE_SCREENSHOT_PATH) await page.screenshot({ path: process.env.NEPSE_SCREENSHOT_PATH, fullPage: true });

        // A changed holding cannot reuse a fixed buying-fee override.
        holdings[0].quantity = 90;
        await page.reload();
        await toggle.click();
        await nabil.waitFor();
        assert.equal(await nabil.locator('[data-field="buy-fees"]').inputValue(), '');

        empty = true;
        await page.reload();
        await toggle.click();
        await page.getByText('No holdings yet.', { exact: false }).waitFor();
        assert.equal(await page.locator('.profit-stock').count(), 0);
        fail = true;
        await page.reload();
        await toggle.click();
        await page.getByRole('button', { name: 'Retry' }).waitFor();
        fail = false;
        empty = false;
        await page.getByRole('button', { name: 'Retry' }).click();
        await nabil.waitFor();
        assert.deepEqual(errors, []);
        assert.deepEqual(writes, []);
        console.log('NEPSE calculator browser checks passed: targets, sale profits, partial sales, fees, validation, persistence, filtering, mobile layout, empty state and retry.');
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
