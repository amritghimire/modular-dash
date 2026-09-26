// NODE_PATH points to an installed Playwright package.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { chromium } = require('playwright');
const source = fs.readFileSync('static/app.js','utf8');
const renderer = source.slice(0, source.indexOf('// ModularDash Client-side'));
const shell = source.slice(source.indexOf('function initializeSharedShell()'), source.indexOf('window.openNewsReader'));
const id = '12345678-1234-1234-1234-123456789abc';
(async () => {
    const browser = await chromium.launch({headless:true, executablePath:process.env.TEST_BROWSER_EXECUTABLE});
    try {
        const page = await browser.newPage();
        const errors=[]; page.on('pageerror', e=>errors.push(e.message));
        let job=null, cancelFails=false;
        const body = `<button data-md-assistant-open>Assistant</button><button data-md-notifications>Notifications</button><span data-md-notification-count></span>
        <div data-md-notifications-overlay class="md-overlay" hidden><div data-md-notifications-list></div></div>
        <div data-md-assistant-overlay class="md-overlay" hidden><textarea data-md-assistant-input></textarea><button data-md-assistant-submit disabled>Ask</button><button data-md-research-submit disabled>Deep research</button><div data-md-assistant-output hidden></div><button data-md-overlay-close>Close</button></div>`;
        await page.route('http://research.test/**',route=>{
            const request=route.request(),url=new URL(request.url());
            if(url.pathname==='/api/notifications')return route.fulfill({json:{items:[],unread:0}});
            if(url.pathname==='/api/research') {
                if(request.method()==='POST') {job={id,question:request.postDataJSON().question,status:'running'};return route.fulfill({status:202,json:{success:true,id,status:'queued'}});}
                return route.fulfill({json:{items:job?[job]:[]}});
            }
            if(url.pathname.endsWith('/cancel')) {
                if(cancelFails)return route.fulfill({status:500,json:{error:'Could not cancel research.'}});
                job.status='cancelled';return route.fulfill({json:{success:true}});
            }
            if(url.pathname==='/api/research/'+id)return route.fulfill({json:{job}});
            return route.fulfill({contentType:'text/html',body:body+'<script>'+renderer+shell+'initializeSharedShell();</script>'});
        });
        await page.goto('http://research.test/settings');
        await page.getByRole('button',{name:'Assistant',exact:true}).click();
        await page.locator('textarea').fill('What happened to my portfolio?');
        await page.getByRole('button',{name:'Deep research'}).click();
        await page.getByText('Research is running.',{exact:false}).waitFor();
        await page.getByRole('button',{name:'Close',exact:true}).click();
        job.status='complete';job.report_markdown='# Findings\n\nPortfolio value is NPR 100,000.\n\n<img src=x onerror=alert(1)>\n\nhttps://example.com/evidence';
        await page.reload();
        await page.getByRole('button',{name:'Assistant',exact:true}).click();
        await page.getByText('Portfolio value is NPR 100,000.',{exact:true}).waitFor();
        assert.equal(await page.locator('[aria-label="Research reports"] img').count(),0);
        assert.equal(await page.getByRole('link',{name:'Download report'}).getAttribute('href'),'/api/research/'+id+'/download');
        job.status='failed';job.error_category='Report generation timed out. Try again.';
        await page.goto('http://research.test/settings#research-'+id);
        await page.getByText(job.error_category,{exact:true}).waitFor();
        await page.getByRole('button',{name:'Retry research'}).click();
        await page.getByRole('button',{name:'Cancel research'}).waitFor();
        cancelFails=true;
        await page.getByRole('button',{name:'Cancel research'}).click();
        await page.getByText('Could not cancel research.',{exact:true}).waitFor();
        cancelFails=false;
        await page.getByRole('button',{name:'Cancel research'}).click();
        await page.getByText('Research cancelled.',{exact:true}).waitFor();
        // A job finishing while the dialog remains open should render without a reload.
        await page.getByRole('button',{name:'Retry research'}).click();
        await page.getByRole('button',{name:'Cancel research'}).waitFor();
        job.status='complete';job.report_markdown='Live result after polling';
        await page.getByText('Live result after polling',{exact:true}).waitFor();
        assert.deepEqual(errors,[]);
        console.log('Research: completion polling, history after reload, report safety, deep links, failures, retry and cancellation passed.');
    } finally {await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1;});
