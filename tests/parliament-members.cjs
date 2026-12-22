// Run with Playwright available to Node: node tests/parliament-members.cjs
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { chromium } = require('playwright');
const script = fs.readFileSync('static/parliament.js','utf8');
const css = fs.readFileSync('static/glance.css','utf8');
const portal = 'https://digital.parliament.gov.np/members/';
const person = {english:'Test Member',nepali:'परीक्षण सदस्य',district:'Nuwakot',party:'Test Party',image:null,portal_url:portal+'test'};
const base = {post:null,house_attended:63,house_total:71,house_median:83,committee_attended:18,committee_total:22,speeches:[],committees:[],source_url:portal+'test',fetched_at:'2026-12-22T06:00:00Z',stale:false};
const speech = n => ({sitting:'प्रतिनिधि सभा - २०८३ आश्विन १२ गते',subject:'विषय '+n,url:n===1?null:'https://hr.parliament.gov.np/v'+n+'.mp4'});
const cards = {
    full:{...base,speeches:Array.from({length:12},(_,i)=>speech(i+1)),committees:[{title:'अर्थ समिति',role:'सभापति'},{title:'<b>x</b>',role:null}]},
    minister:{...base,post:'मन्त्री · अर्थ मन्त्रालय',committee_attended:null,committee_total:null},
    speaker:{...base,post:'सभामुख',committee_attended:0,committee_total:0,speeches:[speech(2)]},
    unread:{...base,committee_attended:null,committee_total:null,speeches:null,committees:null,house_median:null},
    zero:{...base,house_attended:0,stale:true},
    missing:null,
};
(async()=>{
    const browser = await chromium.launch({headless:true,executablePath:process.env.TEST_BROWSER_EXECUTABLE});
    try {
        const page = await browser.newPage({viewport:{width:390,height:844}});
        const errors = [];
        page.on('pageerror', error=>errors.push(error.message));
        await page.route('http://parliament.test/**',route=>{
            const url = new URL(route.request().url());
            const p = url.pathname;
            if(p==='/api/parliament/mp') {
                const id = url.searchParams.get('id');
                if(id==='broken') return route.fulfill({status:500,body:''});
                return route.fulfill({json:id in cards?{member:person,record:cards[id]}:{member:null}});
            }
            if(p==='/api/parliament/members') return route.fulfill({json:{total:4,parties:['Test Party'],districts:['Nuwakot'],members:[
                {id:1,...person,english:'Aarati',house_attended:63,house_total:71,post:null},
                {id:2,...person,english:'Bimal',house_attended:0,house_total:71,post:'मन्त्री · गृह मन्त्रालय'},
                {id:3,...person,english:'Chandra',house_attended:null,house_total:null,post:null},
                {id:4,...person,english:'Dipa',house_attended:0,house_total:0,post:null}]}});
            if(p.endsWith('parliament-live')) return route.fulfill({body:''});
            if(p.endsWith('/meetings')) return route.fulfill({json:{meetings:[]}});
            if(p.endsWith('/bills')) return route.fulfill({json:{bills:[]}});
            if(p.endsWith('/parliament.js')) return route.fulfill({contentType:'text/javascript; charset=utf-8',body:script});
            if(p.endsWith('/glance.css')) return route.fulfill({contentType:'text/css; charset=utf-8',body:css});
            return route.fulfill({contentType:'text/html; charset=utf-8',body:'<!doctype html><meta name="viewport" content="width=device-width"><link rel="stylesheet" href="/static/glance.css"><div role="tablist"><button type="button" role="tab" data-parl-tab="members">Members</button></div><div id="view" data-icons="/static/icons.svg"></div><script src="/static/parliament.js"></script>'});
        });
        const open = async (id, wait='.g-values') => {
            await page.goto('http://parliament.test/parliament?mp='+id);
            await page.locator('#view '+wait).first().waitFor();
            return (await page.locator('#view').innerText()).replace(/\s+/g,' ');
        };
        const tiles = async () => (await page.locator('.g-value').allInnerTexts()).map(t=>t.replace(/\s+/g,' '));

        let text = await open('full');
        let [house, committee, speeches] = await tiles();
        assert.match(house, /63 of 71 89% · House median 83%/);
        assert.match(committee, /18 of 22 .*isn’t compared/);
        assert.match(speeches, /12 listed on the portal/);
        assert.match(text, /read 22 Dec 2026/);
        assert.match(text, /gives no reasons for absence/);
        assert.match(text, /Chair/);
        assert.equal(await page.locator('#view b',{hasText:/^x$/}).count(),0,'portal text is escaped');
        assert.equal(await page.getByRole('link',{name:'Open the source'}).getAttribute('href'),portal+'test');
        assert.equal(await page.locator('.g-list a',{hasText:'Watch'}).count(),11,'a speech without a video has no link');
        assert.match(text, /Earlier speeches \(2\)/);
        assert.doesNotMatch(text, /score|percentile|out of date/i);
        assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'no sideways scroll on a phone');

        text = await open('minister');
        [house, committee, speeches] = await tiles();
        assert.match(house, /63 of 71 89% · not compared/);
        assert.match(committee, /— The portal doesn’t report this for ministers/);
        assert.match(speeches, /— None listed on the portal/);
        assert.match(text, /Minister · अर्थ मन्त्रालय/);

        text = await open('speaker');
        [house, committee, speeches] = await tiles();
        assert.match(text, /Speaker/);
        assert.doesNotMatch(house, /median/);
        assert.match(committee, /— No committee meetings recorded/);
        assert.match(speeches, /including presiding/);

        await open('unread');
        [house, committee, speeches] = await tiles();
        assert.doesNotMatch(house, /median/);
        assert.match(committee, /— Not available/);
        assert.match(speeches, /— Not available/);

        text = await open('zero');
        assert.match((await tiles())[0], /0 of 71 0%/,'a real zero stays a zero');
        assert.match(text, /may be out of date/);

        text = await open('missing','.g-state.empty');
        assert.match(text, /not available here yet/);
        assert.doesNotMatch(text, /\b0\b|%/);
        assert.match(await open('nobody','.g-state.empty'), /isn’t in the saved list/);
        assert.match(await open('broken','.g-state.error'), /Couldn’t load this member/);

        await page.goto('http://parliament.test/parliament?tab=members');
        await page.locator('#mbody tr').first().waitFor();
        const rows = (await page.locator('#mbody tr').allInnerTexts()).map(t=>t.replace(/\s+/g,' '));
        assert.match(rows[0], /Aarati.*63 of 71/);
        assert.match(rows[1], /Bimal.*Minister.*0 of 71/);
        assert.match(rows[2], /Chandra.*Not available/);
        assert.match(rows[3], /Dipa.*None recorded/);
        assert.deepEqual(errors,[]);
        console.log('Parliament members: report card, missing-data cases and member list passed.');
    } finally {await browser.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});
