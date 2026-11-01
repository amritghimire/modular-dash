// IRD prizes: check a bill coupon against the stored draws, and list the draws.
(() => {
  const esc = s => String(s == null ? '' : s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const digits = s => String(s || '').replace(/\D/g, '');
  const fmtDate = iso => { if (!iso) return ''; try { return new Date(iso).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' }); } catch (_) { return String(iso).slice(0, 10); } };
  const daysLeft = iso => iso ? Math.ceil((new Date(iso) - new Date()) / 86400000) : null;
  const isOpen = d => { const dl = daysLeft(d.claim_deadline); return d.claim_open && (dl === null || dl >= 0); };
  let DRAWS = [];
  const input = document.getElementById('coupon-in'), out = document.getElementById('coupon-result');

  if (typeof loadFreshness === 'function') loadFreshness();
  document.querySelector('[data-ird-check]')?.addEventListener('click', e => refreshOne('ird', e.currentTarget));

  function check() {
    const q = digits(input.value);
    if (!q) { out.innerHTML = ''; return; }
    const matches = [];
    let hit = null;
    for (const d of DRAWS) {
      for (const w of d.winners || []) {
        const coupon = digits(w.coupon), official = digits(w.official_id);
        if ((coupon && coupon.startsWith(q)) || (official && official.startsWith(q))) matches.push({ d, w });
        if (coupon === q || official === q) { hit = { d, w }; break; }
      }
      if (hit) break;
    }
    if (hit) {
      const d = hit.d, dl = daysLeft(d.claim_deadline);
      out.innerHTML = '<div class="g-answer ird-win"><p><b>This coupon won: ' + esc(d.category_en || 'a prize') + ', rank ' + esc(hit.w.rank || '?') + '.</b></p>' +
        '<p class="g-meta">' + esc(d.title_en || '') + '</p>' +
        (isOpen(d) ? '<p>Claim by <b>' + fmtDate(d.claim_deadline) + '</b>' + (dl != null ? ', ' + dl + ' days left' : '') + '. Take the original bill to your tax office or claim on prize.ird.gov.np.</p>'
          : '<p>The claim window for this draw has closed.</p>') + '</div>';
    } else if (matches.length) {
      out.innerHTML = '<p class="g-meta">' + matches.length + (matches.length === 1 ? ' winning coupon starts' : ' winning coupons start') + ' with ' + esc(q) + ': ' +
        matches.slice(0, 6).map(({ w }) => '<span class="ird-coupon">' + esc(w.coupon || w.official_id || '') + '</span>').join(' ') + (matches.length > 6 ? '…' : '') + '. Keep typing to narrow it down.</p>';
    } else if (q.length < 12) {
      out.innerHTML = '<p class="g-meta">No winning coupon starts with ' + esc(q) + '.</p>';
    } else {
      out.innerHTML = '<p class="g-state">Not a winner in the listed draws. New draws are added each period, so check again later.</p>';
    }
  }

  function drawRow(d) {
    const dl = daysLeft(d.claim_deadline);
    const coupons = (d.winners || []).map(w => '<span class="ird-coupon" title="rank ' + esc(w.rank || '') + '">' + esc(w.coupon || '') + '</span>').join(' ');
    return '<details class="g-disclose ird-draw"><summary><span class="ird-draw-t"><b>' + esc(d.category_en || 'Prize') + '</b> · ' + esc(d.title_en || '') +
      '<span class="g-meta"> · ' + (d.from ? fmtDate(d.from) : '') + ' to ' + (d.to ? fmtDate(d.to) : '') + '</span></span>' +
      '<span class="ird-status">' + (isOpen(d) ? '<b>Claim open</b>' + (dl != null ? ', ' + dl + ' days left' : '') : 'Claim closed') + '</span></summary>' +
      '<p class="g-meta">' + esc(d.title_ne || '') + ' · ' + Math.max(d.winner_count || 0, (d.winners || []).length) + ' winning coupons · published ' + fmtDate(d.published_at) + ' · claim by ' + fmtDate(d.claim_deadline) + (d.fiscal_year ? ' · FY ' + esc(d.fiscal_year) : '') + '</p>' +
      '<p class="ird-coupons">' + coupons + '</p></details>';
  }

  async function load() {
    const el = document.getElementById('draws');
    try {
      DRAWS = (await (await fetch('/api/ird-prizes')).json()).draws || [];
      el.innerHTML = DRAWS.length ? DRAWS.map(drawRow).join('') : '<p class="g-state empty">No prize draws yet. Use Check now above to fetch them.</p>';
      if (input.value) check();
    } catch (_) { el.innerHTML = '<p class="g-state error">The draws couldn’t load. Reload the page to try again.</p>'; }
  }

  let timer;
  input.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(check, 120); });
  document.querySelector('[data-ird-form]').addEventListener('submit', e => { e.preventDefault(); check(); });
  load();
})();
