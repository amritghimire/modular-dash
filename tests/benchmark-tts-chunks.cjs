// Real local inference, repeated runs; no synthetic timings or synthesis endpoint.
const fs=require('node:fs'),path=require('node:path'),http=require('node:http');
const {chromium,webkit}=require('playwright');
const root=path.resolve(__dirname,'..');
(async()=>{
 const server=http.createServer((req,res)=>{
  const file=path.resolve(root,'.'+new URL(req.url,'http://localhost').pathname);
  if(!file.startsWith(root+'/static/')||!fs.existsSync(file)){res.setHeader('Content-Type','text/html');return res.end('<title>TTS benchmark</title>');}
  res.setHeader('Content-Type',file.endsWith('.js')?'application/javascript':file.endsWith('.wasm')?'application/wasm':'application/octet-stream');fs.createReadStream(file).pipe(res);
 });
 await new Promise(r=>server.listen(0,'127.0.0.1',r));
 const browser=await (process.env.TTS_BROWSER==='webkit'?webkit:chromium).launch({headless:true,...(process.env.NEWS_BROWSER_EXECUTABLE?{executablePath:process.env.NEWS_BROWSER_EXECUTABLE}:{})});
 try{
 const page=await browser.newPage();
 await page.exposeFunction('reportBenchmark',row=>process.stderr.write(JSON.stringify(row)+'\n'));
 page.on('console',message=>{if(message.type()==='error')process.stderr.write(message.text()+'\n');});
 await page.goto('http://127.0.0.1:'+server.address().port);
 const results=await page.evaluate(async()=>{
  const {handleCacheRequest}=await import('/static/tts/storage.js');const {textChunks,packedChunks}=await import('/static/tts/text.js');
  const worker=new Worker('/static/tts/worker.js'),pending=new Map();let id=0;
  worker.onmessage=({data})=>{if(data.type==='cache-request')return handleCacheRequest(worker,data);if(data.type==='progress')return;if(data.type==='error'){for(const p of pending.values())p.reject(Error(data.message));pending.clear();return;}const key=data.type==='ready'?'init':data.id;const p=pending.get(key);if(!p)return;pending.delete(key);data.type==='error'?p.reject(Error(data.message)):p.resolve(data);};
  const send=(key,message)=>new Promise((resolve,reject)=>{const timer=setTimeout(()=>reject(Error('Benchmark synthesis timed out')),180000);pending.set(key,{resolve:value=>{clearTimeout(timer);resolve(value);},reject:error=>{clearTimeout(timer);reject(error);}});worker.postMessage(message);});
  try{
   await send('init',{type:'init',language:'ne'});
   const samples={ne:'मुख्य समाचार। नेपालको आर्थिक अवस्था, शिक्षा, स्वास्थ्य र प्रविधिसम्बन्धी महत्त्वपूर्ण समाचारहरू आज हामी प्रस्तुत गर्दैछौँ। नयाँ योजनाले स्थानीय विकास र सार्वजनिक सेवामा सुधार ल्याउने अपेक्षा गरिएको छ। सरकारले आगामी वर्षका लागि नयाँ कार्यक्रम सार्वजनिक गरेको छ।',en:'Latest news. Education and health services are improving across the country. The government has announced a new programme for the coming year. Local communities expect better public services and more opportunities for young people.'};
   const results=[];
   for(const language of ['ne','en']){
    const input=Array.from({length:2},()=>({text:samples[language],language}));
    await send(++id,{type:'synthesize',id,language,speaker:0,text:samples[language]});
    for(let round=0;round<2;round++) for(const limit of (round%2?[960,480,240]:[240,480,960])){
     const chunks=limit===240?textChunks(input,limit):packedChunks(input,limit);let duration=0;const start=performance.now();
     for(const chunk of chunks){const audio=await send(++id,{type:'synthesize',id,...chunk,speaker:0});if(!audio.samples.every(Number.isFinite))throw Error('Invalid PCM');duration+=audio.samples.length/audio.sampleRate;}
     const row={language,limit,round,calls:chunks.length,ms:Math.round(performance.now()-start),audioSeconds:Math.round(duration*100)/100};results.push(row);await window.reportBenchmark(row);
    }
   }
   return results;
  }finally{worker.terminate();}
 });console.log(JSON.stringify({browser:process.env.TTS_BROWSER||'chromium',results},null,2));
 }finally{await browser.close();server.closeAllConnections();await new Promise(r=>server.close(r));}
})().catch(e=>{console.error(e);process.exitCode=1;});
