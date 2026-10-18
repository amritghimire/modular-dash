// IndexedDB stores each public asset once. Cache Storage is a fallback when IndexedDB is unavailable.
// Asynchronous storage runs in the page; hashing, phonemization and inference stay in the worker.
let databasePromise;
let persistenceRequested;
// Ask only when Listen is used. Browsers may decline without preventing caching.
export function requestPersistentStorage() {
    persistenceRequested ||= (async () => {
        try {
            if (await navigator.storage?.persisted?.()) return true;
            return Boolean(await navigator.storage?.persist?.());
        } catch (_) { return false; }
    })();
    return persistenceRequested;
}
function database() {
    if (!globalThis.indexedDB) return Promise.reject(new Error('IndexedDB unavailable'));
    databasePromise ||= new Promise((resolve, reject) => {
        const request = indexedDB.open('nepal-glance-tts-v1', 1);
        request.onupgradeneeded = () => {
            request.result.createObjectStore('assets');
            request.result.createObjectStore('info');
        };
        request.onerror = () => reject(request.error);
        request.onblocked = () => reject(new Error('Speech storage is blocked'));
        request.onsuccess = () => {
            const db = request.result;
            db.onversionchange = () => { db.close(); databasePromise = null; };
            resolve(db);
        };
    }).catch(error => { databasePromise = null; throw error; });
    return databasePromise;
}
async function read(key) {
    const db = await database();
    return new Promise((resolve, reject) => {
        const transaction = db.transaction('assets','readonly');
        const request = transaction.objectStore('assets').get(key);
        transaction.oncomplete = () => resolve(request.result || null);
        transaction.onerror = transaction.onabort = () => reject(transaction.error || new Error('Could not read speech storage'));
    });
}
async function write(key, buffer, info) {
    const db = await database();
    return new Promise((resolve, reject) => {
        const transaction = db.transaction(['assets','info'],'readwrite');
        transaction.objectStore('assets').put(buffer, key);
        transaction.objectStore('info').put(info, key);
        transaction.oncomplete = resolve;
        transaction.onerror = transaction.onabort = () => reject(transaction.error || new Error('Could not save speech storage'));
    });
}
async function remove(key) {
    const db = await database();
    return new Promise((resolve, reject) => {
        const transaction = db.transaction(['assets','info'],'readwrite');
        transaction.objectStore('assets').delete(key); transaction.objectStore('info').delete(key);
        transaction.oncomplete = resolve;
        transaction.onerror = transaction.onabort = () => reject(transaction.error || new Error('Could not remove speech storage'));
    });
}
export async function storageInfo() {
    let available = false, entries = [];
    try {
        const db = await database();
        entries = await new Promise((resolve,reject) => {
            const transaction=db.transaction('info','readonly');
            const request=transaction.objectStore('info').getAll();
            transaction.oncomplete=()=>resolve(request.result);
            transaction.onerror=transaction.onabort=()=>reject(transaction.error);
        });
        available = true;
    } catch (_) {}
    if ('caches' in globalThis) {
        try {
            for (const name of (await caches.keys()).filter(name=>name.startsWith('news-tts-'))) {
                const cache=await caches.open(name);
                for (const request of await cache.keys()) {
                    if (entries.some(entry=>entry.url===request.url)) continue;
                    const response=await cache.match(request);
                    entries.push({url:request.url,bytes:Number(response?.headers.get('Content-Length'))||0});
                }
            }
            available = true;
        } catch (_) {}
    }
    let persistent = false;
    try { persistent = Boolean(await navigator.storage?.persisted?.()); } catch (_) {}
    return {available,entries,persistent};
}
export async function clearStorage() {
    let failure;
    try {
        const db = await database();
        await new Promise((resolve,reject)=>{
            const transaction=db.transaction(['assets','info'],'readwrite');
            transaction.objectStore('assets').clear();transaction.objectStore('info').clear();
            transaction.oncomplete=resolve;transaction.onerror=transaction.onabort=()=>reject(transaction.error);
        });
    } catch (error) { failure=error; }
    if ('caches' in globalThis) {
        for (const name of await caches.keys()) if (name.startsWith('news-tts-')) await caches.delete(name);
    } else if (failure) throw failure;
}
export async function handleCacheRequest(worker, request) {
    let buffer=request.buffer||null, error;
    try {
        if (!/^news-tts-[A-Za-z0-9._-]+$/.test(request.cacheName)) throw new Error('Invalid speech cache');
        const url=new URL(request.url);
        if (url.origin!==location.origin || !url.pathname.startsWith('/static/tts/assets/')) throw new Error('Invalid speech asset');
        const key=request.cacheName+'/'+url.href;
        if (request.operation==='read') {
            try { buffer=await read(key); } catch (_) {}
            if (!buffer && 'caches' in globalThis && await caches.has(request.cacheName)) {
                const response=await (await caches.open(request.cacheName)).match(url.href);
                buffer=response?await response.arrayBuffer():null;
            }
        } else if (request.operation==='write') {
            try { await write(key,buffer,{url:url.href,bytes:buffer.byteLength,cacheName:request.cacheName}); }
            catch (_) {
                const cache=await caches.open(request.cacheName);
                await cache.put(url.href,new Response(new Blob([buffer]),{headers:{'Content-Length':String(buffer.byteLength)}}));
            }
        } else if (request.operation==='delete') {
            try { await remove(key); } catch (_) {}
            if ('caches' in globalThis && await caches.has(request.cacheName)) await (await caches.open(request.cacheName)).delete(url.href);
        } else throw new Error('Unknown cache operation');
    } catch (failure) { error=failure.message||'Persistent speech storage unavailable'; }
    try {worker.postMessage({type:'cache-result',requestId:request.requestId,buffer,error},buffer?[buffer]:[]);}
    catch (_) { /* Stop may have terminated this worker during a storage operation. */ }
}
