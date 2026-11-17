const assert = require('node:assert/strict');
const fs = require('node:fs');
const { chromium } = require('playwright');
const source = fs.readFileSync('modular-dash-core/src/handlers.rs', 'utf8');
const start = source.indexOf('r#"{head}<div class="g-values n4">');
let template = source.slice(start + 3, source.indexOf('"#,', start));
for (const [key, label] of [['balance','USD held'], ['worth','Worth today'], ['earned','Earned by holding'], ['returns','XIRR']]) {
  const dataKey = key === 'returns' ? 'xirr' : key;
  template = template.replace('{' + key + '}', source.slice(source.indexOf('pub async fn currency_analysis_page_handler')).match(/r#"(<div class="g-value"[\s\S]*?)"#/)[1].replace('{key}',dataKey).replace('{en}',label).replace('{ne}',({balance:'डलर',worth:'मूल्य',earned:'कमाइ',returns:'प्रतिफल'})[key]));
}
const pageHandler = source.slice(source.indexOf('pub async fn currency_analysis_page_handler'));
const [,title,note,actions] = pageHandler.match(/crate::shell::head\("([^"]+)", "([^"]+)", r#"([\s\S]*?)"#\)/);
const shell = fs.readFileSync('modular-dash-core/src/shell.rs', 'utf8');
const headSource = shell.slice(shell.indexOf('pub fn head('));
const head = headSource.match(/r#"([\s\S]*?)"#/)[1].replace('{}',title).replace('{note}','<p>' + note + '</p>').replace('{actions}',actions);
template = template.replace('{head}',head).replace('{v}', 'test');
const css = fs.readFileSync('static/glance.css', 'utf8');
const script = fs.readFileSync('static/currency.js', 'utf8');
const good = {success:true, entries:[{id:1,entry_type:'income',amount_usd:1000,entry_date:'2025-01-01',available_rate:100,npr_as_of_that_day:100000,running_usd_balance:1000,description:'Payment'}], summary:{total_usd_balance:1000,current_forex_rate:120,valuation_date:'2026-01-01',rate_updated_at:'2026-01-01T05:00:00Z'}, returns:{received_npr:100000,converted_npr:0,earned_npr:20000,interest_npr:1000,rate_movement_npr:19000,gain_pct:20,xirr:0.2,missing_rates:0}};
(async () => {
 const browser = await chromium.launch({headless:true});
 try {
  const page = await browser.newPage();
  const errors = [], writes = [];
  page.on('pageerror', e => errors.push(e.message));
  let data = good, fail = false;
  await page.route('https://currency.test/**', route => {
   const request = route.request(), pathname = new URL(request.url()).pathname;
   if (pathname.startsWith('/static/currency.js')) return route.fulfill({contentType:'application/javascript',body:script});
   if (pathname.startsWith('/api/')) {
    if (request.method() !== 'GET') { writes.push(JSON.parse(request.postData())); return route.fulfill({json:{success:true}}); }
    return route.fulfill({status:fail ? 500 : 200,json:fail ? {error:'failed'} : data});
   }
   if (pathname.includes('/fonts/')) return route.fulfill({body:fs.readFileSync(pathname.slice(1)),contentType:'font/woff2'});
   return route.fulfill({contentType:'text/html',body:'<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>'+css+'</style></head><body data-area="you"><main class="g-page">'+template+'</main></body></html>'});
  });
  for (const width of [1280,1000,390]) {
   await page.setViewportSize({width,height:1000});
   await page.goto('https://currency.test/currency');
   await page.locator('[data-cur="earned"] .g-fig').filter({hasText:'+Rs 20,000'}).waitFor();
   assert.equal(await page.locator('.g-values > .g-value').count(),4);
   const button = page.getByRole('button',{name:'Add entry',exact:true});
   assert.equal(await button.evaluate(el => getComputedStyle(el).backgroundColor),'rgb(26, 26, 26)');
   assert.equal(await button.evaluate(el => el.getBoundingClientRect().height >= 40),true);
   const panels = await page.locator('.cur-insights > section').evaluateAll(elements => elements.map(e => {const r=e.getBoundingClientRect();return {x:r.x,y:r.y};}));
   assert.equal(width > 760 ? panels[1].x > panels[0].x : panels[1].y > panels[0].y,true);
   assert.match(await page.locator('[data-cur="earned"]').innerText(), /Interest \+Rs 1,000 · rate movement \+Rs 19,000/);
   assert.match(await page.locator('[data-cur-benefit]').innerText(), /Gain since receipt\s+\+20.00%/);
   assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),true);
   if (width === 390) await page.screenshot({path:'/tmp/currency-benefit-mobile.png',fullPage:true});
   if (width === 1280) await page.screenshot({path:'/tmp/currency-benefit-desktop.png',fullPage:true});
  }
  await page.locator('#cur-scenario-rate').fill('125');
  await page.locator('[data-cur-scenario]').filter({hasText:'Rs 1,25,000'}).waitFor();
  assert.match(await page.locator('[data-cur-scenario]').innerText(), /Change from today’s value\s+\+Rs 5,000/);
  assert.match(await page.locator('[data-cur-scenario]').innerText(), /Total earned by holding\s+\+Rs 25,000/);
  await page.locator('#cur-scenario-rate').fill('0');
  assert.equal(await page.locator('#cur-scenario-rate').getAttribute('aria-invalid'),'true');
  await page.locator('#cur-scenario-rate').fill('90');
  assert.match(await page.locator('[data-cur-scenario]').innerText(), /Total earned by holding\s+−Rs 10,000/);
  data = {...good,summary:{...good.summary,total_usd_balance:68655.41,current_forex_rate:150.49}, returns:{...good.returns,earned_npr:-52400,interest_npr:38100,rate_movement_npr:-90500}};
  await page.reload();
  await page.locator('[data-cur="worth"] .g-fig').filter({hasText:'Rs 1.03Cr'}).waitFor();
  assert.equal(await page.locator('.g-fig').evaluateAll(elements => elements.every(e => e.scrollWidth <= e.clientWidth)),true);
  data = good; await page.reload();
  await page.locator('[data-cur="earned"] .g-fig').filter({hasText:'+Rs 20,000'}).waitFor();
  await page.getByRole('button',{name:'Add entry',exact:true}).click();
  await page.locator('#cur-type').selectOption('interest');
  await page.locator('#cur-usd').fill('10');
  await page.locator('#cur-date').fill('2026-01-01');
  await page.getByRole('button',{name:'Save',exact:true}).click();
  await page.locator('[data-cur-form]').waitFor({state:'hidden'});
  assert.equal(writes.at(-1).entry_type,'interest');
  await page.getByRole('button',{name:'Edit',exact:true}).click();
  await page.locator('#cur-type').selectOption('interest');
  await page.getByRole('button',{name:'Save',exact:true}).click();
  await page.locator('[data-cur-form]').waitFor({state:'hidden'});
  assert.equal(writes.at(-1).entry_type,'interest');
  data = {...good,returns:{missing_rates:1}};
  await page.reload();
  await page.getByText('1 entry needs a historical NRB buy rate').first().waitFor();
  assert.equal(await page.locator('[data-cur="earned"] .g-fig').innerText(),'—');
  data = {...good,entries:[],returns:{},summary:{total_usd_balance:0}};
  await page.reload(); await page.getByText('No entries yet.',{exact:false}).waitFor();
  fail = true; await page.reload(); await page.locator('.g-state.error').waitFor();
  assert.equal(await page.locator('[data-cur="xirr"] .g-fig').innerText(),'—');
  assert.deepEqual(errors,[]);
  console.log('Currency summary, interest add/edit, responsive layout, missing-rate, empty and error states passed');
 } finally { await browser.close(); }
})().catch(e=>{console.error(e);process.exitCode=1;});
