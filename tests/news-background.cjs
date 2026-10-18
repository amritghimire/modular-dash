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
    console.log('WAV duration, resampling, clipping, and background preparation cancellation passed.');
})().catch(error=>{console.error(error);process.exitCode=1;});
