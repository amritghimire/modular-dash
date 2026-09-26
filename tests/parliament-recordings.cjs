// Run with Playwright available to Node: node tests/parliament-recordings.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const { chromium } = require('playwright');
const handlers = fs.readFileSync('modular-dash-core/src/handlers.rs','utf8');
const pageSource = handlers.slice(handlers.indexOf('pub async fn parliament_page_handler'),handlers.indexOf('async function toggleTr'));
const script = pageSource.slice(pageSource.indexOf("let sessionDays = '30';"));
new vm.Script(script);
(async()=>{
    const browser = await chromium.launch({headless:true,executablePath:process.env.TEST_BROWSER_EXECUTABLE});
    try {
        const page = await browser.newPage();
        const errors = [];
        page.on('pageerror', error=>errors.push(error.message));
        await page.route('http://parliament.test/**',route=>{
            const url = new URL(route.request().url());
            if(url.pathname.endsWith('parliament-live')) return route.fulfill({body:''});
            if(url.pathname.endsWith('/meetings')) return route.fulfill({json:{meetings:[]}});
            if(url.pathname.endsWith('/sessions')) {
                const sessions=[{video_id:'abcdefghijk',title:'Recent meeting',date:'Sep 17, 2026',date_label:'Official meeting date',url:'https://youtube.com/watch?v=abcdefghijk'}];
                if(url.searchParams.get('days')==='0') sessions.push({video_id:'lmnopqrstuv',title:'Undated recording',date:null,url:'https://youtube.com/watch?v=lmnopqrstuv'});
                return route.fulfill({json:{sessions}});
            }
            return route.fulfill({contentType:'text/html',body:'<div id="view"></div><script>const view=document.getElementById("view"); function esc(s){return String(s||"");}'+script+'renderSessions();</script>'});
        });
        await page.goto('http://parliament.test/parliament');
        await page.locator('#session-range').waitFor();
        assert.equal(await page.locator('#session-range').inputValue(),'30');
        assert.ok((await page.locator('#view').textContent()).includes('Official meeting date: Sep 17, 2026'));
        assert.equal(await page.getByText('Undated recording',{exact:true}).count(),0);
        await page.locator('#session-range').selectOption('0');
        await page.getByText('Meeting date unknown',{exact:true}).waitFor();
        assert.equal(await page.locator('#session-range').inputValue(),'0');
        assert.deepEqual(errors,[]);
        console.log('Parliament recordings: recent default, history selection and missing-date label passed.');
    } finally {await browser.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});
