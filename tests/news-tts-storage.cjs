// Verify browser-profile persistence and service-worker updates without running inference.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const http = require('node:http');
const {chromium} = require('playwright');
const root = path.resolve(__dirname, '..');
(async () => {
    let version = 'storage-test-1', context;
    const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'news-tts-storage-'));
    const sw = fs.readFileSync(path.join(root, 'modular-dash-core/src/pwa.rs'), 'utf8').match(/const SERVICE_WORKER: &str = r#"([\s\S]*?)"#;/)[1];
    const server = http.createServer((req,res) => {
        if (req.url === '/sw.js') {
            res.setHeader('Content-Type','application/javascript'); res.setHeader('Cache-Control','no-store');
            return res.end(sw.replace('__VERSION__',version));
        }
        if (req.url.startsWith('/static/tts/') && !req.url.includes('/assets/')) {
            res.setHeader('Content-Type','application/javascript');
            return res.end(fs.readFileSync(path.join(root,new URL(req.url,'http://localhost').pathname)));
        }
        res.setHeader('Content-Type','text/html'); res.end('<!doctype html><title>Storage test</title>');
    });
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const origin = 'http://127.0.0.1:'+server.address().port;
    const launch = () => chromium.launchPersistentContext(profile,{headless:true,executablePath:process.env.NEWS_BROWSER_EXECUTABLE});
    try {
        context = await launch(); let page = await context.newPage(); await page.goto(origin);
        await page.evaluate(async () => {
            await navigator.serviceWorker.register('/sw.js'); await navigator.serviceWorker.ready;
            const {handleCacheRequest,requestPersistentStorage} = await import('/static/tts/storage.js');
            await requestPersistentStorage();
            const saved = await new Promise(resolve=>handleCacheRequest({postMessage:resolve},{operation:'write',requestId:1,cacheName:'news-tts-test',url:location.origin+'/static/tts/assets/test/ne.data',buffer:new Uint8Array([1,2,3,4]).buffer}));
            if(saved.error) throw Error(saved.error);
            const cache = await caches.open('news-tts-fallback-test');
            await cache.put('/static/tts/assets/test/en.data',new Response(new Uint8Array([5,6]),{headers:{'Content-Length':'2'}}));
        });
        await context.close(); context = await launch(); page = await context.newPage(); await page.goto(origin);
        version = 'storage-test-2';
        await page.evaluate(async () => {const registration=await navigator.serviceWorker.ready; await registration.update();});
        await page.waitForFunction(async()=> (await caches.keys()).includes('nepal-glance-storage-test-2'));
        const result = await page.evaluate(async () => {
            const {handleCacheRequest,storageInfo} = await import('/static/tts/storage.js');
            const read = file => new Promise(resolve=>handleCacheRequest({postMessage:resolve},{operation:'read',requestId:2,cacheName:file==='ne.data'?'news-tts-test':'news-tts-fallback-test',url:location.origin+'/static/tts/assets/test/'+file}));
            return {ne:Array.from(new Uint8Array((await read('ne.data')).buffer)),en:Array.from(new Uint8Array((await read('en.data')).buffer)),info:await storageInfo()};
        });
        assert.deepEqual(result.ne,[1,2,3,4]); assert.deepEqual(result.en,[5,6]);
        assert.equal(result.info.available,true); assert.equal(result.info.entries.length,2);
        assert.equal(typeof result.info.persistent,'boolean');
        console.log('TTS IndexedDB and fallback caches survive browser restart and service-worker update.');
    } finally {
        await context?.close(); server.closeAllConnections(); await new Promise(resolve=>server.close(resolve));
        fs.rmSync(profile,{recursive:true,force:true});
    }
})().catch(error=>{console.error(error);process.exitCode=1;});
