const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const handlers = fs.readFileSync('modular-dash-core/src/handlers.rs','utf8');
const start = handlers.indexOf('        let unreadAudioVersion');
const code = handlers.slice(start, handlers.indexOf('        function filterBar()',start));
function fixture(respond) {
    let snapshot={target:null,state:'idle',message:''};
    const calls=[],requests=[],listeners=[],buttons={'listen-unread':{},'stop-unread':{}};
    const speech={available:true,getState:()=>snapshot,subscribe:fn=>listeners.push(fn),stop(){snapshot={...snapshot,state:'idle',message:''};listeners.forEach(fn=>fn(snapshot));},async toggle(target,texts,options){assert.equal(options?.batchSize,20);assert.equal(options?.background,true);calls.push(JSON.parse(JSON.stringify(texts)));snapshot={target,state:'playing',message:''};listeners.forEach(fn=>fn(snapshot));}};
    const context={window:{readerSpeech:speech,addEventListener(){}},document:{getElementById:id=>buttons[id]},URLSearchParams,AbortController,
        newsParams:()=>new URLSearchParams('status=all&sort=latest&window=all&source=test&q=news'),
        fetch:async(url,options)=>{const parsed=new URL(url,'http://test');requests.push(parsed);return respond(parsed,options);}};
    vm.createContext(context);vm.runInContext(code,context);
    return {context,calls,requests,buttons};
}
const json=data=>({ok:true,json:async()=>data});
(async()=>{
    const f=fixture(async url=>{
        assert.equal(url.searchParams.get('status'),'unread');assert.equal(url.searchParams.get('sort'),'top');
        assert.equal(url.searchParams.get('source'),'test');assert.equal(url.searchParams.get('q'),'news');assert.equal(url.searchParams.get('window'),'all');
        if(url.pathname.endsWith('/topics'))return json({topics:[{key:'economy',label:'Economy'},{key:'sports',label:'Sports'}]});
        const section=url.searchParams.get('section'),offset=url.searchParams.get('offset');
        if(section==='economy'&&offset==='0')return json({items:[{id:1,source_name:'A',title:'Highest ranked',excerpt:'First'}],has_more:true});
        if(section==='economy') {assert.equal(offset,'1');return json({items:[{id:1,title:'Duplicate'},{id:2,source_key:'B',title:'Lower ranked',excerpt:'Second'},{id:4,source_name:'Nepali Source',title:'नेपालको आर्थिक समाचार',excerpt:'आज आर्थिक विकास र स्वास्थ्यबारे मुख्य समाचार।'}],has_more:false});}
        assert.equal(section,'sports');assert.equal(offset,'0');return json({items:[{id:3,source_name:'नेपाली स्रोत',title:'खेल समाचार',excerpt:'नेपालको खेल।'}],has_more:false});
    });
    await f.context.listenUnread();
    assert.deepEqual(f.calls,[[{text:'Economy',language:'ne',kind:'section'},{storyId:4,text:'Nepali Source. नेपालको आर्थिक समाचार. आज आर्थिक विकास र स्वास्थ्यबारे मुख्य समाचार।',language:'ne'},{text:'Sports',language:'ne',kind:'section'},{storyId:3,text:'नेपाली स्रोत. खेल समाचार. नेपालको खेल।',language:'ne'},{text:'Economy',language:'en',kind:'section'},{storyId:1,text:'A. Highest ranked. First',language:'en'},{storyId:2,text:'B. Lower ranked. Second',language:'en'}]]);
    assert.equal(f.requests.length,4);
    let release,signal;
    const canceled=fixture((url,options)=>{signal=options.signal;return new Promise(resolve=>release=resolve);});
    const waiting=canceled.context.listenUnread();canceled.context.stopUnreadAudio();assert.equal(signal.aborted,true);
    release(json({topics:[{key:'economy'}]}));await waiting;assert.equal(canceled.calls.length,0);
    const failed=fixture(async url=>url.pathname.endsWith('/topics')?json({topics:[{key:'economy',label:'Economy'}]}):{ok:false});
    await failed.context.listenUnread();assert.equal(failed.calls.length,0);assert.match(failed.buttons['listen-unread'].textContent,/Try again/);
    const empty=fixture(async()=>json({topics:[]}));await empty.context.listenUnread();assert.equal(empty.calls.length,0);assert.match(empty.buttons['listen-unread'].textContent,/No unread/);
    console.log('Unread section grouping, Top rank order, pagination, source transcript, filters, cancellation, failure, and empty state passed.');
})().catch(error=>{console.error(error);process.exitCode=1;});
