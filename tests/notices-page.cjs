// Run with Playwright available to Node and the local dashboard running.
const assert = require('node:assert/strict');
const { chromium } = require('playwright');

const origin = process.env.NOTICES_TEST_URL || 'http://localhost:8087';
const notice = (n, isRead = false) => ({
    ministry_key: 'mofaga', ministry_name: 'Ministry of Federal Affairs', title: 'Notice ' + n,
    url: 'https://example.com/notice/' + n, day: '2026-11-01', ad_date: '2026-11-01', bs_date: null,
    is_new: false, is_read: isRead, article_id: n === 2 ? 42 : null, attachment_url: n === 1 ? 'https://example.com/file.pdf?a=1&b=2' : null,
});

// NOTICES_TEST_COOKIE ("md_session=<token>") signs the page in, since /gov-notices needs an account.
async function newPage(browser) {
    const context = await browser.newContext();
    const cookie = process.env.NOTICES_TEST_COOKIE;
    if (cookie) {
        const [name, ...value] = cookie.split('=');
        await context.addCookies([{ name, value: value.join('='), url: origin }]);
    }
    return context.newPage();
}

async function readControls(browser) {
    const page = await newPage(browser);
    const errors = [], lists = [], posts = [];
    let failNext = false;
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/api/**', async route => {
        const request = route.request();
        const url = new URL(request.url());
        if (url.pathname === '/api/gov-notices') {
            lists.push(Object.fromEntries(url.searchParams));
            const unread = url.searchParams.get('status') === 'unread';
            const notices = unread ? [notice(1), notice(2)] : [notice(1), notice(2), notice(3, true)];
            return route.fulfill({ json: { success: true, notices, total: notices.length, unread: 2, has_more: false } });
        }
        if (url.pathname === '/api/gov-notices/seen') return route.fulfill({ json: { success: true } });
        if (url.pathname.startsWith('/api/gov-notices/')) {
            posts.push([url.pathname, request.postDataJSON()]);
            if (failNext) { failNext = false; return route.fulfill({ status: 500, json: { error: 'down' } }); }
            return route.fulfill({ json: { success: true, unread: 7 } });
        }
        if (url.pathname === '/api/news/items/42/content') return route.fulfill({ json: { success: true, title: 'Notice body', blocks: [{ type: 'paragraph', text: 'Full text' }] } });
        return route.fulfill({ json: {} });
    });

    await page.goto(origin + '/gov-notices');
    await page.locator('.g-notice').first().waitFor();
    assert.equal(lists[0].status, undefined, 'Unread only starts off');
    assert.equal(await page.locator('[data-notices-read-all]').textContent(), 'Mark all read');

    // Only the notice with an attachment links its document.
    assert.equal(await page.locator('.g-notice .g-row-s a').count(), 1);
    assert.equal(await page.locator('.g-notice .g-row-s a').getAttribute('href'), 'https://example.com/file.pdf?a=1&b=2');

    // A notice with a stored story opens in the reader instead of a new tab.
    await page.locator('.g-notice .g-row-t').nth(1).click();
    await page.locator('#news-reader-overlay h1', { hasText: 'Notice body' }).waitFor();
    assert.ok(await page.locator('.g-notice').nth(1).evaluate(el => el.classList.contains('read')));
    await page.locator('[data-reader-close]').click();
    assert.deepEqual(posts.splice(0), [['/api/gov-notices/read', { url: 'https://example.com/notice/2' }]]);

    // The Unread tile turns the filter on and the choice survives a reload.
    await page.locator('[data-notices-unread-link]').click();
    await page.waitForFunction(() => document.querySelectorAll('.g-notice').length === 2);
    assert.equal(lists.at(-1).status, 'unread');
    assert.ok(await page.locator('#notice-unread').isChecked());
    await page.reload();
    await page.locator('.g-notice').first().waitFor();
    assert.equal(lists.at(-1).status, 'unread');

    // A row toggles read and back, stays in the list, and updates the Unread figure.
    const first = page.locator('.g-notice').first();
    await first.locator('[data-notice-toggle]').click();
    await page.waitForFunction(() => document.querySelector('[data-notices-unread]').textContent === '7');
    assert.ok(await first.evaluate(el => el.classList.contains('read')));
    assert.equal(await first.locator('[data-notice-toggle]').textContent(), 'Mark unread');
    await first.locator('[data-notice-toggle]').click();
    await page.waitForFunction(() => !document.querySelector('.g-notice').classList.contains('read'));
    assert.deepEqual(posts.map(p => p[0]), ['/api/gov-notices/read', '/api/gov-notices/unread']);
    assert.equal(await page.locator('.g-notice').count(), 2);

    // A failed mark puts the row back.
    failNext = true;
    await first.locator('[data-notice-toggle]').click();
    await page.waitForFunction(() => /Try again/.test(document.querySelector('[data-notice-toggle]').textContent));
    assert.ok(!await first.evaluate(el => el.classList.contains('read')));

    // "Mark these read" sends the ministry and search filters.
    await page.selectOption('#notice-ministry', { index: 1 });
    await page.fill('#notice-q', 'budget');
    await page.waitForFunction(() => document.querySelector('[data-notices-read-all] span').textContent === 'Mark these read');
    const ministry = await page.locator('#notice-ministry').inputValue();
    await page.locator('[data-notices-read-all]').click();
    await page.waitForFunction(() => document.querySelector('[data-notices-read-all] span').textContent === 'Mark these read' && !document.querySelector('[data-notices-read-all]').disabled);
    assert.deepEqual(posts.at(-1), ['/api/gov-notices/read-all', { ministry, q: 'budget' }]);

    assert.deepEqual(errors, []);
    await page.close();
}

(async () => {
    const browser = await chromium.launch();
    try {
        await readControls(browser);
        console.log('notices page: ok');
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exit(1); });
