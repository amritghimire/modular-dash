// Run with Playwright available to Node: node tests/routine-results.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const { chromium } = require('playwright');
const script = fs.readFileSync('static/settings.js', 'utf8');
new vm.Script(script);
// The Routines section as modular-dash-core/src/settings.rs renders it for an admin.
const section = '<div data-settings data-admin="true" data-v="t"><select id="set-pick"><option value="routines">Routines</option></select>'
    + '<section data-sec="routines" id="set-routines"><select id="routine-kind"><option value="evening_recap">x</option></select><select id="routine-cadence"><option value="daily">Daily</option></select>'
    + '<select id="routine-weekday" disabled><option value="1">Monday</option></select><input id="routine-time" type="time" value="08:00"><button type="button" id="routine-add">Add</button>'
    + '<p id="routine-message"></p><ul id="routine-list"></ul><div id="routine-results" hidden tabindex="-1"></div></section></div><p data-save hidden></p>';
const run = (id, result) => ({ id, status: 'complete', finished_at: '2026-09-23T06:52:00Z', paragraphs: [result], result: { recent_news: id } });
(async () => {
    const browser = await chromium.launch({ headless: true, executablePath: process.env.TEST_BROWSER_EXECUTABLE });
    try {
        const page = await browser.newPage();
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        let mode = 'ok', running = false;
        const writes = [];
        await page.route('http://routine.test/**', route => {
            const req = route.request(), url = new URL(req.url());
            if (req.method() !== 'GET') writes.push(url.pathname);
            if (url.pathname.endsWith('/results')) return route.fulfill({ status: mode==='error'?404:200, json: mode==='error'?{error:'Routine not found.'}:{success:true,kind:'evening_recap',runs:mode==='empty'?[]:[running?{id:2,status:'running',paragraphs:[],result:null}:run(2,'Latest saved result'),run(1,'<img src=x onerror=alert(1)> Older saved result')]} });
            if (url.pathname.endsWith('/run')) { running=true; return route.fulfill({ status:202, json: { success:true,status:'running',run_id:2 } }); }
            if (url.pathname==='/api/routines') return route.fulfill({ json: { success:true,items:[{id:7,kind:'evening_recap',cadence:'daily',local_time:'20:00',enabled:true}] } });
            return route.fulfill({ contentType:'text/html',body:section+'<script>'+script+'</script>' });
        });
        await page.goto('http://routine.test/settings#routine-7-run-1');
        await page.waitForFunction(()=>document.querySelector('#routine-report')?.textContent.includes('Older saved result'));
        assert.equal(await page.locator('#routine-report img').count(),0);
        await page.locator('#routine-run-select').selectOption('2');
        assert.ok(page.url().endsWith('#routine-7-run-2'));
        assert.ok((await page.locator('#routine-report').textContent()).includes('Latest saved result'));
        await page.locator('[data-routine-action=view]').click();
        await page.waitForFunction(()=>document.querySelector('#routine-report')?.textContent.includes('Latest saved result'));
        assert.equal(writes.length,0);
        await page.locator('[data-routine-action=run]').click();
        await page.waitForFunction(()=>location.hash==='#routine-7-run-2');
        assert.deepEqual(writes,['/api/routines/7/run']);
        await page.getByText('Writing your report.',{exact:false}).waitFor();
        running=false;
        await page.getByText('Latest saved result',{exact:true}).waitFor();
        mode='empty';
        await page.locator('[data-routine-action=view]').click();
        await page.getByText('No saved results yet.',{exact:false}).waitFor();
        mode='error';
        await page.locator('[data-routine-action=view]').click();
        await page.getByText('Routine not found.',{exact:true}).waitFor();
        mode='ok';
        await page.locator('#routine-result-retry').click();
        await page.locator('#routine-run-select').waitFor();
        assert.deepEqual(errors,[]);
        console.log('Routine results: deep links, history, escaped output, manual runs, empty results and retry passed.');
    } finally { await browser.close(); }
})().catch(error=>{console.error(error);process.exitCode=1;});
