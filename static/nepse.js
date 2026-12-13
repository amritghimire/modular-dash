// NEPSE page: research tabs, lookups, Ask, alerts, the ledger, the brief and the index chart.
// mdToHtml, refreshOne and loadFreshness come from the shared inline MD_JS block.
(() => {
  const $ = id => document.getElementById(id);
  const esc = s => String(s == null ? '' : s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const state = (cls, text) => '<p class="g-state' + (cls ? ' ' + cls : '') + '">' + esc(text) + '</p>';
  const fail = text => state('error', text);
  const keepScroll = () => { try { sessionStorage.setItem('npScroll', String(window.scrollY)); } catch (_) {} };

  if (typeof loadFreshness === 'function') loadFreshness();
  document.querySelector('[data-np-check]')?.addEventListener('click', e => refreshOne('nepse', e.currentTarget));

  // ── Research tabs ────────────────────────────────────────────────────────
  const HINTS = {
    trim: 'What to sell: book profit, prune small positions and cut names that have broken down.',
    rebalance: 'Trim plus sector balance: how much of your largest sector to sell and where the money could go.',
    thesis: 'A trade plan for one company: entry, stop, target, and reward against risk after costs. Sized from your investable cash.',
  };
  const RUN = { trim: 'Run trim', rebalance: 'Run rebalance', thesis: 'Write thesis', lookup: 'Look up' };
  const kind = $('lk-kind'), arg = $('lk-arg'), hint = document.querySelector('[data-np-hint]');
  const run = document.querySelector('[data-np-run]'), argLabel = document.querySelector('[data-np-arglabel]');
  let tab = 'trim';
  function lookupHint() {
    const opt = kind.selectedOptions[0];
    hint.textContent = opt?.dataset.hint || '';
    const needsArg = ['stock', 'sector', 'floorsheet', 'backtest', 'monthly_backtest'].includes(kind.value);
    const k = kind.value;
    argLabel.textContent = k === 'sector' ? 'Sector' : k === 'backtest' ? 'Signal, from, to' : k === 'monthly_backtest' ? 'Top-up, from, to' : 'Ticker';
    arg.placeholder = k === 'sector' ? 'e.g. Hydropower' : k === 'backtest' ? 'trend 2022-01-01 2024-12-31'
      : k === 'monthly_backtest' ? '30000 2017-01-12' : needsArg ? 'e.g. NABIL' : 'Not needed';
  }
  function selectTab(name) {
    tab = name;
    document.querySelectorAll('[data-np-tab]').forEach(b => b.setAttribute('aria-selected', String(b.dataset.npTab === name)));
    $('np-tool')?.setAttribute('aria-labelledby', 'np-tab-' + name);
    document.querySelectorAll('#np-tool [data-np-show]').forEach(el => { el.hidden = !el.dataset.npShow.split(' ').includes(name); });
    if (name === 'lookup') {
      if (['trim', 'rebalance', 'thesis'].includes(kind.value)) kind.value = 'stock';
      lookupHint();
    } else if (RUN[name]) {
      kind.value = name;
      hint.textContent = HINTS[name];
      argLabel.textContent = 'Ticker';
      arg.placeholder = 'e.g. NABIL';
    }
    if (RUN[name]) run.textContent = RUN[name];
    if (name === 'targets') { const calc = $('profit-calculator'); if (calc && !calc.open) calc.open = true; }
  }
  document.querySelectorAll('[data-np-tab]').forEach(b => b.addEventListener('click', () => selectTab(b.dataset.npTab)));
  document.querySelector('.np-tool')?.previousElementSibling?.addEventListener('keydown', e => {
    const tabs = [...document.querySelectorAll('[data-np-tab]')];
    const i = tabs.findIndex(t => t.dataset.npTab === tab);
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const next = tabs[(i + step + tabs.length) % tabs.length];
    next.focus(); selectTab(next.dataset.npTab);
  });
  kind?.addEventListener('change', lookupHint);
  if (kind) selectTab('trim');

  // ── Lookups (trim, rebalance, thesis and every other analysis) ───────────
  let lkPoll = null;
  // MIH runs one job at a time, so a 503 means wait and retry, not fail.
  const startLookup = async (url, onBusy) => {
    for (let i = 0; i < 12; i++) {
      const r = await fetch(url);
      if (r.status !== 503) return r.json();
      onBusy?.();
      await new Promise(res => setTimeout(res, 5000));
    }
    return null;
  };
  const BUSY = 'The server is busy with other analysis. Try again in a minute.';
  $('lk-form')?.addEventListener('submit', async e => {
    e.preventDefault();
    if (lkPoll) { clearInterval(lkPoll); lkPoll = null; }
    const k = kind.value, a = arg.value;
    if (k === 'stock' && a.trim()) { try { sessionStorage.setItem('npSelectedStock', a.trim().toUpperCase()); } catch (_) {} }
    const deep = $('lk-deep').checked ? 1 : 0, noloss = $('lk-noloss').checked ? 1 : 0, refresh = $('lk-refresh').checked ? 1 : 0;
    const out = $('lk-result');
    out.innerHTML = state('', 'Starting…');
    const startUrl = `/api/nepse/lookup/start?kind=${k}&arg=${encodeURIComponent(a)}&deep=${deep}&noloss=${noloss}&refresh=${refresh}`;
    let start;
    try { start = await startLookup(startUrl, () => { out.innerHTML = state('', 'Server busy, waiting…'); }); } catch (_) { out.innerHTML = fail("Couldn't start the analysis. Check your connection and try again."); return; }
    if (!start) { out.innerHTML = fail(BUSY); return; }
    if (start.done) { out.innerHTML = start.html || fail('The analysis returned nothing. Try again.'); return; }
    let jobId = start.job_id, restarts = 0;
    const holdings = start.holdings || 1;
    const estimate = k === 'monthly_backtest' ? 180 : k === 'monthly' ? 100 : k === 'backtest' ? 75 : k === 'history' ? 6 : start.slow ? Math.max(8, holdings * 2.2) : 4;
    const t0 = Date.now();
    const progress = () => {
      const s = Math.round((Date.now() - t0) / 1000);
      out.innerHTML = '<p class="g-state">Working… ' + s + ' s' +
        (k === 'backtest' ? ', replaying the window, then 25 random runs to test the result' : k === 'monthly_backtest' ? ', replaying the plan month by month, then 25 random runs' : start.slow ? ', checking ' + holdings + ' holdings one by one' : '') +
        '</p><span class="g-skeleton np-skel"></span>';
    };
    progress();
    const maxTries = Math.max(120, Math.ceil(estimate * 4));
    let polls = 0;
    let waiting = false;
    lkPoll = setInterval(async () => {
      if (document.hidden || waiting) return;
      progress(); polls++;
      try {
        let d = await (await fetch('/api/nepse/lookup/status?job=' + jobId)).json();
        if (d.expired) {
          if (++restarts > 2) { clearInterval(lkPoll); lkPoll = null; out.innerHTML = fail('The analysis was interrupted. Try again.'); return; }
          waiting = true;
          d = await startLookup(startUrl);
          waiting = false;
          if (!d) { clearInterval(lkPoll); lkPoll = null; out.innerHTML = fail(BUSY); return; }
          if (d.job_id) jobId = d.job_id;
        }
        if (d.done) { clearInterval(lkPoll); lkPoll = null; out.innerHTML = d.html || fail('The analysis returned nothing. Try again.'); return; }
      } catch (_) { waiting = false; }
      if (polls >= maxTries) { clearInterval(lkPoll); lkPoll = null; out.innerHTML = fail('This is taking longer than expected. Try a shorter window, or try again later.'); }
    }, 1000);
  });

  // A followed-up company (?stock=X or a "Look up" link) opens straight in Stock lookup.
  (() => {
    let selected = new URLSearchParams(location.search).get('stock');
    if (!selected) { try { selected = sessionStorage.getItem('npSelectedStock'); } catch (_) {} }
    if (!selected || !kind) return;
    selectTab('lookup');
    kind.value = 'stock'; lookupHint(); arg.value = selected.toUpperCase();
    if (new URLSearchParams(location.search).has('stock')) $('research-tools')?.scrollIntoView({ block: 'start' });
    $('lk-form').requestSubmit();
  })();

  // ── Ask about the market or your holdings ────────────────────────────────
  $('ask-form')?.addEventListener('submit', async function (e) {
    e.preventDefault();
    const q = $('ask-q').value.trim(), out = $('ask-answer'), btn = this.querySelector('button[type="submit"]');
    if (!q) return;
    out.hidden = false;
    out.innerHTML = state('', 'Thinking…');
    btn.disabled = true;
    const ctrl = new AbortController(), to = setTimeout(() => ctrl.abort(), 90000);
    try {
      const d = await (await fetch('/api/nepse/ask', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ question: q }), signal: ctrl.signal })).json();
      out.innerHTML = d.answer
        ? '<div class="g-prose">' + mdToHtml(d.answer) + '</div><p class="g-ai">AI answer from live market data. Check it before acting; not investment advice.</p>'
        : fail("Ask isn't available right now. Try again later.");
    } catch (err) {
      out.innerHTML = fail(err.name === 'AbortError' ? 'No answer after 90 seconds. Try again later.' : "Ask isn't available right now. Try again later.");
    } finally { clearTimeout(to); btn.disabled = false; }
  });

  // ── Portfolio read: a cold cache fills itself in ─────────────────────────
  (() => {
    const card = $('portfolio-analysis-pending'), target = $('portfolio-analysis');
    if (!card || !target) return;
    let restarts = 0;
    const begin = () => startLookup('/api/nepse/lookup/start?kind=portfolio&deep=0').then(start => {
      if (!start) { card.outerHTML = fail('The server is busy. Reload the page in a minute to try again.'); return; }
      if (start.done) { target.innerHTML = start.html || fail('The portfolio read returned nothing.'); return; }
      let tries = 0;
      const poll = setInterval(() => {
        if (++tries > 180) { clearInterval(poll); card.outerHTML = fail('The portfolio read is taking longer than expected. Run Portfolio in Stock lookup to try again.'); return; }
        fetch('/api/nepse/lookup/status?job=' + encodeURIComponent(start.job_id)).then(r => r.json()).then(result => {
          if (result.expired) { clearInterval(poll); if (++restarts <= 2) begin(); else card.outerHTML = fail('The portfolio read was interrupted. Reload the page to try again.'); return; }
          if (!result.done) return;
          clearInterval(poll);
          target.innerHTML = result.html || fail('The portfolio read returned nothing.');
        }).catch(() => {});
      }, 1000);
    }).catch(() => { card.outerHTML = fail("Couldn't start the portfolio read. Reload the page to try again."); });
    begin();
  })();

  // ── Live valuation while the tab is visible ──────────────────────────────
  async function refreshMetrics() {
    const m = $('metrics-wrap');
    if (!m || document.hidden) return;
    try { const r = await fetch('/api/nepse/metrics'); if (r.ok) m.innerHTML = await r.text(); } catch (_) {}
  }
  if ($('metrics-wrap')) (window.ngPoll || setInterval)(refreshMetrics, 45000);

  // ── Index history: one line on the page's own scale ──────────────────────
  let chartDone = false;
  async function drawChart() {
    const el = $('index-chart');
    if (!el || chartDone) return;
    chartDone = true;
    try {
      const pts = (await (await fetch('/api/nepse/index-history')).json()).points || [];
      if (pts.length < 2) { el.innerHTML = state('', 'Not enough history yet. The chart fills in as daily closes are stored.'); return; }
      const W = 720, H = 220, padL = 48, padR = 12, padT = 12, padB = 26;
      const vals = pts.map(p => p.index), min = Math.min(...vals), max = Math.max(...vals), rng = (max - min) || 1;
      const x = i => padL + i * (W - padL - padR) / (pts.length - 1);
      const y = v => padT + (1 - (v - min) / rng) * (H - padT - padB);
      let line = '';
      pts.forEach((p, i) => { line += (i ? 'L' : 'M') + x(i).toFixed(1) + ' ' + y(p.index).toFixed(1) + ' '; });
      const first = pts[0], last = pts[pts.length - 1];
      const change = (last.index - first.index) / first.index * 100;
      const sign = change > 0 ? '+' : change < 0 ? '−' : '';
      el.innerHTML =
        '<svg class="np-chart" viewBox="0 0 ' + W + ' ' + H + '" role="img" aria-label="NEPSE index from ' + esc(first.date) + ' to ' + esc(last.date) + '">' +
        '<line class="np-chart-axis" x1="' + padL + '" y1="' + (H - padB) + '" x2="' + (W - padR) + '" y2="' + (H - padB) + '"/>' +
        '<path class="np-chart-line" d="' + line + '"/>' +
        '<circle class="np-chart-dot" cx="' + x(pts.length - 1).toFixed(1) + '" cy="' + y(last.index).toFixed(1) + '" r="3"/>' +
        '<text x="4" y="' + (y(max) + 4) + '">' + max.toFixed(0) + '</text><text x="4" y="' + (y(min) + 4) + '">' + min.toFixed(0) + '</text>' +
        '<text x="' + padL + '" y="' + (H - 8) + '">' + esc(first.date) + '</text><text x="' + (W - padR) + '" y="' + (H - 8) + '" text-anchor="end">' + esc(last.date) + '</text></svg>' +
        '<p class="g-meta">Latest <b>' + last.index.toLocaleString() + '</b> on ' + esc(last.date) + ' · <span class="' + (change > 0 ? 'g-up' : change < 0 ? 'g-down' : '') + '">' + sign + Math.abs(change).toFixed(2) + '%</span> over ' + pts.length + ' sessions</p>';
    } catch (_) { el.innerHTML = fail("The chart couldn't load. Reload the page to try again."); }
  }
  const hist = $('index-history');
  if (hist) { if (hist.open) drawChart(); hist.addEventListener('toggle', () => { if (hist.open) drawChart(); }); }

  // ── Refresh all ──────────────────────────────────────────────────────────
  $('refresh-all')?.addEventListener('click', async e => {
    const rb = e.currentTarget;
    rb.disabled = true; rb.textContent = 'Refreshing…';
    try { await fetch('/api/refresh-all', { method: 'POST' }); } catch (_) {}
    let n = 12;
    const t = setInterval(() => { rb.textContent = 'Refreshing… ' + (--n) + ' s'; if (n <= 0) { clearInterval(t); keepScroll(); location.reload(); } }, 1000);
  });
  try { const y = sessionStorage.getItem('npScroll'); if (y !== null) { sessionStorage.removeItem('npScroll'); window.scrollTo(0, parseInt(y, 10) || 0); } } catch (_) {}

  // ── NEPSE brief ──────────────────────────────────────────────────────────
  (() => {
    const out = $('brief-result'), btn = $('brief-btn'), rf = $('brief-refresh');
    if (!out || !btn) return;
    let poll = null, lastBrief = null;
    function render(d, secs) {
      if (d.brief) lastBrief = d;
      const gen = d.generating || secs != null;
      let html = '';
      if (gen) html += '<p class="g-state">Writing today’s brief' + (secs != null ? ', ' + secs + ' s' : '') + '. It runs on the server, so you can leave this page.</p>';
      if (!gen && d.last_attempt && d.last_attempt.status === 'failed') html += '<p class="g-note">The last attempt didn’t finish' + (d.last_attempt.at ? ' (' + esc(d.last_attempt.at) + ')' : '') + '. Showing the previous brief.</p>';
      if (d.brief) {
        if (d.stale && !gen) html += '<p class="g-meta">This is the brief from ' + esc(d.at || 'an earlier day') + '.</p>';
        html += mdToHtml(d.brief) + '<p class="g-ai">AI summary of the feeds' + (d.at ? ', written ' + esc(d.at) : '') + '. Check specifics before relying on them.</p>';
      } else if (!gen) html += '<p class="g-state">No brief yet today.</p>';
      out.innerHTML = html;
      btn.textContent = d.brief ? 'Write it again' : 'Write today’s brief';
      rf.hidden = !d.brief;
    }
    function startPoll() {
      if (poll) return;
      btn.disabled = true; rf.disabled = true;
      let tries = 0;
      poll = setInterval(async () => {
        tries++;
        try {
          const d = await (await fetch('/api/nepse/brief?view=nepse')).json();
          if (!d.generating) { clearInterval(poll); poll = null; render(d); btn.disabled = false; rf.disabled = false; return; }
          render(d, tries * 4);
        } catch (_) {}
        if (tries >= 120) { clearInterval(poll); poll = null; btn.disabled = false; rf.disabled = false; }
      }, 4000);
    }
    async function peek() { try { const d = await (await fetch('/api/nepse/brief?view=nepse')).json(); render(d); if (d.generating) startPoll(); } catch (_) {} }
    async function gen() { render(Object.assign({}, lastBrief || {}, { generating: true }), 0); try { await fetch('/api/nepse/brief?view=nepse&refresh=1'); } catch (_) {} startPoll(); }
    btn.addEventListener('click', gen); rf.addEventListener('click', gen);
    const box = $('daily-brief');
    if (box) { if (box.open) peek(); else box.addEventListener('toggle', function once() { if (box.open) { peek(); box.removeEventListener('toggle', once); } }); }
  })();

  // ── Record a trade, investable cash ──────────────────────────────────────
  const td = $('txn-date'); if (td) td.value = new Date().toISOString().split('T')[0];
  $('txn-form')?.addEventListener('submit', async function (e) {
    e.preventDefault();
    const btn = this.querySelector('button[type="submit"]'), msg = $('txn-msg');
    const k = $('txn-kind').value, symbol = $('txn-sym').value.trim().toUpperCase();
    const quantity = parseFloat($('txn-qty').value || '0');
    const price = k === 'bonus' ? 0 : parseFloat($('txn-price').value || '0');
    if (!symbol || !(quantity > 0)) { msg.textContent = 'Enter a symbol and a quantity.'; return; }
    btn.disabled = true; msg.textContent = 'Saving…';
    try {
      const d = await (await fetch('/api/nepse/transactions', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ kind: k, symbol, quantity, price, date: $('txn-date').value || '' }) })).json();
      if (d.ok) { msg.textContent = `Recorded: ${k} ${quantity} ${symbol}. Cash is now Rs ${Math.round(d.cash).toLocaleString('en-IN')}. Updating…`; keepScroll(); setTimeout(() => location.reload(), 600); }
      else { msg.textContent = d.error || "Couldn't save. Check the fields and try again."; btn.disabled = false; }
    } catch (_) { msg.textContent = "Couldn't save. Check your connection and try again."; btn.disabled = false; }
  });
  $('txn-kind')?.addEventListener('change', function () { const p = $('txn-price'); p.disabled = this.value === 'bonus'; if (p.disabled) p.value = ''; p.placeholder = this.value === 'dividend' ? 'Per share, after tax' : 'Price'; });
  document.querySelectorAll('.np-cashbtn').forEach(btn => btn.addEventListener('click', async () => {
    const inp = $('cash-input'), raw = inp.value.trim(), amount = parseFloat(raw || '0'), op = btn.dataset.op;
    if (raw === '' || isNaN(amount) || amount < 0 || (op !== 'set' && !(amount > 0))) { inp.focus(); return; }
    if (op === 'set' && !confirm('Set investable cash to Rs ' + Math.round(amount).toLocaleString('en-IN') + '? This replaces the current balance.')) return;
    try {
      const d = await (await fetch('/api/nepse/cash', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ op, amount }) })).json();
      if (d.ok) { $('cash-amt').textContent = Math.round(d.cash).toLocaleString('en-IN'); inp.value = ''; refreshMetrics(); }
    } catch (_) {}
  }));

  // ── Market news summary ──────────────────────────────────────────────────
  async function loadNewsSummary(refresh, tries = 0) {
    const out = $('ns-result');
    if (!out) return;
    out.hidden = false;
    if (!tries) out.innerHTML = state('', refresh ? 'Summarising again…' : 'Summarising…');
    try {
      const d = await (await fetch('/api/nepse/news-summary?mode=market&refresh=' + (refresh ? 1 : 0))).json();
      if (d.generating && tries < 24) setTimeout(() => loadNewsSummary(false, tries + 1), 5000);
      if (d.generating && !d.summary) out.innerHTML = state('', 'Writing today’s summary…');
      else if (d.summary) out.innerHTML = '<div class="g-prose">' + mdToHtml(d.summary) + '</div><p class="g-ai">AI summary' + (d.date ? ' from ' + esc(d.date) : '') + '. Check before relying on it.</p>';
      else out.innerHTML = fail("The summary isn't available right now. Try again later.");
    } catch (_) { out.innerHTML = fail("The summary isn't available right now. Try again later."); }
  }
  $('ns-btn')?.addEventListener('click', () => loadNewsSummary(false));
  $('ns-refresh')?.addEventListener('click', () => loadNewsSummary(true));

  // ── Suggestions (opportunities, rebalance, trim) ─────────────────────────
  const listHtml = items => items.length ? items.map(a => '<li>' + esc(a) + '</li>').join('') : '<li class="g-meta">Nothing to suggest.</li>';
  async function runActions(k, refresh) {
    const ul = $('act-' + k);
    if (ul && refresh) ul.innerHTML = '<li class="g-meta">Running ' + k + '…</li>';
    try {
      const d = await (await fetch('/api/nepse/actions?kind=' + k + (refresh ? '&refresh=1' : ''))).json();
      if (d.loading) return;
      if (ul) ul.innerHTML = listHtml(d.actions || []);
      decorateActions();
    } catch (_) { if (ul) ul.innerHTML = '<li class="g-meta">Couldn’t run. Try again later.</li>'; }
  }
  document.querySelectorAll('.np-act-refresh').forEach(b => b.addEventListener('click', () => runActions(b.dataset.kind, true)));
  $('suggest-all')?.addEventListener('click', async e => {
    const b = e.currentTarget, label = b.textContent;
    b.disabled = true; b.textContent = 'Running…';
    await runActions('opportunities', true); await runActions('rebalance', true); await runActions('trim', true);
    b.disabled = false; b.textContent = label;
  });

  // ── Price alerts ─────────────────────────────────────────────────────────
  async function loadAlerts() {
    try {
      const d = await (await fetch('/api/nepse/alerts')).json();
      const block = $('alerts-block'), list = $('alerts-list');
      if (!block || !list) return;
      const alerts = d.alerts || [];
      block.hidden = !alerts.length;
      if (!alerts.length) return;
      const banner = (d.loading ? '<p class="g-meta">Loading the latest prices; showing the last known ones.</p>' : '') +
        (d.triggered > 0 ? '<p class="g-note"><b>' + d.triggered + (d.triggered === 1 ? ' alert has' : ' alerts have') + ' reached its price.</b></p>' : '');
      list.innerHTML = banner + '<ul class="g-list">' + alerts.map(a => {
        const price = a.price != null ? Number(a.price).toFixed(2) : '—';
        return '<li class="g-row np-alert' + (a.triggered ? ' np-hit' : '') + '"><div><span class="g-row-t">' + esc(a.symbol) + ' ' + esc(a.condition) + ' ' + esc(a.target) + '</span>' +
          '<div class="g-row-s">Now ' + price + ' · ' + (a.triggered ? '<b>Reached</b>' : 'Watching') + (a.label ? ' · ' + esc(a.label) : '') + '</div></div>' +
          '<button type="button" class="g-link np-alert-del" data-id="' + esc(a.id) + '">Remove</button></li>';
      }).join('') + '</ul>';
      list.querySelectorAll('.np-alert-del').forEach(b => b.addEventListener('click', async () => { await fetch('/api/nepse/alerts/' + b.dataset.id, { method: 'DELETE' }); loadAlerts(); }));
    } catch (_) {}
  }
  function actionTarget(text) {
    const m = text.match(/(BOOK|SELL|CUT|DROP)\s+([A-Z][A-Z0-9]{1,9})/);
    if (!m) return null;
    const tm = text.match(/(?:~|near |toward )\s*([0-9][0-9,]*\.?[0-9]*)/);
    if (!tm) return null;
    const target = parseFloat(tm[1].replace(/,/g, ''));
    if (!(target > 0)) return null;
    const condition = (m[1] === 'CUT' || m[1] === 'DROP') ? 'below' : 'above';
    return { symbol: m[2], target, condition, label: text.trim() };
  }
  function decorateActions() {
    document.querySelectorAll('.np-actions li, #lk-result li').forEach(li => {
      if (li.querySelector('.np-alert-add')) return;
      const info = actionTarget(li.textContent);
      if (!info) return;
      const b = document.createElement('button');
      b.type = 'button'; b.className = 'g-link np-alert-add'; b.textContent = 'Alert me';
      b.addEventListener('click', async () => {
        try { await fetch('/api/nepse/alerts', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(info) }); b.textContent = 'Alert set'; b.disabled = true; loadAlerts(); }
        catch (_) { b.textContent = 'Couldn’t set alert'; }
      });
      li.append(' ', b);
    });
  }
  decorateActions();
  loadAlerts();

  // ── Live updates from the server ─────────────────────────────────────────
  document.addEventListener('nepse-data-updated', async event => {
    const key = event.detail?.key || '';
    if (key.startsWith('actions:')) runActions(key.split(':').at(-1), false);
    if (key === 'pulse') { const m = $('market-wrap'); if (m) m.innerHTML = await (await fetch('/api/nepse/market')).text(); }
    if (key === 'portfolio') {
      refreshMetrics();
      const s = $('sector-body'); if (s && s.dataset.loaded) s.innerHTML = await (await fetch('/api/nepse/sectors')).text();
      loadAlerts();
    }
  });

  // ── Portfolio research loads when opened ─────────────────────────────────
  const research = $('portfolio-research');
  function loadResearch() {
    if (!research?.open) return;
    [['alloc-body', '/api/nepse/allocation'], ['sector-body', '/api/nepse/sectors'], ['fund-body', '/api/nepse/fundamentals']].forEach(([id, url]) => {
      const el = $(id);
      if (!el || el.dataset.loaded) return;
      el.dataset.loaded = '1';
      fetch(url).then(r => r.text()).then(h => { el.innerHTML = h; }).catch(() => { el.innerHTML = fail("This couldn't load. Reload the page to try again."); });
    });
  }
  research?.addEventListener('toggle', loadResearch);
  loadResearch();

  // ── Holdings: sortable columns, trades under each row, breakeven ────────
  const tbl = $('holdings-table');
  if (tbl?.tBodies[0]) {
    const body = tbl.tBodies[0];
    const mains = () => [...body.rows].filter(r => r.dataset.tx);
    const num = t => parseFloat(t.replace(/−/g, '-').replace(/[^0-9.\-]/g, ''));
    [...tbl.tHead.rows[0].cells].forEach((th, i) => {
      let dir = 1;
      const b = document.createElement('button');
      b.type = 'button'; b.className = 'np-sort'; b.textContent = th.textContent;
      if (th.title) b.title = th.title;
      th.textContent = ''; th.append(b); th.setAttribute('aria-sort', 'none');
      b.addEventListener('click', () => {
        dir = -dir;
        const rows = mains().sort((x, y) => {
          const a = x.cells[i].textContent, c = y.cells[i].textContent, an = num(a), cn = num(c);
          return (!isNaN(an) && !isNaN(cn) ? an - cn : a.localeCompare(c)) * dir;
        });
        // Each holding's trades row travels with it.
        rows.forEach(r => body.append(r, $(r.dataset.tx)));
        [...tbl.tHead.rows[0].cells].forEach(h => h.setAttribute('aria-sort', 'none'));
        th.setAttribute('aria-sort', dir > 0 ? 'ascending' : 'descending');
      });
    });
    body.addEventListener('click', e => {
      const btn = e.target.closest('.np-expand');
      if (!btn) return;
      const open = btn.getAttribute('aria-expanded') !== 'true';
      btn.setAttribute('aria-expanded', open);
      $(btn.getAttribute('aria-controls')).hidden = !open;
    });

    const F = window.NepseFees;
    let ledger = [];
    try { ledger = JSON.parse($('np-ledger')?.textContent || '[]'); } catch (_) { /* table still works without it */ }
    if (F) {
      const holdings = mains().map(r => ({ symbol: r.dataset.sym, quantity: +r.dataset.qty, purchase_price: +r.dataset.avg, dividends: +r.dataset.div || 0 }));
      F.purchaseCosts(holdings, ledger).forEach((h, i) => {
        const row = mains()[i], years = F.holdingYears(h.acquiredDay);
        if (years != null) {
          const m = Math.round(years * 12);
          row.querySelector('[data-held]').textContent = 'held ' + (m >= 12 ? Math.floor(m / 12) + 'y ' : '') + (m % 12) + 'm';
        }
        if (h.invalid || !(h.quantity > 0) || !(h.purchase_price > 0)) return;
        try {
          const be = F.targetPrice({ quantity: h.quantity, investment: h.quantity * h.purchase_price + h.buyFees - h.dividends, taxPercent: F.cgtFor(years), targetPercent: 0 });
          const cell = row.querySelector('[data-breakeven]');
          cell.textContent = be.toLocaleString('en-IN', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
          if (h.uncertain) cell.title = 'Some purchase details are missing, so buying fees are estimated';
        } catch (_) { /* leave the dash */ }
      });
    }
  }
})();
