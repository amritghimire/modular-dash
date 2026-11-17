// Currency analysis: the value row and the entries table, from /api/plugins/currency-analysis.
(() => {
  const esc = s => String(s == null ? '' : s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const fmt = (n, d = 2) => (Number(n) || 0).toLocaleString('en-US', { minimumFractionDigits: d, maximumFractionDigits: d });
  const has = n => n !== null && n !== undefined && Number.isFinite(Number(n));
  const MINUS = '−';
  const rs = (n, d = 2) => (Number(n) < 0 ? MINUS : '') + 'Rs ' + Math.abs(n).toLocaleString('en-IN', { minimumFractionDigits: d, maximumFractionDigits: d });
  const shortRs = n => Math.abs(n) >= 1e7 ? rs(n / 1e7) + 'Cr' : Math.abs(n) >= 1e5 ? rs(n / 1e5) + 'L' : rs(n, 0);
  const signedShortRs = n => (n > 0 ? '+' : '') + shortRs(n);
  const signedRs = n => (n > 0 ? '+' : '') + rs(n, 0);
  const pct = n => (n < 0 ? MINUS : n > 0 ? '+' : '') + fmt(Math.abs(n)) + '%';

  function setValue(key, fig, note, cls) {
    const el = document.querySelector('[data-cur="' + key + '"]');
    if (!el) return;
    const f = el.querySelector('.g-fig');
    f.textContent = fig;
    f.className = 'g-fig' + (cls ? ' ' + cls : '');
    el.querySelector('.g-value-note').textContent = note || '';
  }

  function fail(text) {
    document.getElementById('content').innerHTML = '<p class="g-state error">' + esc(text) + '</p>';
    ['balance', 'worth', 'earned', 'xirr'].forEach(key => setValue(key, '—', 'Unable to load'));
    document.querySelector('[data-cur-benefit]').textContent = text;
    scenarioRate.disabled = true;
    scenarioResult.textContent = text;
  }

  const scenarioRate = document.getElementById('cur-scenario-rate');
  const scenarioResult = document.querySelector('[data-cur-scenario]');
  let scenario = null;
  const kv = (label, value) => '<div class="g-kv"><span>' + esc(label) + '</span><b>' + esc(value) + '</b></div>';
  function updateScenario() {
    if (!scenario) return;
    const rate = Number(scenarioRate.value);
    if (!Number.isFinite(rate) || rate <= 0) {
      scenarioRate.setAttribute('aria-invalid', 'true');
      scenarioResult.textContent = 'Enter a buy rate greater than zero.';
      return;
    }
    scenarioRate.removeAttribute('aria-invalid');
    const worth = scenario.balance * rate;
    scenarioResult.innerHTML = kv('USD held at this rate', rs(worth, 0)) +
      kv('Change from today’s value', has(scenario.rate) ? signedRs(scenario.balance * (rate - scenario.rate)) : '—') +
      kv('Total earned by holding', has(scenario.cost) ? signedRs(scenario.converted + worth - scenario.cost) : 'Needs historical arrival rates');
  }
  scenarioRate.addEventListener('input', updateScenario);

  async function load() {
    let data;
    try {
      const res = await fetch('/api/plugins/currency-analysis');
      data = await res.json();
    } catch (_) { return fail("Couldn't load your entries. Check your connection and reload the page."); }
    if (!data || !data.success) return fail("Couldn't load your entries. Reload the page to try again.");

    const entries = data.entries || [];
    byId = new Map(entries.map(e => [String(e.id), e]));
    const s = data.summary || {};
    const rate = has(s.current_forex_rate) ? Number(s.current_forex_rate) : null;
    const balance = Number(s.total_usd_balance) || 0;

    setValue('balance', '$' + fmt(balance), entries.length + (entries.length === 1 ? ' entry' : ' entries'));
    const returns = data.returns || {};
    const missing = Number(returns.missing_rates) || 0;
    const reason = !entries.length ? 'Add income to see your return' : missing ? missing + (missing === 1 ? ' entry needs' : ' entries need') + ' a historical NRB buy rate' : 'Needs a current rate and a valid dated balance';
    setValue('worth', rate ? shortRs(balance * rate) : '—', rate ? rs(balance * rate, 0) + ' · NRB buy ' + fmt(rate, 4) : 'NRB buy rate unavailable');
    setValue('earned', has(returns.earned_npr) ? signedShortRs(returns.earned_npr) : '—',
      has(returns.earned_npr) ? 'Interest ' + signedRs(returns.interest_npr) + ' · rate movement ' + signedRs(returns.rate_movement_npr) : reason);
    setValue('xirr', has(returns.xirr) ? pct(returns.xirr * 100) : '—',
      has(returns.xirr) ? 'A year · based on actual cashflow dates' : has(returns.earned_npr) ? 'Needs cashflows on different dates and a solvable return' : reason);
    document.querySelector('[data-cur-benefit]').innerHTML =
      kv('Valuation date', s.valuation_date || '—') +
      kv('NRB buy rate (NPR per USD)', rate ? fmt(rate, 4) : 'Unavailable') +
      kv('Rate last updated', s.rate_updated_at ? new Date(s.rate_updated_at).toLocaleDateString('en-GB', {timeZone: 'Asia/Kathmandu', day:'numeric', month:'short', year:'numeric'}) : 'Unavailable') +
      kv('Gain since receipt', has(returns.gain_pct) ? pct(returns.gain_pct) : '—') +
      kv('Payments at arrival rates', has(returns.received_npr) ? rs(returns.received_npr, 0) : '—') +
      kv('NPR already received from conversions', rs(returns.converted_npr || 0, 0));
    scenario = {balance, rate, cost: returns.received_npr, converted: Number(returns.converted_npr) || 0};
    scenarioRate.disabled = !entries.length || balance <= 0;
    scenarioRate.value = rate || '';
    if (scenarioRate.disabled) {
      scenarioResult.textContent = entries.length ? 'No USD held to compare. Your recorded conversions are unchanged.' : 'Add an income entry to compare rates.';
    } else if (!rate) {
      scenarioResult.textContent = 'Enter a buy rate to value your held dollars.';
    } else { updateScenario(); }
    const count = document.querySelector('[data-cur-count]');
    if (count) count.textContent = entries.length ? entries.length + ' total' : '';

    if (!entries.length) {
      document.getElementById('content').innerHTML = '<p class="g-state empty">No entries yet. Use <b>Add entry</b> to record USD income or a conversion.</p>';
      return;
    }
    const cell = (v, d) => has(v) ? fmt(v, d) : '<span class="g-meta">—</span>';
    const rows = entries.map(e => {
      const income = e.entry_type !== 'conversion';
      const npr = income ? e.npr_as_of_that_day : e.amount_npr;
      return '<tr>' +
        '<td>' + esc(e.entry_date) + '</td>' +
        '<td>' + (income ? (e.entry_type === 'interest' ? 'USD interest' : 'USD income') : 'Converted to NPR' + (has(e.conversion_rate) ? ' at ' + fmt(e.conversion_rate) : '')) +
          (e.description ? '<div class="g-cell-s">' + esc(e.description) + '</div>' : '') + '</td>' +
        '<td class="n">' + (Number(e.amount_usd) < 0 ? MINUS : '') + '$' + fmt(Math.abs(e.amount_usd)) + '</td>' +
        '<td class="n">' + cell(e.available_rate) + '</td>' +
        '<td class="n">' + (has(npr) ? rs(npr, 0) : '<span class="g-meta">—</span>') + '</td>' +
        '<td class="n">$' + fmt(e.running_usd_balance) + '</td>' +
        '<td class="n cur-act"><button type="button" class="g-link" data-cur-edit="' + e.id + '">Edit</button> <button type="button" class="g-link" data-cur-del="' + e.id + '">Delete</button></td>' +
        '</tr>';
    }).join('');
    document.getElementById('content').innerHTML =
      '<div class="g-scroll"><table class="g-table cur-table"><thead><tr>' +
      '<th>Date</th><th>Entry</th><th class="n">USD</th><th class="n">NRB rate that day</th><th class="n">NPR that day</th><th class="n">USD left</th><th class="n"><span class="g-sr">Actions</span></th>' +
      '</tr></thead><tbody>' + rows + '</tbody></table></div>';
  }

  // ── Add, edit and delete entries ────────────────────────────────────────
  let byId = new Map();
  const form = document.querySelector('[data-cur-form]');
  const f = name => form.elements[name];
  const status = form.querySelector('[data-cur-status]');
  const today = () => new Date().toISOString().slice(0, 10);
  function syncType() {
    const conv = f('type').value === 'conversion';
    form.querySelectorAll('[data-conv]').forEach(el => { el.hidden = !conv; });
    f('npr').required = conv;
  }
  function open(entry) {
    form.reset();
    status.textContent = '';
    f('id').value = entry ? entry.id : '';
    f('type').value = entry ? entry.entry_type : 'income';
    f('type').disabled = false;
    f('date').value = entry ? entry.entry_date : today();
    f('usd').value = entry ? Math.abs(entry.amount_usd) : '';
    f('npr').value = entry && entry.amount_npr ? entry.amount_npr : '';
    f('rate').value = entry && has(entry.conversion_rate) && entry.entry_type === 'conversion' ? entry.conversion_rate : '';
    f('desc').value = entry ? entry.description || '' : '';
    form.querySelector('[data-cur-form-title]').textContent = entry ? 'Edit entry' : 'Add entry';
    syncType();
    form.hidden = false;
    f(entry ? 'usd' : 'type').focus();
  }
  function close() { form.hidden = true; document.querySelector('[data-cur-new]')?.focus(); }
  // The rate follows the amounts until the user types one in.
  let rateTouched = false;
  f('rate').addEventListener('input', () => { rateTouched = true; });
  ['usd', 'npr'].forEach(n => f(n).addEventListener('input', () => {
    const usd = Number(f('usd').value), npr = Number(f('npr').value);
    if (!rateTouched && usd > 0 && npr > 0) f('rate').value = (npr / usd).toFixed(4);
  }));
  f('type').addEventListener('change', syncType);
  document.querySelector('[data-cur-new]')?.addEventListener('click', () => { rateTouched = false; open(null); });
  form.querySelector('[data-cur-cancel]').addEventListener('click', close);
  async function send(url, method, body) {
    const res = await fetch(url, { method, headers: { 'Content-Type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
    let data = {};
    try { data = await res.json(); } catch (_) { /* empty body */ }
    if (!res.ok || data.success === false) throw new Error(data.error || 'failed');
  }
  form.addEventListener('submit', async event => {
    event.preventDefault();
    const id = f('id').value, conv = f('type').value === 'conversion';
    const usd = f('usd').value, npr = f('npr').value, date = f('date').value, desc = f('desc').value.trim();
    const rate = f('rate').value || (Number(usd) > 0 && Number(npr) > 0 ? (Number(npr) / Number(usd)).toFixed(4) : '');
    const button = form.querySelector('[type=submit]');
    button.disabled = true;
    status.textContent = 'Saving…';
    try {
      if (id) {
        const body = { entry_type: f('type').value, amount_usd: String(conv ? -Math.abs(usd) : Math.abs(usd)), description: desc, entry_date: date };
        if (conv) Object.assign(body, { amount_npr: String(npr), conversion_rate: String(rate) });
        await send('/api/plugins/currency-analysis/update/' + id, 'PUT', body);
      } else if (conv) {
        await send('/api/plugins/currency-analysis/convert', 'POST', { amount_usd: String(usd), amount_npr: String(npr), conversion_rate: String(rate), description: desc || 'Converted to NPR', conversion_date: date });
      } else {
        await send('/api/plugins/currency-analysis/income', 'POST', { entry_type: f('type').value, amount_usd: String(usd), description: desc || (f('type').value === 'interest' ? 'USD interest' : 'USD income'), received_date: date });
      }
      form.hidden = true;
      await load();
    } catch (_) {
      status.textContent = "Couldn't save the entry. Check the amounts and try again.";
    } finally {
      button.disabled = false;
    }
  });
  document.getElementById('content').addEventListener('click', async event => {
    const edit = event.target.closest('[data-cur-edit]');
    if (edit) { rateTouched = true; open(byId.get(edit.dataset.curEdit)); return; }
    const del = event.target.closest('[data-cur-del]');
    if (!del) return;
    const entry = byId.get(del.dataset.curDel);
    const what = entry ? '$' + fmt(Math.abs(entry.amount_usd)) + ' on ' + entry.entry_date : 'this entry';
    if (!confirm('Delete ' + what + '? This cannot be undone.')) return;
    try { await send('/api/plugins/currency-analysis/delete/' + del.dataset.curDel, 'DELETE', {}); await load(); }
    catch (_) { alert("Couldn't delete the entry. Try again."); }
  });

  load();
})();
