const assert = require('node:assert/strict');
const fs = require('node:fs');
const {JSDOM} = require('jsdom');
const template = fs.readFileSync('templates/nepse-targets.html', 'utf8').replace(/<script src="\/static\/nepse-targets.js" defer><\/script>/, '');
const script = fs.readFileSync('static/nepse-targets.js', 'utf8');
const dom = new JSDOM(template, {url:'https://nepse.test/nepse', runScripts:'dangerously'});
const {window} = dom;
const calls = [];
let marketOpen = true;
let failMarket = false;
window.fetch = async url => {
  calls.push(url);
  if (url.includes('holding-snapshot')) {
    if (failMarket) return {ok:false};
    return {ok:true,json:async()=>({done:true,data:{market_open:marketOpen,status_as_of:'2026-09-29T14:32:00',fetched_at:'2026-09-29T08:47:00Z',holdings:{
      NABIL:{high:568,low:563,trade_date:'2026-09-29',depth_state:marketOpen?'available':'closed',buy:[{price:564,quantity:2,orders:1},{price:565,quantity:3,orders:2}],sell:[{price:565.1,quantity:2,orders:1},{price:566,quantity:1,orders:1}],errors:[]}
    }}})};
  }
  const payload = url.endsWith('/portfolio') ? {holdings:[{symbol:'NABIL',quantity:100,purchase_price:500}]} :
    url.endsWith('/transactions') ? {transactions:[{symbol:'NABIL',kind:'buy',quantity:100,price:500}]} :
    url.endsWith('/quotes') ? {quotes:{NABIL:{ltp:565}}} : {fixed_deposit:{products:[]},selected_banks:[]};
  return {ok:true,json:async()=>payload};
};
window.eval(script);
const block = window.document.querySelector('#profit-calculator');
const settle = () => new Promise(resolve => setTimeout(resolve, 30));
(async()=>{
  await settle();
  assert.equal(calls.length,0);
  block.open = true;
  await settle();
  assert.equal(calls.filter(c=>c.includes('holding-snapshot')).length,1);
  const market = block.querySelector('[data-market]');
  assert.match(market.textContent,/Day high 568.00 · day low 563.00/);
  assert.match(market.textContent,/Buy depth.*Sell depth/);
  const buyPrices = [...market.querySelectorAll('.profit-depth-grid > div:first-child table tbody td:first-child')].map(el=>el.textContent);
  assert.deepEqual(buyPrices,['565.00','564.00']);
  block.open = false;
  await settle();
  block.open = true;
  await settle();
  assert.equal(calls.filter(c=>c.includes('holding-snapshot')).length,1);
  const target = block.querySelector('#profit-target');
  target.value = '25'; target.dispatchEvent(new window.Event('input'));
  failMarket = true;
  block.querySelector('#profit-market-retry').click();
  await settle();
  assert.equal(block.querySelector('#profit-market-retry').hidden,false);
  assert.equal(target.value,'25');
  failMarket = false; marketOpen = false;
  block.querySelector('#profit-market-retry').click();
  await settle();
  assert.match(market.textContent,/Market closed/);
  assert.doesNotMatch(market.textContent,/Buy depth/);
  marketOpen = null;
  block.querySelector('#profit-market-retry').click();
  await settle();
  assert.match(market.textContent,/Market status unavailable/);
  assert.doesNotMatch(market.textContent,/Buy depth/);
  assert.equal(calls.filter(c=>c.includes('/portfolio')).length,1);
  console.log('NEPSE holding market interactions passed');
})().catch(error=>{console.error(error);process.exitCode=1});
