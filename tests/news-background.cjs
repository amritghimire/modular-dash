const assert = require('node:assert/strict');
const path = require('node:path');
const {pathToFileURL} = require('node:url');
const moduleUrl = name => pathToFileURL(path.resolve(__dirname,'../static/tts/'+name));
(async () => {
    const {pcm16,waveHeader,BACKGROUND_RATE} = await import(moduleUrl('background.js'));
    for (const sampleRate of [16000,22050]) {
        const samples = Float32Array.from({length:sampleRate},()=>0.5);
        const bytes = pcm16(samples,sampleRate), view = new DataView(bytes);
        assert.equal(bytes.byteLength,BACKGROUND_RATE*2);
        assert.equal(view.getInt16(0,true),16384);
        assert.equal(view.getInt16(bytes.byteLength-2,true),16384);
        const header = waveHeader(bytes.byteLength), fields = new DataView(header);
        assert.equal(new TextDecoder().decode(header.slice(0,4)),'RIFF');
        assert.equal(fields.getUint32(4,true),bytes.byteLength+36);
        assert.equal(fields.getUint32(24,true),22050);
        assert.equal(fields.getUint32(40,true),bytes.byteLength);
    }
    const clipped = new DataView(pcm16(new Float32Array([-2,2]),22050));
    assert.equal(clipped.getInt16(0,true),-32768);assert.equal(clipped.getInt16(2,true),32767);
    global.window = {addEventListener(){},removeEventListener(){}};
    global.localStorage = {getItem:()=>null};
    const {NewsPlayer} = await import(moduleUrl('player.js'));
    const states = [], player = new NewsPlayer({suspend:async()=>{},resume:async()=>{}}, state=>states.push(state.state));
    player.ready = true;
    let complete;
    player.generate = () => new Promise(resolve=>{complete=resolve;});
    const running = player.toggle({},'नेपालको आर्थिक समाचार।',{background:true});
    while (!complete) await Promise.resolve();
    player.stop(true);
    complete({samples:new Float32Array(16000),sampleRate:16000});
    await running;
    assert.equal(player.backgroundTrack,null);
    assert.equal(player.state,'idle');
    player.dispose();
    const {storyBatches,packedChunks} = await import(moduleUrl('text.js'));
    const entries = [{kind:'section',text:'Section',language:'ne'}, ...Array.from({length:45},(_,id)=>({storyId:id,text:'Story '+id,language:id<30?'ne':'en'}))];
    const batches = storyBatches(entries);
    assert.deepEqual(batches.map(batch=>[batch.start,batch.end]),[[1,20],[21,40],[41,45]]);
    assert.deepEqual(batches.flatMap(batch=>batch.entries.filter(entry=>entry.storyId!=null).map(entry=>entry.storyId)),Array.from({length:45},(_,id)=>id));
    assert.ok(batches.every(batch=>batch.entries[0].kind==='section'));
    assert.deepEqual(storyBatches(entries,20,[3,6,12]).map(batch=>[batch.start,batch.end]),[[1,3],[4,9],[10,21],[22,41],[42,45]]);
    const packed = packedChunks([{text:'First. Second. Third.',language:'en'},{text:'नेपालको समाचार।',language:'ne'}],480);
    assert.equal(packed.length,2);assert.equal(packed[0].text,'First. Second. Third.');
    const {BatchPlaylist} = await import(moduleUrl('background.js'));
    const prepared=[],statesSeen=[],loaded=[];
    let finished=false, valid=true, releaseNext;
    const fake = {audio:{playbackRate:1,onplay:null},setMessage(){},load(parts){loaded.push(parts[0]);},async play(){statesSeen.push('playing');}};
    const playlist = new BatchPlaylist(batches,async(batch,index)=>{
        prepared.push(index);
        if(index===1) await new Promise(resolve=>{releaseNext=resolve;});
        return {parts:[index],bytes:2};
    },()=>fake,(state)=>statesSeen.push(state),()=>{finished=true;},()=>valid);
    await playlist.start();
    assert.deepEqual(prepared,[0,1]); // Third batch must wait for the first to finish playing.
    const advancing=playlist.advance();assert.equal(finished,false);
    releaseNext();await advancing;
    assert.deepEqual(loaded,[1]);assert.deepEqual(prepared,[0,1,2]);
    await playlist.advance();assert.deepEqual(loaded,[1,2]);
    await playlist.advance();assert.equal(finished,true);
    playlist.dispose();valid=false;
    let attempts = 0, stopped = false;
    const retryTrack = {audio:{playbackRate:1},setMessage(){},load(){},async play(){}};
    const retry = new BatchPlaylist(batches.slice(0,2),async(_batch,index)=>{
        if(index===1 && attempts++===0) throw Error('Temporary failure');
        return {parts:[],bytes:0};
    },()=>retryTrack,()=>{},()=>{stopped=true;},()=>true);
    await retry.start();await retry.advance();
    assert.equal(retry.waiting,true);assert.equal(retry.index,0);
    await retry.advance();assert.equal(retry.index,1);assert.equal(retry.waiting,false);
    await retry.advance();assert.equal(stopped,true);retry.dispose();
    let releaseCanceled, replacementLoads=0;
    const cancelTrack = {audio:{playbackRate:1},setMessage(){},load(){replacementLoads++;},async play(){}};
    const canceled = new BatchPlaylist(batches,async(_batch,index)=>{
        if(index===1) await new Promise(resolve=>{releaseCanceled=resolve;});
        return {parts:[],bytes:0};
    },()=>cancelTrack,()=>{},()=>{},()=>true);
    await canceled.start();const advancingCanceled=canceled.advance();canceled.dispose();releaseCanceled();await advancingCanceled;
    assert.equal(replacementLoads,0);

    console.log('WAV conversion, cancellation, exact 20-story batches, bounded prefetch, ordered transitions and completion passed.');
})().catch(error=>{console.error(error);process.exitCode=1;});
