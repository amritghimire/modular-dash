// Run with Playwright available to Node: node tests/parliament-recordings.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { chromium } = require('playwright');
const script = fs.readFileSync('static/parliament.js','utf8');
(async()=>{
    const browser = await chromium.launch({headless:true,executablePath:process.env.TEST_BROWSER_EXECUTABLE});
    try {
        const page = await browser.newPage();
        const errors = [];
        page.on('pageerror', error=>errors.push(error.message));
        await page.addInitScript(()=>localStorage.setItem('mdParlTab','sessions'));
        await page.route('http://parliament.test/**',route=>{
            const url = new URL(route.request().url());
            if(url.pathname.endsWith('parliament-live')) return route.fulfill({body:''});
            if(url.pathname.endsWith('/meetings')) return route.fulfill({json:{meetings:[]}});
            if(url.pathname.endsWith('/bills')) return route.fulfill({json:{bills:[]}});
            if(url.pathname.endsWith('/parliament.js')) return route.fulfill({contentType:'text/javascript; charset=utf-8',body:script});
            if(url.pathname.endsWith('/session')) return route.fulfill({json:{title:'Recent meeting',status:'failed',error:'YouTube <sign-in> needed.'}});
            if(url.pathname.endsWith('/sessions')) {
                const sessions=[{video_id:'abcdefghijk',title:'Recent meeting',date:'Sep 17, 2026',date_label:'Official meeting date',url:'https://youtube.com/watch?v=abcdefghijk',status:'failed',error:'YouTube <sign-in> needed.'}];
                if(url.searchParams.get('days')==='0') sessions.push({video_id:'lmnopqrstuv',title:'Undated recording',date:null,url:'https://youtube.com/watch?v=lmnopqrstuv'});
                return route.fulfill({json:{sessions}});
            }
            return route.fulfill({contentType:'text/html; charset=utf-8',body:'<div role="tablist"><button type="button" role="tab" data-parl-tab="official">Official activity</button><button type="button" role="tab" data-parl-tab="sessions">Session analysis</button></div><div id="view" data-icons="/static/icons.svg"></div><script src="/static/parliament.js"></script>'});
        });
        await page.goto('http://parliament.test/parliament');
        await page.locator('#session-range').waitFor();
        assert.equal(await page.locator('#session-range').inputValue(),'30');
        assert.ok((await page.locator('#view').textContent()).includes('Official meeting date: Sep 17, 2026'));
        assert.ok((await page.locator('#view').textContent()).includes('YouTube <sign-in> needed.'));
        assert.equal(await page.getByText('Undated recording',{exact:true}).count(),0);
        await page.locator('#session-range').selectOption('0');
        await page.getByText('Meeting date unknown',{exact:true}).waitFor();
        assert.equal(await page.locator('#session-range').inputValue(),'0');
        await page.goto('http://parliament.test/parliament?session=abcdefghijk');
        await page.locator('.g-state.error',{hasText:'YouTube <sign-in> needed.'}).waitFor();
        assert.deepEqual(errors,[]);
        console.log('Parliament recordings: recent default, history selection, missing-date label and failure reason passed.');
    } finally {await browser.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});
