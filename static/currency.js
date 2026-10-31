// Currency analysis: the value row and the entries table, from /api/plugins/currency-analysis.
(() => {
  const esc = s => String(s == null ? '' : s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const fmt = (n, d = 2) => (Number(n) || 0).toLocaleString('en-US', { minimumFractionDigits: d, maximumFractionDigits: d });
  const has = n => n !== null && n !== undefined && Number.isFinite(Number(n));
  const MINUS = '−';
  const rs = (n, d = 2) => (Number(n) < 0 ? MINUS : '') + 'Rs ' + fmt(Math.abs(n), d);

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
  }

  async function load() {
    let data;
    try {
      const res = await fetch('/api/plugins/currency-analysis');
      data = await res.json();
    } catch (_) { return fail("Couldn't load your entries. Check your connection and reload the page."); }
    if (!data || !data.success) return fail("Couldn't load your entries. Reload the page to try again.");

    const entries = data.entries || [];
    const s = data.summary || {};
    const rate = has(s.current_forex_rate) ? Number(s.current_forex_rate) : null;
    const balance = Number(s.total_usd_balance) || 0;

    setValue('balance', '$' + fmt(balance), entries.length + (entries.length === 1 ? ' entry' : ' entries'));
    if (rate) {
      setValue('rate', fmt(rate), 'Nepal Rastra Bank, latest');
      setValue('worth', rs(balance * rate, 0), 'USD held at today’s rate');
    } else {
      setValue('rate', '—', 'Rate unavailable. It appears after the next NRB update.');
      setValue('worth', '—', 'Needs today’s rate');
    }
    const count = document.querySelector('[data-cur-count]');
    if (count) count.textContent = entries.length ? entries.length + ' total' : '';

    if (!entries.length) {
      document.getElementById('content').innerHTML = '<p class="g-state empty">No entries yet. Add USD income or record a conversion from <a href="/">Today</a>.</p>';
      return;
    }
    const cell = (v, d) => has(v) ? fmt(v, d) : '<span class="g-meta">—</span>';
    const rows = entries.map(e => {
      const income = e.entry_type === 'income';
      const npr = income ? e.npr_as_of_that_day : e.amount_npr;
      return '<tr>' +
        '<td>' + esc(e.entry_date) + '</td>' +
        '<td>' + (income ? 'USD income' : 'Converted to NPR' + (has(e.conversion_rate) ? ' at ' + fmt(e.conversion_rate) : '')) +
          (e.description ? '<div class="g-cell-s">' + esc(e.description) + '</div>' : '') + '</td>' +
        '<td class="n">$' + fmt(e.amount_usd) + '</td>' +
        '<td class="n">' + cell(e.available_rate) + '</td>' +
        '<td class="n">' + (has(npr) ? 'Rs ' + fmt(npr, 0) : '<span class="g-meta">—</span>') + '</td>' +
        '<td class="n">$' + fmt(e.running_usd_balance) + '</td>' +
        '</tr>';
    }).join('');
    document.getElementById('content').innerHTML =
      '<div class="g-scroll"><table class="g-table cur-table"><thead><tr>' +
      '<th>Date</th><th>Entry</th><th class="n">USD</th><th class="n">NRB rate that day</th><th class="n">NPR that day</th><th class="n">USD left</th>' +
      '</tr></thead><tbody>' + rows + '</tbody></table></div>';
  }

  load();
})();
