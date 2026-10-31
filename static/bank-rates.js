// Bank rates: followed banks, one searchable picker for banks and savings accounts with one
// Save, and the full fixed deposit and foreign currency tables.
(() => {
  const $ = id => document.getElementById(id);
  const esc = s => String(s == null ? '' : s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  let data = null, chosen = new Set(), accounts = new Set(), dirty = false, showAllFd = false;

  function ago(iso) {
    if (!iso) return '';
    const mins = Math.max(0, Math.round((Date.now() - new Date(iso)) / 60000));
    if (mins < 90) return `updated ${mins} min ago`;
    if (mins < 2880) return `updated ${Math.round(mins / 60)} h ago`;
    return `updated ${Math.round(mins / 1440)} days ago`;
  }
  function byBank(products) {
    const map = new Map();
    for (const p of products || []) { if (!map.has(p.bank)) map.set(p.bank, []); map.get(p.bank).push(p); }
    return map;
  }
  // Tenure from the product name; the upstream `max_tenure` field is unreliable.
  function parseTenure(name) {
    let text = String(name || '').toLowerCase().replace(/\s+/g, '');
    for (const prefix of ['fixeddeposit', 'fixeddepsit', 'fixed', 'deposit', 'fd']) {
      if (text.startsWith(prefix)) { text = text.slice(prefix.length); break; }
    }
    text = text.replace(/^[-–]+/, '').replace(/&above/g, 'orabove');
    const amount = token => {
      const m = /^[<>=]*(\d+(?:\.\d+)?)([ymd])$/.exec(token.trim());
      return m ? Number(m[1]) * { y: 1, m: 1 / 12, d: 1 / 365 }[m[2]] : null;
    };
    const span = text.split('to');
    if (span.length === 2) { const min = amount(span[0]), max = amount(span[1]); return min == null || max == null ? null : { min, max }; }
    const above = /^(?:above|over|morethan)(.+)$/.exec(text);
    if (above) { const min = amount(above[1]); return min == null ? null : { min, max: Infinity }; }
    if (text.endsWith('orabove')) { const min = amount(text.slice(0, -7)); return min == null ? null : { min, max: Infinity }; }
    const exact = amount(text);
    return exact == null ? null : { min: exact, max: exact };
  }
  function oneYearRate(products) {
    const rates = products.map(p => [p, parseTenure(p.name)]).filter(([, t]) => t && t.min <= 1 && 1 <= t.max).map(([p]) => p.interest);
    return rates.length ? Math.max(...rates) : null;
  }
  const sortedTenures = list => list.slice().sort((a, b) => (parseTenure(a.name)?.min ?? 99) - (parseTenure(b.name)?.min ?? 99));

  function renderFollowed() {
    const fd = byBank(data.fixed_deposit?.products);
    const banks = [...chosen].filter(b => fd.has(b)).sort();
    const box = $('followed');
    if (!banks.length) { box.innerHTML = '<p class="g-state empty">You don’t follow any banks yet. Choose them below.</p>'; return; }
    box.innerHTML = '<div class="g-scroll"><table class="g-table"><thead><tr><th>Bank</th><th class="n">1 year rate</th><th>Every tenure</th></tr></thead><tbody>' +
      banks.map(b => {
        const list = fd.get(b), r = oneYearRate(list);
        return '<tr><td>' + esc(b) + '</td><td class="n"><b>' + (r == null ? '—' : r.toFixed(2) + '%') + '</b></td><td><details class="br-ten"><summary class="g-link">' + list.length + ' tenures</summary>' +
          sortedTenures(list).map(p => '<div class="g-kv"><span>' + esc(p.name) + '</span><span>' + p.interest.toFixed(2) + '%</span></div>').join('') + '</details></td></tr>';
      }).join('') + '</tbody></table></div>';
  }

  function renderPicker() {
    const fd = byBank(data.fixed_deposit?.products), sv = byBank(data.savings?.products);
    const names = [...new Set([...fd.keys(), ...sv.keys()])].sort();
    $('banks').innerHTML = names.length ? names.map(b => {
      const rate = fd.has(b) ? oneYearRate(fd.get(b)) : null;
      const accts = (sv.get(b) || []).slice().sort((x, y) => y.interest - x.interest);
      const held = accts.filter(p => accounts.has(b + ' — ' + p.name)).length;
      return '<li data-bank="' + esc(b.toLowerCase()) + '"><div class="br-bankrow"><label class="g-check"><input type="checkbox" data-follow="' + esc(b) + '"' + (chosen.has(b) ? ' checked' : '') + '> ' + esc(b) + '</label>' +
        '<span class="g-meta">' + (rate == null ? '' : rate.toFixed(2) + '% for 1 year') + '</span>' +
        (accts.length ? '<button type="button" class="g-link" data-accts aria-expanded="' + (held > 0) + '">' + (held ? held + ' of ' : '') + accts.length + ' savings accounts</button>' : '') + '</div>' +
        (accts.length ? '<ul class="br-accts"' + (held ? '' : ' hidden') + '>' + accts.map(p => {
          const v = b + ' — ' + p.name;
          return '<li data-acct="' + esc(p.name.toLowerCase()) + '"><label class="g-check"><input type="checkbox" data-account="' + esc(v) + '"' + (accounts.has(v) ? ' checked' : '') + '> ' + esc(p.name) + ' <span class="g-meta">' + p.interest.toFixed(2) + '%</span></label></li>';
        }).join('') + '</ul>' : '') + '</li>';
    }).join('') : '<li class="g-state">No banks stored yet. The first fetch runs when the app starts.</li>';
    filter();
    count();
  }

  function count() {
    $('pick-count').textContent = chosen.size + (chosen.size === 1 ? ' bank' : ' banks') + (accounts.size ? ', ' + accounts.size + (accounts.size === 1 ? ' account' : ' accounts') : '');
  }
  function filter() {
    const q = $('bank-filter').value.trim().toLowerCase();
    $('banks').querySelectorAll(':scope > li[data-bank]').forEach(li => {
      const bankHit = !q || li.dataset.bank.includes(q);
      let acctHit = false;
      li.querySelectorAll('[data-acct]').forEach(a => { const hit = !q || bankHit || a.dataset.acct.includes(q); a.hidden = !hit; acctHit = acctHit || (q && a.dataset.acct.includes(q)); });
      li.hidden = !(bankHit || acctHit);
      const list = li.querySelector('.br-accts');
      if (list && acctHit && !bankHit) list.hidden = false;
    });
  }

  function renderTables() {
    const fd = data.fixed_deposit || {}, products = fd.products || [];
    $('fd-age').textContent = fd.available ? ago(fd.fetched_at) : '';
    $('fd-meta').textContent = fd.available ? products.length + ' products from ' + byBank(products).size + ' banks' : '';
    const rows = products.slice().sort((a, b) => b.interest - a.interest);
    const shown = showAllFd ? rows : rows.slice(0, 12);
    document.querySelector('#fd tbody').innerHTML = shown.length
      ? shown.map(p => '<tr><td>' + esc(p.bank) + '</td><td>' + esc(p.name) + '</td><td class="n">' + p.interest.toFixed(2) + '%</td></tr>').join('')
      : '<tr><td colspan="3" class="g-meta">No rates stored yet. The first fetch runs when the app starts.</td></tr>';
    const more = $('fd-more');
    more.hidden = rows.length <= 12;
    more.textContent = showAllFd ? 'Show the top 12' : 'Show all ' + rows.length;
    const fx = data.foreign_currency || {}, fxRows = fx.products || [];
    $('fx-age').textContent = fx.available ? fxRows.length + ' accounts, ' + ago(fx.fetched_at) : 'none stored yet';
    document.querySelector('#fx tbody').innerHTML = fxRows.slice().sort((a, b) => b.interest - a.interest)
      .map(p => '<tr><td>' + esc(p.bank) + '</td><td>' + esc(p.name) + '</td><td class="n">' + p.interest.toFixed(2) + '%</td></tr>').join('');
  }

  $('banks').addEventListener('change', e => {
    const f = e.target.dataset.follow, a = e.target.dataset.account;
    if (f) { if (e.target.checked) chosen.add(f); else chosen.delete(f); }
    if (a) { if (e.target.checked) accounts.add(a); else accounts.delete(a); }
    dirty = true; $('saved').textContent = 'Not saved yet'; count();
  });
  $('banks').addEventListener('click', e => {
    const b = e.target.closest('[data-accts]');
    if (!b) return;
    const list = b.closest('li').querySelector('.br-accts');
    list.hidden = !list.hidden;
    b.setAttribute('aria-expanded', String(!list.hidden));
  });
  $('bank-filter').addEventListener('input', filter);
  $('fd-more').addEventListener('click', () => { showAllFd = !showAllFd; renderTables(); });
  $('clear').addEventListener('click', () => { chosen.clear(); accounts.clear(); dirty = true; renderPicker(); $('saved').textContent = 'Not saved yet'; });
  $('save').addEventListener('click', async () => {
    const button = $('save'), note = $('saved');
    button.disabled = true;
    try {
      const res = await fetch('/api/bank-rates/selection', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ banks: [...chosen], savings_accounts: [...accounts] }) });
      const d = await res.json();
      if (!res.ok || d.error) throw new Error('save');
      accounts = new Set(d.savings_accounts || [...accounts]);
      dirty = false; note.textContent = 'Saved'; renderFollowed();
    } catch (_) { note.textContent = 'Couldn’t save. Check your connection and try again.'; }
    finally { button.disabled = false; }
  });
  window.addEventListener('beforeunload', e => { if (dirty) e.preventDefault(); });

  (async () => {
    try {
      data = await (await fetch('/api/bank-rates')).json();
      if (data.error) throw new Error('load');
      chosen = new Set(data.selected_banks || []);
      accounts = new Set(data.savings_accounts || []);
      renderFollowed(); renderPicker(); renderTables();
    } catch (_) { $('followed').innerHTML = '<p class="g-state error">Rates couldn’t load. Reload the page to try again.</p>'; }
  })();
})();
