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

async function audioFixture(browser) {
    const fs = require('node:fs');
    const path = require('node:path');
    const source = fs.readFileSync(path.resolve(__dirname, '../modular-dash-core/src/handlers.rs'), 'utf8');
    const start = source.indexOf('let html = r##"', source.indexOf('pub async fn news_page_handler')) + 'let html = r##"'.length;
    const html = source.slice(start, source.indexOf('"##.replace', start))
        .replace('</head>', '<script src="/static/app.js"></script></head>');
    const page = await browser.newPage();
    const errors = [], writes = [], requests = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.addInitScript(() => {
        const spoken = [];
        window.__spoken = spoken;
        window.__blocked = false;
        window.SpeechSynthesisUtterance = function(text) { this.text = text; };
        Object.defineProperty(window, 'speechSynthesis', {value: {
            getVoices: () => [{lang:'en-US'}, {lang:'ne-NP'}], cancel() {}, pause() {}, resume() {},
            addEventListener() {}, removeEventListener() {},
            speak(u) { spoken.push(u); if (window.__blocked) { window.__blocked=false; queueMicrotask(() => u.onerror({error:'not-allowed'})); } }
        }});
    });
    let hold = false, release, fail = false, empty = false, failLater = false;
    const first = {...politics, source_name:'Source A', excerpt:'First excerpt'};
    const second = {...sports, source_name:'', source_key:'source-b', excerpt:'दोस्रो समाचार।'};
    await page.route('http://audio.test/**', async route => {
        const url = new URL(route.request().url());
        if (url.pathname === '/news') return route.fulfill({contentType:'text/html', body:html});
        if (url.pathname === '/static/app.js') return route.fulfill({path:path.resolve(__dirname, '../static/app.js'), contentType:'text/javascript'});
        if (route.request().method() !== 'GET') { writes.push(url.pathname); return route.fulfill({json:{success:true}}); }
        if (url.pathname === '/api/news') {
            if (url.searchParams.get('metadata') === 'false') {
                requests.push(url);
                if (hold) await new Promise(resolve => {release=resolve;});
                if (fail || (failLater && url.searchParams.get('offset') !== '0')) return route.fulfill({status:500, json:{}});
                return route.fulfill({json: empty ? {items:[],has_more:false} : url.searchParams.get('offset') === '0'
                    ? {items:[first],has_more:true} : {items:[first,second,{...extra,source_name:'',source_key:'',excerpt:''}],has_more:false}});
            }
            return route.fulfill({json:{items:[first],counts:{all:2,unread:2,new:0},sources:[],has_more:true}});
        }
        if (url.pathname.endsWith('/content')) return route.fulfill({json:{title:'Article',blocks:[{type:'paragraph',text:'Body text.'}]}});
        return route.fulfill({json:{items:[],stories:[],sources:[],counts:{},topics:[]}});
    });
    await page.goto('http://audio.test/news');
    const listen = page.locator('#listen-unread');
    await listen.waitFor();
    const baseline = writes.length;
    await page.evaluate(() => {active='test-source'; searchQ='news'; newsWindow='all'; newsSort='top';});
    await listen.click();
    await page.waitForFunction(() => document.querySelector('#listen-unread').textContent.includes('Pause'));
    assert.equal(requests.length, 2);
    assert.equal(requests[1].searchParams.get('offset'), '1');
    assert.equal(requests[0].searchParams.get('status'), 'unread');
    assert.equal(requests[0].searchParams.get('source'), 'test-source');
    assert.equal(requests[0].searchParams.get('q'), 'news');
    assert.equal(requests[0].searchParams.get('window'), 'all');
    assert.equal(requests[0].searchParams.get('sort'), 'top');
    await listen.click(); assert.match(await listen.textContent(), /Resume/);
    await page.evaluate(() => renderList());
    assert.match(await listen.textContent(), /Resume/);
    await listen.click(); assert.match(await listen.textContent(), /Pause/);
    await page.evaluate(() => { for(let i=0;i<window.__spoken.length;i++) window.__spoken[i].onend(); });
    assert.deepEqual(await page.evaluate(() => window.__spoken.map(u=>u.text)),
        ['Source A','Parliament debates legislation','First excerpt','source-b','नेपाल भलिबल लिग','दोस्रो समाचार।','Football tournament begins']);
    assert.match(await listen.textContent(), /Listen to unread/);
    assert.equal(writes.length, baseline);
    await listen.click();
    await page.waitForFunction(() => document.querySelector('#listen-unread').textContent.includes('Pause'));
    assert.equal(requests.length, 4); // Completion fetches a fresh unread queue.
    await page.locator('#stop-unread').click();
    hold=true;
    await listen.click();
    await page.waitForFunction(() => document.querySelector('#listen-unread').textContent.includes('Loading unread'));
    while (!release) await new Promise(resolve => setTimeout(resolve, 10));
    const before = await page.evaluate(() => window.__spoken.length);
    await page.locator('#stop-unread').click(); hold=false; release(); release=null;
    await page.waitForTimeout(50);
    assert.equal(await page.evaluate(() => window.__spoken.length), before);
    assert.match(await listen.textContent(), /Listen to unread/);
    // Switching to an article cancels pending collection.
    hold=true; await listen.click();
    while (!release) await new Promise(resolve => setTimeout(resolve, 10));
    await page.evaluate(() => openNewsReader(1,'https://example.com/1'));
    hold=false; release(); release=null;
    await page.locator('[data-reader-listen]').waitFor({state:'visible'});
    await page.waitForTimeout(50);
    assert.equal(await page.evaluate(() => window.__spoken.length), before);
    await page.locator('[data-reader-listen]').click();
    assert.equal(await page.evaluate(() => window.__spoken.at(-1).text), 'Article Body text.');
    await page.locator('[data-reader-close]').click();
    // A blocked asynchronous start offers an explicit click without refetching.
    await page.evaluate(() => {window.__blocked=true;});
    await listen.click();
    await page.waitForFunction(() => document.querySelector('#listen-unread').textContent.includes('Play audio'));
    const collected = requests.length;
    await listen.click();
    await page.waitForFunction(() => document.querySelector('#listen-unread').textContent.includes('Pause'));
    assert.equal(requests.length, collected);
    await page.locator('#stop-unread').click();
    // Changing filters also cancels a pending queue.
    hold=true; await listen.click();
    while (!release) await new Promise(resolve => setTimeout(resolve, 10));
    const beforeFilter = await page.evaluate(() => window.__spoken.length);
    await page.locator('[data-f="all"]').click(); hold=false; release(); release=null;
    await page.waitForTimeout(50);
    assert.equal(await page.evaluate(() => window.__spoken.length), beforeFilter);
    assert.equal(await listen.count(), 0);
    await page.locator('[data-f="unread"]').click(); await listen.waitFor();
    failLater=true; await listen.click();
    await page.waitForFunction(() => document.querySelector('#listen-unread').textContent.includes('Try again'));
    assert.equal(await page.evaluate(() => window.__spoken.length), beforeFilter);
    failLater=false;
    fail=true; await listen.click();
    await page.waitForFunction(() => document.querySelector('#listen-unread').textContent.includes('Try again'));
    fail=false; empty=true; await listen.click();
    await page.waitForFunction(() => document.querySelector('#listen-unread').textContent.includes('No unread'));
    assert.deepEqual(errors, []);
    await page.close();
    console.log('Unread browser fixture passed: source/headline/excerpt order, pages, controls, rerenders, completion, cancellation, article switching, retry, and empty state.');
}

(async () => {
    const browser = await chromium.launch({ headless: true, executablePath: process.env.NEWS_BROWSER_EXECUTABLE });
    try {
        if (process.argv.includes('--audio-fixture')) { await audioFixture(browser); return; }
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

        await page.goto(origin + '/news');
        await page.locator('#section-sports .story').waitFor();
        await page.locator('[data-sort="latest"]').click();
        await page.locator('#section-sports .story').waitFor();
        assert.equal(await page.locator('.section-nav button').count(), 2);
        assert.equal(await page.locator('#section-sports .topic-title').textContent(), 'Sports');
        await page.locator('[data-section-more="sports"]').click();
        await page.waitForFunction(() => document.querySelectorAll('#section-sports .story').length === 3);
        assert.equal(await page.locator('#section-sports .section-day').count(), 2);
        assert.equal(await page.locator('#section-sports [data-section-more]').count(), 0);
        await page.locator('#section-sports .topic-read').click();
        await page.waitForFunction(() => document.querySelectorAll('#section-sports .story').length === 1);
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
        assert.equal(await page.locator('.topicgroup').count(), 0);
        await page.locator('#news-search').fill('');
        await page.locator('#section-sports .story').waitFor();
        await page.locator('[data-view="timeline"]').click();
        await page.locator('.daygroup').first().waitFor();
        assert.equal(await page.locator('.topicgroup').count(), 0);
        assert.equal(await page.locator('.daygroup').count(), 2);
        assert.equal(await page.locator('.daygroup').first().locator('.day-section').count(), 2);
        assert.equal(await page.locator('.daygroup').first().locator('[data-url="https://example.com/303"]').count(), 0);
        await page.locator('[data-sort="top"]').click();
        await page.waitForFunction(() => document.querySelector('[data-sort="top"].active') && document.querySelector('.story') && !document.querySelector('.day-section'));
        // Top keeps the day groups but ranks each day as one list, without section headings.
        assert.equal(await page.locator('.daygroup').count(), 2);
        assert.equal(await page.locator('.day-section').count(), 0);
        assert.equal(await page.locator('.story').first().getAttribute('data-url'), 'https://example.com/1');
        await page.reload();
        await page.locator('.story').first().waitFor();
        assert.equal(await page.locator('[data-sort="top"].active').count(), 1);
        await page.locator('[data-view="topics"]').click();
        await page.locator('#section-sports .story').waitFor();
        await page.setViewportSize({ width: 390, height: 844 });
        await page.locator('[data-section-jump="sports"]').click();
        assert.equal(await page.locator('#section-sports').getAttribute('open'), '');
        assert.deepEqual(errors, []);
        await page.close();
        console.log('News page fixture checks passed: sections, pagination, read IDs, stale responses, search, timeline, mobile controls.');

        const live = await newPage(browser, { viewport: { width: 1280, height: 900 } });
        live.on('pageerror', error => errors.push(error.message));
        await startInSections(live);
        // Opening the page normally advances last-seen. Keep live read state unchanged.
        await live.route('**/api/**', route => route.request().method() === 'GET'
            ? route.continue() : route.fulfill({ json: { success: true } }));
        await live.goto(origin + '/news');
        await live.locator('.newsfilter').waitFor();
        await Promise.all([
            live.waitForResponse(response => response.url().includes('/api/news/topics?status=all')),
            live.locator('[data-f="all"]').click(),
        ]);
        await live.locator('.section-nav').waitFor();
        const labels = await live.locator('.topic-title').allTextContents();
        assert.ok(labels.includes('Sports'));
        assert.ok(labels.includes('Technology and AI'));
        assert.ok(labels.every(label => !label.startsWith('More ')));
        await live.locator('[data-section-jump="technology"]').click();
        const before = await live.locator('#section-technology .story').count();
        await live.locator('[data-section-more="technology"]').click();
        await live.waitForFunction(n => document.querySelectorAll('#section-technology .story').length > n, before);
        if (process.env.NEWS_SCREENSHOT_PATH) await live.screenshot({ path: process.env.NEWS_SCREENSHOT_PATH, fullPage: true });
        assert.deepEqual(errors, []);
        console.log(`Live page checks passed: ${labels.length} sections; technology pagination loads more stories.`);
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
