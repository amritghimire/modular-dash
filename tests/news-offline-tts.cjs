// Uses real Sherpa/Piper and Shruti WASM and Web Audio. Prepare assets before running.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const SAMPLE = 'नमस्कार, आजका मुख्य समाचारमा तपाईंलाई स्वागत छ। नेपालको आर्थिक अवस्था, शिक्षा, स्वास्थ्य र प्रविधिसम्बन्धी महत्त्वपूर्ण समाचारहरू आज हामी प्रस्तुत गर्दैछौँ।';
const ROOT = path.resolve(__dirname, '..');
async function run(browser) {
    const requests = [], errors = [];
    let assetsBlocked = false;
    const server = http.createServer((req, res) => {
        const url = new URL(req.url, 'http://localhost'); requests.push(url.pathname); if (process.env.TTS_DEBUG) console.log('request',url.pathname);
        if (url.pathname === '/') {
            res.setHeader('Content-Type','text/html; charset=utf-8');
            return res.end('<!doctype html><head><script src="/static/app.js"></script></head><body><button id="ne" onclick="openNewsReader(1,\'https://example.com/ne\')">Nepali</button><button id="long" onclick="openNewsReader(3,\'https://example.com/long\')">Long</button><button id="en" onclick="openNewsReader(2,\'https://example.com/en\')">English</button></body>');
        }
        if (assetsBlocked && url.pathname.startsWith('/static/tts/assets/')) return res.writeHead(503).end('Model network unavailable');
        if (url.pathname.startsWith('/api/')) {
            res.setHeader('Content-Type','application/json');
            return res.end(JSON.stringify(url.pathname.endsWith('/content') ? {
                title:url.pathname.includes('/2/') ? 'Latest news' : 'मुख्य समाचार',
                blocks:[{type:'paragraph',text:url.pathname.includes('/2/') ? 'Welcome to the news. Education and technology are improving across the country.' : url.pathname.includes('/3/') ? SAMPLE.repeat(200) : SAMPLE}]
            } : {success:true, items:[]}));
        }
        const target = path.resolve(ROOT, '.' + decodeURIComponent(url.pathname));
        if (!target.startsWith(ROOT + '/static/')) return res.writeHead(404).end();
        if (!fs.existsSync(target)) return res.writeHead(404).end();
        res.setHeader('Content-Type', target.endsWith('.js') ? 'application/javascript' : target.endsWith('.css') ? 'text/css' : target.endsWith('.wasm') ? 'application/wasm' : target.endsWith('.json') ? 'application/json' : 'application/octet-stream');
        res.setHeader('Content-Length', fs.statSync(target).size);
        const stream = fs.createReadStream(target); stream.on('error',()=>res.destroy()); stream.pipe(res);
    });
    await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
    const origin = 'http://127.0.0.1:' + server.address().port;
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.addInitScript(()=>{
        window.__synthRequests=[];
        const BrowserWorker=window.Worker;
        window.Worker=class extends BrowserWorker {
            postMessage(message,transfer) {if(message.type==='synthesize')window.__synthRequests.push(message);super.postMessage(message,transfer);}
        };
    });
    page.on('pageerror', error => errors.push(error.message));
    page.on('console', message => { if (['warning','error'].includes(message.type())) console.log('browser:', message.text()); });
    page.setDefaultTimeout(60000);
    try {
        await page.goto(origin);
        await page.locator('#ne').click();
        const listen = page.locator('[data-reader-listen]');
        await listen.waitFor({state:'visible'});
        assert.match(await listen.textContent(), /समाचार सुन्नुहोस्/);
        assert.equal(requests.filter(p=>p.startsWith('/static/tts/')).length,0, 'Opening an article must not load TTS code or models');
        await page.evaluate(() => {window.ticks=0;window.heartbeat=setInterval(()=>window.ticks++,10);});
        await listen.click();
        await page.waitForFunction(()=>['playing','error'].includes(readerSpeech.getState().state),null,{timeout:180000});
        assert.equal(await page.evaluate(()=>readerSpeech.getState().state),'playing',await listen.textContent());
        assert.equal(requests.filter(p=>p.endsWith('/ne.data')).length,1);
        assert.equal(requests.filter(p=>p.endsWith('/en.data')).length,0,'Nepali must not download the English model');
        assert.equal(requests.filter(p=>p.includes('/shruti-')).length,0,'The default Nepali voice must not download Shruti');
        assert.ok(await page.evaluate(()=>window.ticks)>5,'Main thread heartbeat continues during inference');
        assert.equal(await page.locator('[data-tts-speaker] option').count(),20);
        if (process.env.TTS_SCREENSHOT) {
            await page.setViewportSize({width:390,height:844});
            const width=await page.locator('[data-tts-controls]').evaluate(el=>el.getBoundingClientRect().width);
            assert.ok(width<=390);
            await page.screenshot({path:process.env.TTS_SCREENSHOT});
            await page.setViewportSize({width:1280,height:900});
        }
        await page.locator('[data-tts-toggle]').click();
        await page.waitForFunction(()=>readerSpeech.getState().state==='paused');
        for (const value of ['0.75','1','1.25','1.5','1.25']) await page.locator('[data-tts-speed]').selectOption(value);
        assert.equal(await page.evaluate(()=>JSON.parse(localStorage.getItem('mdOfflineTts')).speed),1.25);
        await page.locator('[data-tts-toggle]').click();
        await page.waitForFunction(()=>readerSpeech.getState().state==='playing');
        await page.locator('[data-tts-stop]').click();
        assert.equal(await page.evaluate(()=>readerSpeech.getState().state),'idle');
        await page.locator('[data-tts-speaker]').selectOption('1');
        assert.equal(await page.evaluate(()=>JSON.parse(localStorage.getItem('mdOfflineTts')).speaker),1);
        await page.locator('[data-reader-close]').click();
        await page.locator('#en').click(); await listen.waitFor({state:'visible'});
        await listen.click();
        await page.waitForFunction(()=>['playing','error'].includes(readerSpeech.getState().state),null,{timeout:180000});
        assert.equal(await page.evaluate(()=>readerSpeech.getState().state),'playing',await listen.textContent());
        assert.equal(requests.filter(p=>p.endsWith('/en.data')).length,1);
        await page.locator('[data-tts-stop]').click();
        if (process.env.TTS_DEBUG) console.log('Before reload caches:',await page.evaluate(async()=>Promise.all((await caches.keys()).map(async name=>({name,urls:(await (await caches.open(name)).keys()).map(r=>r.url)})))));
        // Reload and initialize a new worker with network access to model assets denied.
        await page.reload(); await page.locator('#ne').click(); await listen.waitFor({state:'visible'});
        assetsBlocked = true;
        const assetRequestsBefore = requests.filter(p=>p.startsWith('/static/tts/assets/') && !p.endsWith('/manifest.json')).length;
        await page.evaluate(()=>{window.cacheMessages=[];readerSpeech.subscribe(state=>window.cacheMessages.push(state.message));});
        await listen.click();
        await page.waitForFunction(()=>['playing','error'].includes(readerSpeech.getState().state),null,{timeout:180000});
        assert.equal(await page.evaluate(()=>readerSpeech.getState().state),'playing',await listen.textContent());
        await page.locator('[data-tts-stop]').click();
        assert.equal(requests.filter(p=>p.startsWith('/static/tts/assets/') && !p.endsWith('/manifest.json')).length,assetRequestsBefore,'Cached runtime and models must not be downloaded again');
        assert.ok(await page.evaluate(()=>window.cacheMessages.some(message=>message.includes('Loading saved voice'))));
        assetsBlocked = false;
        if (process.env.TTS_BACKGROUND_TEST) {
            await page.locator('[data-reader-background]').click();
            await page.waitForFunction(()=>['ready','error'].includes(readerSpeech.getState().state),null,{timeout:180000});
            assert.equal(await page.evaluate(()=>readerSpeech.getState().state),'ready');
            const media = page.locator('[data-background-player] audio');
            await media.evaluate(audio=>audio.readyState>=1 ? Promise.resolve() : new Promise(resolve=>audio.addEventListener('loadedmetadata',resolve,{once:true})));
            assert.ok(await media.evaluate(audio=>audio.duration)>5,'Complete background track has a real duration');
            assert.equal(await media.getAttribute('src').then(src=>src.startsWith('blob:')),true);
            const beforeBackgroundPlay = await page.evaluate(()=>window.__synthRequests.length);
            await listen.click(); await page.waitForFunction(()=>readerSpeech.getState().state==='playing');
            await page.waitForTimeout(200);
            assert.ok(await media.evaluate(audio=>audio.currentTime)>0);
            await page.locator('[data-tts-speed]').selectOption('1.5');
            assert.equal(await media.evaluate(audio=>audio.playbackRate),1.5);
            await listen.click(); await page.waitForFunction(()=>readerSpeech.getState().state==='paused');
            await media.evaluate(audio=>{audio.currentTime=1;});
            await listen.click(); await page.waitForFunction(()=>readerSpeech.getState().state==='playing');
            assert.equal(await page.evaluate(()=>window.__synthRequests.length),beforeBackgroundPlay,'Prepared playback performs no synthesis');
            await page.locator('[data-tts-stop]').click();
            assert.equal(await page.locator('[data-background-player]').count(),0);
        }
        if (process.env.TTS_BATCH_TEST) {
            await page.evaluate(() => {
                readerSpeech.stop(true);
                const entries = Array.from({length:45},(_,i)=>({storyId:i,text:'News story ' + (i+1) + '.',language:'en'}));
                return readerSpeech.toggle(document.querySelector('[data-reader-listen]'),entries,{background:true,batchSize:20});
            });
            const media = page.locator('[data-background-player] audio');
            await page.waitForFunction(()=>readerSpeech.getState().state==='ready');
            assert.match(await listen.textContent(),/Stories 1–20/);
            await page.waitForFunction(()=>document.querySelector('[data-background-player] p').textContent.includes('Stories 21–40 ready next'));
            assert.equal(await page.evaluate(()=>window.__synthRequests.some(message=>message.text.includes('News story 41'))),false,'Only the next batch is prepared ahead');
            await listen.click();
            for (const nextRange of ['Stories 41–45 ready next',null]) {
                const previousSrc = await media.getAttribute('src');
                await media.evaluate(audio=>{audio.currentTime=audio.duration-0.05;});
                await page.waitForFunction(previous=>document.querySelector('[data-background-player] audio')?.src!==previous,previousSrc);
                await page.waitForFunction(()=>readerSpeech.getState().state==='playing');
                if(nextRange) await page.waitForFunction(text=>document.querySelector('[data-background-player] p').textContent.includes(text),nextRange);
            }
            await page.waitForFunction(()=>{const audio=document.querySelector('[data-background-player] audio');return audio.readyState>=3 && !audio.paused && audio.currentSrc===audio.src;});
            await media.evaluate(audio=>{audio.currentTime=audio.duration-0.05;});
            await page.waitForFunction(()=>readerSpeech.getState().state==='idle');
            assert.equal(await page.locator('[data-background-player]').count(),0);
            assert.deepEqual(errors,[]);
            console.log('Real 20/20/5-story playback, single-next-batch preparation, automatic transitions and final cleanup passed.');
        }
        if (process.env.TTS_CACHE_ONLY) { console.log('Real bilingual synthesis, cache reuse' + (process.env.TTS_BACKGROUND_TEST ? ', complete background WAV playback, pause/resume, seeking, speed, and cleanup' : '') + ' passed.'); return; }
        await page.locator('[data-reader-close]').click(); await page.locator('#long').click(); await listen.waitFor({state:'visible'});
        const beforeLong=await page.evaluate(()=>{window.ticks=0;window.heartbeat=setInterval(()=>window.ticks++,10);return window.__synthRequests.length;});
        await listen.click(); await page.waitForFunction(()=>['playing','error'].includes(readerSpeech.getState().state),null,{timeout:180000});
        assert.equal(await page.evaluate(()=>readerSpeech.getState().state),'playing');
        assert.ok(await page.evaluate(()=>window.ticks)>0);
        assert.ok(await page.evaluate(()=>window.__synthRequests.length)-beforeLong<=2,'At most one chunk is buffered ahead');
        await page.locator('[data-tts-stop]').click();
        const stopped=await page.evaluate(()=>window.__synthRequests.length);await page.waitForTimeout(100);
        assert.equal(await page.evaluate(()=>window.__synthRequests.length),stopped);
        // Validate all exposed speakers, both models and model switching with actual PCM.
        const result = await page.evaluate(async sample => {
            const {handleCacheRequest}=await import('/static/tts/storage.js');
            const worker = new Worker('/static/tts/worker.js');
            const pending = new Map();
            const send = (id,message) => new Promise((resolve,reject)=>{
                const timer=setTimeout(()=>reject(Error('Worker test timed out')),180000);
                pending.set(id,{resolve:data=>{clearTimeout(timer);resolve(data);},reject:error=>{clearTimeout(timer);reject(error);}});
                worker.postMessage(message);
            });
            worker.onerror=event=>{for(const p of pending.values())p.reject(Error(event.message));};
            worker.onmessage=({data})=>{
                if(data.type==='cache-request'){handleCacheRequest(worker,data);return;}
                if(data.type==='progress')return;
                const id=data.type==='ready'?'init':data.id;
                if(data.type==='error'){for(const p of pending.values())p.reject(Error(data.message));return;}
                pending.get(id)?.resolve(data);pending.delete(id);
            };
            try {
                const ready=await send('init',{type:'init',language:'ne'}), results=[];
                for(const sid of [0,17,18,19]) {
                    const start=performance.now();
                    const audio=await send(sid,{type:'synthesize',id:sid,language:'ne',speaker:sid,text:sid===0?sample:'नमस्कार, नेपालको मुख्य समाचार।'});
                    results.push({speaker:sid,language:audio.language,sampleRate:audio.sampleRate,samples:audio.samples.length,finite:audio.samples.every(Number.isFinite),peak:audio.samples.reduce((p,n)=>Math.max(p,Math.abs(n)),0),ms:Math.round(performance.now()-start)});
                }
                const en=await send(20,{type:'synthesize',id:20,language:'en',speaker:0,text:'Welcome to the news. Education and health are improving.'});
                results.push({speaker:0,language:en.language,sampleRate:en.sampleRate,samples:en.samples.length,finite:en.samples.every(Number.isFinite),peak:en.samples.reduce((p,n)=>Math.max(p,Math.abs(n)),0)});
                const back=await send(21,{type:'synthesize',id:21,language:'ne',speaker:18,text:'नेपालको समाचार।'});
                const mod=await import('/static/tts/text.js');
                return {version:ready.version,results,switchedBack:back.sampleRate,mixed:mod.textChunks('नेपालको आर्थिक अवस्था र स्वास्थ्यसम्बन्धी education समाचार।')};
            } finally {worker.terminate();}
        },SAMPLE);
        for (const audio of result.results) {
            assert.ok(audio.samples>1000);assert.equal(audio.finite,true);assert.ok(audio.peak>0.001);
            assert.equal(audio.sampleRate,audio.language==='en'?22050:audio.speaker>=18?24000:16000);
        }
        assert.equal(result.switchedBack,24000);
        assert.deepEqual(result.mixed.map(c=>c.language),['ne']);
        assert.deepEqual(errors,[]);
        const status = await page.evaluate(async()=>{const prefs=await import('/static/tts/preferences.js');const before=await prefs.cacheStatus();const keys=await Promise.all((await caches.keys()).map(async name=>({name,urls:(await (await caches.open(name)).keys()).map(r=>r.url)})));await caches.open('unrelated-test-cache');await prefs.clearCache();const after=await prefs.cacheStatus();return {before,after,keys,other:await caches.has('unrelated-test-cache')};});
        if (!status.before.nepali || !status.before.english) console.log('Cache diagnostic:',JSON.stringify(status));
        assert.equal(status.before.nepali,true);assert.equal(status.before.english,true);assert.equal(status.after.nepali,false);assert.equal(status.after.english,false);assert.equal(status.other,true);
        // A separate empty browser profile starts English without fetching Nepali.
        const englishContext=await browser.newContext();
        try {
            const english=await englishContext.newPage(); await english.goto(origin); await english.locator('#en').click();
            const neBefore=requests.filter(p=>p.endsWith('/ne.data')).length;
            await english.locator('[data-reader-listen]').click();
            await english.waitForFunction(()=>['playing','error'].includes(readerSpeech.getState().state),null,{timeout:180000});
            assert.equal(await english.evaluate(()=>readerSpeech.getState().state),'playing');
            assert.equal(requests.filter(p=>p.endsWith('/ne.data')).length,neBefore);
            await english.locator('[data-tts-stop]').click();
        } finally {await englishContext.close();}
        console.log(JSON.stringify({browser:browser.browserType().name(),...result},null,2));
        return result;
    } catch (error) {
        console.log('Failure state:',await page.evaluate(()=>{const audio=document.querySelector('[data-background-player] audio');return {state:window.readerSpeech?.getState().state,audio:audio&&{time:audio.currentTime,duration:audio.duration,paused:audio.paused,ended:audio.ended,readyState:audio.readyState},label:document.querySelector('[data-background-player] p')?.textContent};}).catch(()=>null));
        throw error;
    } finally {await context.close(); server.closeAllConnections(); await new Promise(resolve=>server.close(resolve));}
}
module.exports={run};
if(require.main===module) {
    (async()=>{
        const {chromium,webkit,firefox}=require('playwright');
        const kind=process.env.TTS_BROWSER||'chromium';
        const browser=await ({chromium,webkit,firefox}[kind]).launch({headless:true,...(process.env.NEWS_BROWSER_EXECUTABLE?{executablePath:process.env.NEWS_BROWSER_EXECUTABLE}:{})});
        try{await run(browser);}finally{await browser.close();}
    })().catch(error=>{console.error(error);process.exitCode=1;});
}
