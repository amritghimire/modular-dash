// Settings: one section at a time (from the URL hash), each loaded the first time it
// opens, and every change saved as it is made with one quiet "Saved" status.
(() => {
    const root = document.querySelector('[data-settings]');
    if (!root) return;
    const $ = (selector, scope = document) => scope.querySelector(selector);
    const $$ = (selector, scope = document) => [...scope.querySelectorAll(selector)];
    const ADMIN = root.dataset.admin === 'true';
    const ico = name => `<svg class="g-ico sm" aria-hidden="true"><use href="/static/icons.svg?v=${root.dataset.v}#${name}"></use></svg>`;
    const esc = s => String(s == null ? '' : s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
    const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;

    // A request that throws with the server's own message when it fails.
    async function req(url, method = 'GET', body) {
        const options = { method };
        if (body !== undefined) {
            if (body instanceof FormData || body instanceof ArrayBuffer) options.body = body;
            else { options.headers = { 'Content-Type': 'application/json' }; options.body = JSON.stringify(body); }
            if (body instanceof ArrayBuffer) options.headers = { 'Content-Type': 'application/zip' };
        }
        const response = await fetch(url, options);
        let data = {};
        try { data = await response.json(); } catch (_) { /* empty body */ }
        if (!response.ok || data.success === false || data.ok === false) throw new Error(data.error || 'request failed');
        return data;
    }

    // ── One save model: "Saving…", then "Saved", or an error with Retry ────────
    const status = $('[data-save]');
    let retry = null, hideTimer = null;
    async function save(run) {
        clearTimeout(hideTimer);
        status.hidden = false;
        status.dataset.state = 'saving';
        status.textContent = 'Saving…';
        try {
            const result = await run();
            retry = null;
            status.dataset.state = 'saved';
            status.innerHTML = ico('check') + 'Saved';
            hideTimer = setTimeout(() => { status.hidden = true; }, 2500);
            return result;
        } catch (error) {
            retry = run;
            status.dataset.state = 'error';
            status.innerHTML = 'Couldn\'t save. Check your connection. <button type="button" class="g-link" data-save-retry>Retry</button>';
            throw error;
        }
    }
    const quietly = promise => promise.catch(() => {});
    status.addEventListener('click', event => {
        if (event.target.closest('[data-save-retry]') && retry) quietly(save(retry));
    });

    // ── Sections ──────────────────────────────────────────────────────────────
    const ALIASES = {
        'portfolio-settings': 'portfolio', 'ai-settings': 'ai', 'news-audio-settings': 'news-audio',
        'system-health': 'system', 'market-settings': 'market', 'other-settings': 'market',
        'dashboard-layout': 'dashboard', 'setup-interests': 'setup',
    };
    const sections = new Map($$('[data-sec]').map(el => [el.dataset.sec, el]));
    const first = sections.keys().next().value;
    const loaded = new Set();
    function sectionFor(hash) {
        const key = hash.replace(/^#/, '');
        if (/^routine-\d+/.test(key)) return 'routines';
        const name = ALIASES[key] || key;
        return sections.has(name) ? name : null;
    }
    function show(key, { scroll = false } = {}) {
        for (const [name, el] of sections) el.hidden = name !== key;
        $$('[data-sec-link]').forEach(a => (a.dataset.secLink === key ? a.setAttribute('aria-current', 'page') : a.removeAttribute('aria-current')));
        $('#set-pick').value = key;
        if (!loaded.has(key)) { loaded.add(key); LOADERS[key]?.(); }
        if (scroll) window.scrollTo({ top: 0 });
    }
    function fromHash(scroll) {
        const key = sectionFor(location.hash) || first;
        show(key, { scroll });
        if (key === 'routines') readRoutineHash();
    }
    window.addEventListener('hashchange', () => fromHash(true));
    $('#set-pick').addEventListener('change', event => { location.hash = event.target.value; });

    // ── Setup ─────────────────────────────────────────────────────────────────
    const STEPS = [
        ['portfolio', 'Add your portfolio', 'portfolio'],
        ['watchlist', 'Choose a NEPSE watchlist', 'market'],
        ['model', 'Pick an AI model', 'ai', true],
        ['news_desks', 'Switch on news sources', 'news-sources', true],
        ['interests', 'Follow a few news interests', 'setup'],
        ['notifications', 'Turn on browser notifications', 'system'],
    ];
    async function loadSetup() {
        const list = $('[data-setup-list]');
        try {
            const data = await req('/api/setup/status');
            const done = data.onboarding || {};
            list.innerHTML = STEPS.filter(step => ADMIN || !step[3]).map(([key, text, target]) => {
                const end = done[key] ? '<span class="g-meta">Done</span>' : `<a class="g-link" href="#${target}">Set up</a>`;
                return `<li><span${done[key] ? '' : ' class="g-set-todo"'}>${text}</span>${end}</li>`;
            }).join('');
        } catch (_) {
            list.innerHTML = '<li class="g-state error">Couldn\'t check your setup. Reload the page to try again.</li>';
        }
    }

    let interests = [], followed = new Set();
    const INTEREST_KINDS = { topic: 'Topic', sector: 'Sector', company: 'Company', source: 'Source' };
    function renderInterests() {
        const q = $('[data-interest-q]').value.trim().toLowerCase();
        const kind = $('[data-interest-kind]').value;
        const pool = interests.filter(item => !kind || item.kind === kind);
        let shown, summary;
        if (q) {
            shown = pool.filter(item => item.label.toLowerCase().includes(q)).slice(0, 30);
            summary = shown.length ? '' : 'Nothing matches. Try another word.';
        } else {
            shown = pool.filter(item => followed.has(item.id));
            summary = shown.length
                ? `You follow ${plural(followed.size, 'interest', 'interests')}. Search to add more.`
                : 'You don\'t follow anything yet. Search, or start with these.';
            if (!shown.length) shown = pool.slice(0, 8);
        }
        $('[data-interest-summary]').textContent = summary;
        $('[data-interest-list]').innerHTML = shown.map(item =>
            `<li><label class="g-check"><input type="checkbox" data-interest="${esc(item.id)}"${followed.has(item.id) ? ' checked' : ''}> ${esc(item.label)}</label><span class="g-meta">${INTEREST_KINDS[item.kind]}</span></li>`).join('');
    }
    async function loadInterests() {
        try {
            const [current, options] = await Promise.all([req('/api/news/interests'), req('/api/news/interests/options')]);
            followed = new Set((current.items || []).filter(item => item.followed).map(item => item.kind + ':' + item.value));
            const groups = { topic: options.topics, sector: options.sectors, company: options.companies, source: options.sources };
            interests = Object.entries(groups).flatMap(([kind, items]) => (items || []).map(item => {
                const value = item.value || item.key;
                return { kind, value, id: kind + ':' + value, label: item.label || value };
            }));
            renderInterests();
        } catch (_) {
            $('[data-interest-summary]').textContent = 'Couldn\'t load interests. Reload the page to try again.';
        }
    }
    $('[data-interest-q]')?.addEventListener('input', renderInterests);
    $('[data-interest-kind]')?.addEventListener('change', renderInterests);
    $('[data-interest-list]')?.addEventListener('change', event => {
        const box = event.target.closest('[data-interest]');
        if (!box) return;
        const item = interests.find(i => i.id === box.dataset.interest);
        quietly(save(async () => {
            await req('/api/news/interests', 'PUT', { kind: item.kind, value: item.value, followed: box.checked });
            box.checked ? followed.add(item.id) : followed.delete(item.id);
        }).catch(() => { box.checked = !box.checked; }));
    });

    // ── News sources ──────────────────────────────────────────────────────────
    let sources = [];
    const DESKS = { nepal: 'National', business: 'Market', world: 'World', technology: 'Technology' };
    function ago(iso) {
        if (!iso) return 'never';
        const minutes = Math.max(0, Math.round((Date.now() - new Date(iso).getTime()) / 60000));
        if (minutes < 2) return 'just now';
        if (minutes < 60) return minutes + ' min ago';
        const hours = Math.floor(minutes / 60);
        return hours < 48 ? hours + ' h ago' : Math.floor(hours / 24) + ' days ago';
    }
    function sourceState(s) {
        if (s.consecutive_failures > 0) {
            const why = s.error_category === 'http_forbidden' ? 'the site refused access' : (s.error_category || '').replaceAll('_', ' ');
            return `Failing${why ? ': ' + esc(why) : ''}`;
        }
        return s.last_success_at ? 'Updated ' + ago(s.last_success_at) : 'Not checked yet';
    }
    function renderSources() {
        const q = $('[data-src-q]').value.trim().toLowerCase();
        const desk = $('[data-src-desk]').value, showing = $('[data-src-show]').value;
        const keep = s => (!desk || s.desk === desk) && (!q || `${s.name} ${s.key}`.toLowerCase().includes(q)) && (
            !showing || (showing === 'followed' && s.followed) || (showing === 'muted' && s.muted)
            || (showing === 'failing' && s.enabled && s.consecutive_failures > 0) || (showing === 'off' && !s.enabled));
        const visible = sources.filter(keep);
        const on = sources.filter(s => s.enabled).length;
        const failing = sources.filter(s => s.enabled && s.consecutive_failures > 0).length;
        const health = failing ? `${failing} need attention` : 'all healthy';
        $('[data-src-summary]').textContent = (ADMIN ? `${on} of ${sources.length} on for everyone` : plural(sources.length, 'source', 'sources'))
            + ' · ' + health + (visible.length < sources.length ? ` · showing ${visible.length}` : '');
        $('[data-src-list]').innerHTML = visible.length ? visible.map(s => {
            const pref = s.followed ? 'follow' : s.muted ? 'mute' : 'normal';
            const select = `<select class="g-input" aria-label="${esc(s.name)} in your feed" data-src-pref>${[['follow', 'Follow'], ['normal', 'Normal'], ['mute', 'Mute']].map(([v, l]) => `<option value="${v}"${v === pref ? ' selected' : ''}>${l}</option>`).join('')}</select>`;
            const toggle = s.can_toggle ? `<label class="g-check"><input type="checkbox" data-src-on${s.enabled ? ' checked' : ''}> On<span class="g-sr"> for everyone: ${esc(s.name)}</span></label>` : '';
            const refresh = s.can_toggle ? `<button type="button" class="g-btn ghost sm" data-src-refresh aria-label="Refresh ${esc(s.name)} now">${ico('refresh-cw')}</button>` : '';
            const dim = s.muted || !s.enabled ? ' class="g-stale"' : '';
            return `<li data-source="${esc(s.key)}"><div${dim}><span class="g-set-t">${esc(s.name)}</span><span class="g-meta">${esc(DESKS[s.desk] || s.desk)} · ${s.opt_in && s.muted ? 'Opt-in, choose Normal or Follow to see it · ' : ''}${sourceState(s)}</span></div><div class="g-set-ctl">${toggle}${select}${refresh}</div></li>`;
        }).join('') : '<li class="g-state">No sources match. Clear the search or pick another desk.</li>';
    }
    async function loadSources() {
        try {
            sources = (await req('/api/news/sources')).sources || [];
            renderSources();
        } catch (_) {
            $('[data-src-summary]').textContent = 'Couldn\'t load news sources. Reload the page to try again.';
        }
    }
    ['[data-src-q]', '[data-src-desk]', '[data-src-show]'].forEach(sel => $(sel)?.addEventListener(sel === '[data-src-q]' ? 'input' : 'change', renderSources));
    $('[data-src-list]')?.addEventListener('change', event => {
        const row = event.target.closest('[data-source]');
        if (!row) return;
        const source = sources.find(s => s.key === row.dataset.source);
        let body;
        if (event.target.matches('[data-src-on]')) body = { source_key: source.key, enabled: event.target.checked };
        else {
            const v = event.target.value;
            body = { source_key: source.key, followed: v === 'follow', muted: v === 'mute' };
        }
        quietly(save(async () => { await req('/api/news/sources', 'PUT', body); await loadSources(); }).catch(renderSources));
    });
    $('[data-src-list]')?.addEventListener('click', async event => {
        const button = event.target.closest('[data-src-refresh]');
        if (!button) return;
        const key = button.closest('[data-source]').dataset.source;
        button.disabled = true;
        try { await req(`/api/news/sources/${encodeURIComponent(key)}/refresh`, 'POST'); await loadSources(); }
        catch (_) { button.disabled = false; button.setAttribute('aria-label', 'Refresh failed. Try again'); }
    });

    // Mark everything older than a week as read, after a confirmation.
    const olderBox = $('[data-read-older-confirm]');
    root.addEventListener('click', async event => {
        if (event.target.closest('[data-read-older]')) {
            const date = new Date(Date.now() - 7 * 86400000).toLocaleDateString('en', { day: 'numeric', month: 'short' });
            $('[data-read-older-q]').textContent = `Mark every story from before ${date} as read? This can't be undone.`;
            olderBox.hidden = false;
            $('[data-read-older-yes]', olderBox).focus();
        } else if (event.target.closest('[data-read-older-no]')) {
            olderBox.hidden = true;
            $('[data-read-older]').focus();
        } else if (event.target.closest('[data-read-older-yes]')) {
            const button = event.target.closest('[data-read-older-yes]');
            button.disabled = true;
            try {
                await save(() => req('/api/news/read-older', 'POST', { days: 7 }));
                $('[data-read-older-q]').textContent = 'Done. Stories older than a week are marked as read.';
                button.hidden = true;
                $('[data-read-older-no]').textContent = 'Close';
            } catch (_) { button.disabled = false; }
        }
    });

    // ── News audio: the language is saved per user, voice and speed per browser ──
    function rememberLanguage(language) {
        try {
            const prefs = JSON.parse(localStorage.getItem('mdOfflineTts') || '{}') || {};
            prefs.language = language;
            localStorage.setItem('mdOfflineTts', JSON.stringify(prefs));
        } catch (_) { /* storage blocked: the player plays both languages */ }
    }
    $('[data-listen-lang]')?.addEventListener('change', event => {
        rememberLanguage(event.target.value);
        quietly(save(() => req('/api/onboarding', 'POST', { listen_lang: event.target.value })));
    });
    $('[data-tts-settings]')?.addEventListener('change', event => {
        if (event.target.matches('[data-tts-enabled], [data-tts-speaker], [data-tts-speed]')) quietly(save(async () => {}));
    });

    // ── Portfolio ─────────────────────────────────────────────────────────────
    const num = n => Number(n).toLocaleString('en-IN', { maximumFractionDigits: 2 });
    function renderLedger(data) {
        const txns = data.transactions || [], holds = data.holdings || [];
        $('[data-pf-summary]').textContent = txns.length
            ? `${plural(txns.length, 'transaction', 'transactions')}, ${plural(holds.length, 'holding', 'holdings')}.`
            : 'No transactions yet. Record your first trade below, or import your history.';
        $('[data-tx-count]').textContent = txns.length;
        $('[data-hold-count]').textContent = holds.length;
        $('#tx-body').innerHTML = txns.length ? txns.map((t, i) =>
            `<tr><td>${esc(t.date) || '–'}</td><td>${esc(t.kind[0].toUpperCase() + t.kind.slice(1))}</td><td><b>${esc(t.symbol)}</b></td><td class="n">${num(t.quantity)}</td><td class="n">${t.price ? num(t.price) : '–'}</td><td class="n"><button type="button" class="g-link" data-tx-del="${i}" aria-label="Delete ${esc(t.kind)} of ${esc(t.symbol)} on ${esc(t.date)}">Delete</button></td></tr>`).join('')
            : '<tr><td colspan="6">No transactions yet.</td></tr>';
        $('#hold-body').innerHTML = holds.length ? holds.map(h =>
            `<tr><td><b>${esc(h.symbol)}</b></td><td class="n">${num(h.quantity)}</td><td class="n">${num(h.purchase_price || 0)}</td></tr>`).join('')
            : '<tr><td colspan="3">No holdings yet.</td></tr>';
    }
    async function loadLedger() {
        try { renderLedger(await req('/api/nepse/transactions')); }
        catch (_) { $('[data-pf-summary]').textContent = 'Couldn\'t load your ledger. Reload the page to try again.'; }
    }
    function loadPortfolio() {
        const date = $('#tx-date');
        date.max = new Date().toISOString().slice(0, 10);
        if (!date.value) date.value = date.max;
        loadLedger();
    }
    $('#tx-add')?.addEventListener('click', () => {
        const msg = $('[data-tx-msg]');
        const kind = $('#tx-kind').value, symbol = $('#tx-symbol').value.trim().toUpperCase();
        const quantity = parseFloat($('#tx-qty').value), price = parseFloat($('#tx-price').value) || 0, date = $('#tx-date').value;
        if (!symbol || !(quantity > 0)) { msg.textContent = 'Enter a symbol and a quantity above zero.'; return; }
        if (!/^\d{4}-\d{2}-\d{2}$/.test(date) || date > $('#tx-date').max) { msg.textContent = 'Enter the trade date. It can\'t be in the future.'; return; }
        msg.textContent = '';
        quietly(save(async () => {
            renderLedger(await req('/api/nepse/transactions', 'POST', { kind, symbol, quantity, price, date }));
            ['#tx-symbol', '#tx-qty', '#tx-price'].forEach(id => { $(id).value = ''; });
            msg.textContent = `Recorded: ${kind} ${num(quantity)} ${symbol}.`;
        }));
    });
    $('#tx-body')?.addEventListener('click', event => {
        const button = event.target.closest('[data-tx-del]');
        if (!button || !confirm('Delete this transaction? Holdings are worked out again without it.')) return;
        quietly(save(async () => renderLedger(await req('/api/nepse/transactions/' + button.dataset.txDel, 'DELETE'))));
    });

    // Import from MeroShare / TMS exports: preview on every change, replace on confirm.
    (() => {
        let files = [];
        const input = $('#bi-files'), drop = $('#bi-drop'), result = $('#bi-result'), actions = $('#bi-actions'), apply = $('#bi-apply');
        if (!input) return;
        const form = () => { const f = new FormData(); files.forEach(file => f.append('files', file, file.name)); return f; };
        const note = (cls, text) => `<p class="g-state${cls ? ' ' + cls : ''}">${esc(text)}</p>`;
        function render(d) {
            let html = '<ul class="g-list g-set-list">' + d.files.map(f => f.kind
                ? `<li><span>${esc(f.label)}</span><span class="g-meta">${f.rows} rows · ${esc(f.name)}</span></li>`
                : `<li><span>${esc(f.name)}</span><span class="g-meta">Not read: ${esc(f.error)}</span></li>`).join('') + '</ul>';
            d.missing.forEach(m => { html += `<p class="g-meta">${m.optional ? 'Optional' : 'Recommended'}: add ${esc(m.label)} for ${esc(m.why)}.</p>`; });
            if (d.blocked) html += `<p class="g-note">${esc(d.blocked)}</p>`;
            d.warnings.forEach(w => { html += `<p class="g-note">${esc(w)}</p>`; });
            if (d.holdings.length) {
                const range = d.first_date ? `, ${d.first_date} to ${d.last_date}` : '';
                html += `<p>${plural(d.transaction_count, 'transaction', 'transactions')}${esc(range)} give ${plural(d.holdings.length, 'holding', 'holdings')}:</p>`
                    + '<div class="g-scroll"><table class="g-table"><thead><tr><th>Symbol</th><th class="n">Quantity</th><th class="n">Average cost</th><th>Priced from</th></tr></thead><tbody>'
                    + d.holdings.map(h => `<tr><td><b>${esc(h.symbol)}</b></td><td class="n">${num(h.quantity)}</td><td class="n">${num(h.avg_cost)}</td><td>${esc(h.cost_from.join(', '))}</td></tr>`).join('')
                    + '</tbody></table></div>';
            }
            result.innerHTML = html;
            actions.hidden = false;
            apply.hidden = Boolean(d.blocked);
        }
        async function preview() {
            if (!files.length) { result.innerHTML = ''; actions.hidden = true; return; }
            result.innerHTML = note('', 'Reading files…');
            try { render(await req('/api/nepse/import/preview', 'POST', form())); }
            catch (e) { result.innerHTML = note('error', e.message === 'request failed' ? 'Couldn\'t read these files.' : e.message); actions.hidden = false; apply.hidden = true; }
        }
        const add = list => { for (const file of list) if (!files.some(f => f.name === file.name && f.size === file.size)) files.push(file); preview(); };
        input.addEventListener('change', () => { add(input.files); input.value = ''; });
        drop.addEventListener('dragover', e => { e.preventDefault(); drop.classList.add('on'); });
        drop.addEventListener('dragleave', () => drop.classList.remove('on'));
        drop.addEventListener('drop', e => { e.preventDefault(); drop.classList.remove('on'); add(e.dataTransfer.files); });
        $('#bi-clear').addEventListener('click', () => { files = []; preview(); });
        apply.addEventListener('click', async () => {
            if (!confirm('Replace your whole ledger with the imported one? Cash is not changed. Download a backup first if you may want the old ledger back.')) return;
            apply.disabled = true;
            try {
                const d = await save(() => req('/api/nepse/import/apply', 'POST', form()));
                files = [];
                result.innerHTML = note('', `Imported ${plural(d.count, 'transaction', 'transactions')}, ${plural(d.positions, 'holding', 'holdings')}.`);
                actions.hidden = true;
                loadLedger();
            } catch (_) { /* the status shows Retry */ } finally { apply.disabled = false; }
        });
    })();

    // Paste a CSV, see the rows, then confirm before the ledger is replaced.
    let csvPlan = null;
    $('#csv-preview')?.addEventListener('click', () => {
        const out = $('#csv-result');
        const lines = $('#csv-text').value.split(/\r?\n/).map(l => l.trim()).filter(Boolean);
        const cells = line => line.split(',').map(c => c.trim().replace(/^"|"$/g, ''));
        const header = lines.length ? cells(lines[0]).map(h => h.toLowerCase()) : [];
        const rows = lines.slice(1).map(cells);
        csvPlan = null;
        if (!header.includes('symbol') || !rows.length) {
            out.innerHTML = '<p class="g-state error">Start with a row of column names, including symbol, then one row per trade or holding.</p>';
            return;
        }
        const history = header.includes('transaction_type');
        csvPlan = { url: history ? '/api/nepse/transactions/csv' : '/api/nepse/portfolio/csv', csv: lines.join('\n') };
        const cols = header.slice(0, 7);
        out.innerHTML = `<p>${plural(rows.length, history ? 'transaction' : 'holding', history ? 'transactions' : 'holdings')} found${rows.length > 8 ? '; the first 8 are below' : ''}.</p>`
            + '<div class="g-scroll"><table class="g-table"><thead><tr>' + cols.map(c => `<th>${esc(c.replaceAll('_', ' '))}</th>`).join('') + '</tr></thead><tbody>'
            + rows.slice(0, 8).map(r => '<tr>' + cols.map((_, i) => `<td>${esc(r[i] || '')}</td>`).join('') + '</tr>').join('') + '</tbody></table></div>'
            + `<div class="g-confirm"><p>Replace your whole ledger with ${history ? 'these transactions' : 'these holdings as buys'}? Download a backup first if you may want the old ledger back.</p><button type="button" class="g-btn sm" data-csv-yes>Replace my ledger</button><button type="button" class="g-btn ghost sm" data-csv-no>Cancel</button></div>`;
    });
    $('#csv-result')?.addEventListener('click', async event => {
        const out = $('#csv-result');
        if (event.target.closest('[data-csv-no]')) { out.innerHTML = ''; csvPlan = null; return; }
        const yes = event.target.closest('[data-csv-yes]');
        if (!yes || !csvPlan) return;
        yes.disabled = true;
        try {
            const d = await save(() => req(csvPlan.url, 'POST', { csv: csvPlan.csv }));
            $('#csv-text').value = '';
            out.innerHTML = `<p class="g-state">Imported${d.count != null ? ' ' + plural(d.count, 'transaction', 'transactions') : ''}${d.positions != null ? ', ' + plural(d.positions, 'holding', 'holdings') : ''}.</p>`;
            csvPlan = null;
            loadLedger();
        } catch (e) {
            yes.disabled = false;
            if (e.message !== 'request failed') out.insertAdjacentHTML('beforeend', `<p class="g-state error">${esc(e.message)}</p>`);
        }
    });

    // ── Market ────────────────────────────────────────────────────────────────
    $('[data-follows-nepse]')?.addEventListener('change', event => {
        const on = event.target.checked;
        document.documentElement.classList.toggle('g-no-money', !on);
        quietly(save(() => req('/api/onboarding', 'POST', { follows_nepse: on })).catch(() => {
            event.target.checked = !on;
            document.documentElement.classList.toggle('g-no-money', on);
        }));
    });
    $('[data-watchlist]')?.addEventListener('change', event => {
        quietly(save(async () => {
            const d = await req('/api/nepse/watchlist', 'POST', { tickers: event.target.value });
            event.target.value = (d.tickers || []).join(', ');
        }));
    });
    $$('[data-price]').forEach(box => box.addEventListener('change', () => {
        quietly(save(() => req('/api/purchase-prices', 'POST', { [box.id]: box.value.trim() })));
    }));
    function renderAlerts(alerts) {
        $('#al-list').innerHTML = (alerts || []).length ? alerts.map(a => {
            const now = a.price != null ? ' · now ' + Number(a.price).toFixed(2) : '';
            const state = a.triggered ? '<b>Reached</b>' : 'Watching';
            return `<li><div><span class="g-set-t">${esc(a.symbol)} ${a.condition === 'below' ? 'falls below' : 'rises above'} ${esc(a.target)}</span><span class="g-meta">${state}${now}</span></div><button type="button" class="g-link" data-al-del="${a.id}" aria-label="Delete the ${esc(a.symbol)} alert">Delete</button></li>`;
        }).join('') : '<li class="g-state">No alerts yet.</li>';
    }
    const loadAlerts = async () => { try { renderAlerts((await req('/api/nepse/alerts')).alerts); } catch (_) { $('#al-list').innerHTML = '<li class="g-state error">Couldn\'t load your alerts.</li>'; } };
    $('#al-add')?.addEventListener('click', () => {
        const symbol = $('#al-symbol').value.trim().toUpperCase(), target = parseFloat($('#al-target').value);
        if (!symbol || !(target > 0)) { $('[data-al-msg]').textContent = 'Enter a symbol and a price above zero.'; return; }
        $('[data-al-msg]').textContent = '';
        quietly(save(async () => {
            await req('/api/nepse/alerts', 'POST', { symbol, condition: $('#al-cond').value, target, label: 'manual' });
            $('#al-symbol').value = ''; $('#al-target').value = '';
            await loadAlerts();
        }));
    });
    $('#al-list')?.addEventListener('click', event => {
        const button = event.target.closest('[data-al-del]');
        if (!button || !confirm('Delete this alert?')) return;
        quietly(save(async () => { await req('/api/nepse/alerts/' + button.dataset.alDel, 'DELETE'); await loadAlerts(); }));
    });
    async function loadMarket() {
        loadAlerts();
        try { $('[data-watchlist]').value = ((await req('/api/nepse/watchlist')).tickers || []).join(', '); } catch (_) { /* left blank */ }
    }

    // ── Today page: show, hide and reorder sections, saved on each change ─────
    const sectionsBox = $('[data-sections]');
    const saveHidden = () => save(() => req('/api/dashboard/widgets', 'PUT', { hidden: $$('li', sectionsBox).filter(li => !$('input', li).checked).map(li => li.dataset.id) }));
    const saveOrder = () => save(() => req('/api/layout/home', 'PUT', { order: $$('li', sectionsBox).map(li => li.dataset.id), collapsed: {} }));
    sectionsBox?.addEventListener('change', () => quietly(saveHidden()));
    sectionsBox?.addEventListener('click', event => {
        const move = event.target.closest('[data-move]');
        if (!move) return;
        const row = move.closest('li'), up = move.dataset.move === '-1';
        const sibling = up ? row.previousElementSibling : row.nextElementSibling;
        if (!sibling) return;
        up ? sibling.before(row) : sibling.after(row);
        move.focus();
        quietly(saveOrder());
    });
    $('[data-sections-reset]')?.addEventListener('click', () => {
        $$('.g-edit-list', sectionsBox).forEach(list => [...list.children].sort((a, b) => a.dataset.default - b.dataset.default).forEach(li => list.append(li)));
        $$('input', sectionsBox).forEach(box => { box.checked = true; });
        quietly(Promise.all([saveHidden(), saveOrder()]));
    });
    async function loadWeather() {
        try { $('[data-wx-current]').textContent = 'Showing ' + ((await req('/api/weather/location')).label || 'Kathmandu') + '.'; } catch (_) { /* keep the default line */ }
    }
    $('#wx-city')?.addEventListener('change', event => {
        const city = event.target.value.trim();
        if (!city) return;
        quietly(save(async () => {
            const d = await req('/api/weather/location', 'POST', { city });
            event.target.value = '';
            $('[data-wx-current]').textContent = 'Showing ' + d.label + '.';
        }).catch(() => { $('[data-wx-current]').textContent = `Couldn't find ${city}. Try a nearby larger city.`; }));
    });
    $('[data-wx-reset]')?.addEventListener('click', () => quietly(save(async () => { await req('/api/weather/location', 'POST', { city: '' }); await loadWeather(); })));

    // ── AI models (admin) ─────────────────────────────────────────────────────
    const MODELS = {
        'ai-model': { get: '/api/nepse/ollama/models', set: '/api/nepse/ollama/model', blank: null },
        'tr-model': { get: '/api/news/translation-model', set: '/api/news/translation-model', blank: 'Same as main model' },
        'fb-model': { get: '/api/ollama/fallback-model', set: '/api/ollama/fallback-model', blank: 'Same as translation model' },
    };
    let tags = [];
    function fillModels(id, current, note) {
        const list = tags.slice();
        // Cloud models run on Ollama's servers and are listed only once pulled, so absence proves nothing.
        const missing = current && tags.length && !tags.includes(current) && !/[:-]cloud$/.test(current);
        if (current && !list.includes(current)) list.unshift(current);
        const blank = MODELS[id].blank;
        $('#' + id).innerHTML = (blank ? `<option value="">${blank}</option>` : '') + (list.length ? '' : (blank ? '' : '<option value="">No models found. Is Ollama running?</option>'))
            + list.map(m => `<option value="${esc(m)}"${m === current ? ' selected' : ''}>${esc(m)}${m.endsWith(':cloud') ? ' (cloud)' : ''}${missing && m === current ? ' (not installed)' : ''}</option>`).join('');
        $(`#${id}-msg`).textContent = note + (missing ? ` ${current} is not installed on this server, so calls to it fail.` : '');
    }
    function hours(h) { return h < 1 ? Math.round(h * 60) + ' min' : h < 48 ? h.toFixed(1).replace(/\.0$/, '') + ' hours' : (h / 24).toFixed(1).replace(/\.0$/, '') + ' days'; }
    function renderBacklog(p, paused) {
        const box = $('#tr-progress');
        $('#tr-pause').textContent = paused ? 'Resume backlog' : 'Pause backlog';
        $('#tr-pause').dataset.paused = String(Boolean(paused));
        if (!p || !p.available) { box.innerHTML = ''; return; }
        let line;
        if (p.remaining === 0) line = `All caught up: ${p.translated.toLocaleString()} Nepali stories translated.`;
        else {
            line = `${p.remaining.toLocaleString()} of ${p.nepali_total.toLocaleString()} still to translate (${p.percent_done}% done)`;
            if (paused) line += '. The backlog is paused; today\'s news is still translated.';
            else if (p.per_hour === 0) line += '. Nothing was translated in the last hour.';
            else line += `, ${p.per_hour.toLocaleString()} an hour` + (p.eta_hours != null ? `, about ${hours(p.eta_hours)} to go.` : '.');
        }
        if (p.last_error) {
            const at = new Date(p.last_error.at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
            line += ` Last attempt with ${p.last_error.model} at ${at}: ${p.last_error.reason}.`;
        }
        if (p.awaiting_embedding > 0) line += ` ${p.awaiting_embedding.toLocaleString()} recent ${p.awaiting_embedding === 1 ? 'story is' : 'stories are'} waiting to be grouped with other outlets' reports.`;
        box.innerHTML = `<p class="g-meta">${esc(line)}</p><progress max="100" value="${Number(p.percent_done) || 0}" aria-label="Translation backlog done"></progress>`;
    }
    async function loadModels() {
        try {
            const [main, tr, fb] = await Promise.all([req(MODELS['ai-model'].get), req(MODELS['tr-model'].get), req(MODELS['fb-model'].get)]);
            tags = main.models || [];
            const cool = c => c.main_cooldown_minutes != null ? ` ${c.main} is over its usage limit for about ${c.main_cooldown_minutes} more minutes.` : '';
            fillModels('ai-model', main.selected, 'In use: ' + (main.selected || 'the default model') + '.');
            fillModels('tr-model', tr.model, (tr.model ? 'Translating with ' + tr.model + '.' : `Following the main model (${tr.effective || 'default'}).`) + cool(tr));
            fillModels('fb-model', fb.model, (fb.model ? 'Falls back to ' + fb.model + '.' : `Following the translation model (${fb.effective || 'default'}).`) + cool(fb));
            renderBacklog(tr.progress, tr.archive_paused);
        } catch (_) {
            Object.keys(MODELS).forEach(id => { $(`#${id}-msg`).textContent = 'Couldn\'t load the model list. Use Reload to try again.'; });
        }
    }
    function saveModel(id, model) {
        if (id === 'ai-model' && !model) return;
        quietly(save(async () => { await req(MODELS[id].set, 'POST', { model }); $(`#${id}-custom`).value = ''; await loadModels(); }));
    }
    Object.keys(MODELS).forEach(id => {
        $('#' + id)?.addEventListener('change', event => saveModel(id, event.target.value));
        $(`#${id}-custom`)?.addEventListener('change', event => { const v = event.target.value.trim(); if (v) saveModel(id, v); });
    });
    $('#ai-model-reload')?.addEventListener('click', loadModels);
    $('#tr-pause')?.addEventListener('click', event => {
        const paused = event.currentTarget.dataset.paused !== 'true';
        quietly(save(async () => { const d = await req('/api/news/translation-paused', 'POST', { paused }); renderBacklog(null, d.paused); await loadModels(); }));
    });

    // ── Routines ──────────────────────────────────────────────────────────────
    const ROUTINES = {
        morning_digest: 'Morning news and market digest', evening_recap: 'Evening portfolio and market recap',
        weekly_portfolio: 'Weekly portfolio review', government_roundup: 'Bill and notice roundup', source_health: 'Source health report',
    };
    const DAYS = ['', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
    const npt = iso => iso ? new Intl.DateTimeFormat('en-NP', { dateStyle: 'medium', timeStyle: 'short', timeZone: 'Asia/Kathmandu' }).format(new Date(iso)) : 'not yet';
    $('#routine-cadence')?.addEventListener('change', event => { $('#routine-weekday').disabled = event.target.value !== 'weekly'; });
    function renderRoutines(items) {
        const list = $('#routine-list');
        if (!items.length) { list.innerHTML = '<li class="g-state">No routines yet.' + (ADMIN ? ' Add one above for a scheduled report.' : '') + '</li>'; return; }
        list.innerHTML = items.map(item => {
            const when = item.cadence === 'weekly' ? `${DAYS[item.weekday] || 'Weekly'} at ${esc(item.local_time)}` : `Daily at ${esc(item.local_time)}`;
            const last = item.last_status ? `last ${esc(item.last_status)} ${npt(item.last_run_at)}` : 'not run yet';
            const admin = ADMIN ? `<label class="g-check"><input type="checkbox" data-routine-action="toggle"${item.enabled ? ' checked' : ''}> On</label><button type="button" class="g-btn ghost sm" data-routine-action="run">Run now</button><button type="button" class="g-link" data-routine-action="delete">Delete</button>` : '';
            return `<li data-routine-id="${item.id}"><div><span class="g-set-t">${esc(ROUTINES[item.kind] || item.kind)}</span><span class="g-meta">${when} · ${last} · next ${npt(item.next_run_at)}</span></div><div class="g-set-ctl"><button type="button" class="g-btn ghost sm" data-routine-action="view">Results</button>${admin}</div></li>`;
        }).join('');
    }
    async function loadRoutines() {
        try { renderRoutines((await req('/api/routines')).items || []); }
        catch (_) { $('#routine-list').innerHTML = '<li class="g-state error">Couldn\'t load routines. Reload the page to try again.</li>'; }
    }
    let resultRequest = 0, routinePoll = null;
    async function showRoutineResults(id, runId) {
        clearTimeout(routinePoll);
        const request = ++resultRequest, panel = $('#routine-results');
        panel.hidden = false;
        panel.innerHTML = '<p class="g-state">Loading saved results…</p>';
        panel.scrollIntoView({ block: 'nearest' });
        try {
            const response = await fetch(`/api/routines/${id}/results`), data = await response.json();
            if (request !== resultRequest) return;
            if (!response.ok || !data.success) throw new Error(data.error || 'Couldn\'t load saved results.');
            const runs = data.runs || [];
            panel.innerHTML = `<h3>${esc(ROUTINES[data.kind] || data.kind)}</h3>`;
            if (!runs.length) { panel.innerHTML += '<p class="g-state">No saved results yet. Use Run now to create the first one.</p>'; return; }
            const selected = runId ? runs.find(run => String(run.id) === String(runId)) : runs[0];
            panel.innerHTML += '<div class="g-field g-set-field"><label for="routine-run-select">Saved runs (Nepal time)</label><select id="routine-run-select">'
                + runs.map(run => `<option value="${run.id}" ${selected?.id === run.id ? 'selected' : ''}>${esc(npt(run.finished_at || run.started_at))} · ${esc(run.status)}</option>`).join('')
                + '</select></div><div id="routine-report" class="g-prose"></div>';
            const draw = run => {
                const report = $('#routine-report');
                if (!run) { report.innerHTML = '<p>This saved run wasn\'t found. Choose another run above.</p>'; return; }
                report.innerHTML = `<p class="g-meta">${esc(run.status)} · ${esc(npt(run.finished_at || run.started_at))} NPT</p>`
                    + (run.error ? `<p>The run failed: ${esc(run.error)}</p>` : '')
                    + (run.status === 'running' ? '<p>Writing your report. You can leave this page and come back to Results.</p>' : run.paragraphs.map(text => `<p class="g-set-pre">${esc(text)}</p>`).join(''))
                    + (run.result != null ? `<details class="g-disclose"><summary>${ico('chevron-down')}Stored data</summary><pre class="g-set-pre">${esc(JSON.stringify(run.result, null, 2))}</pre></details>` : '');
                if (run.result?.report_markdown && window.renderSavedReport) {
                    const body = document.createElement('article');
                    window.renderSavedReport(body, run.result.report_markdown);
                    report.querySelectorAll('p').forEach((p, index) => { if (index > 0 && !run.error) p.remove(); });
                    report.insertBefore(body, report.querySelector('details'));
                }
            };
            draw(selected);
            if (runs.some(run => run.status === 'running')) {
                routinePoll = setTimeout(() => { if (request === resultRequest) { showRoutineResults(id, $('#routine-run-select')?.value || runId); loadRoutines(); } }, 3000);
            }
            $('#routine-run-select').addEventListener('change', event => {
                const run = runs.find(item => String(item.id) === event.target.value);
                history.replaceState(null, '', `#routine-${id}-run-${run.id}`);
                draw(run);
            });
        } catch (error) {
            if (request === resultRequest) panel.innerHTML = `<p class="g-state error">${esc(error.message)}</p><button type="button" class="g-btn ghost sm" id="routine-result-retry">Retry</button>`;
        }
        const again = $('#routine-result-retry');
        if (again) again.onclick = () => showRoutineResults(id, runId);
    }
    function openRoutineResults(id, runId) {
        history.replaceState(null, '', `#routine-${id}${runId ? `-run-${runId}` : ''}`);
        showRoutineResults(id, runId);
    }
    function readRoutineHash() {
        const match = location.hash.match(/^#routine-(\d+)(?:-run-(\d+))?$/);
        if (match) showRoutineResults(match[1], match[2]);
    }
    $('#routine-add')?.addEventListener('click', () => {
        const cadence = $('#routine-cadence').value;
        const body = { kind: $('#routine-kind').value, cadence, local_time: $('#routine-time').value, weekday: cadence === 'weekly' ? Number($('#routine-weekday').value) : null, enabled: true };
        quietly(save(async () => { await req('/api/routines', 'POST', body); await loadRoutines(); }));
    });
    async function routineAction(button) {
        const id = button.closest('[data-routine-id]').dataset.routineId, action = button.dataset.routineAction;
        if (action === 'view') { openRoutineResults(id); return; }
        if (action === 'delete' && !confirm('Delete this routine and its saved results?')) return;
        button.disabled = true;
        $('#routine-message').textContent = action === 'run' ? 'Starting…' : '';
        try {
            const options = action === 'delete' ? { method: 'DELETE' } : action === 'toggle'
                ? { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ enabled: button.checked }) } : { method: 'POST' };
            const suffix = action === 'toggle' ? '/toggle' : action === 'run' ? '/run' : '';
            const run = async () => {
                const response = await fetch(`/api/routines/${id}${suffix}`, options), data = await response.json();
                if (!response.ok) throw new Error(data.error || 'That didn\'t work.');
                return data;
            };
            const data = action === 'run' ? await run() : await save(run);
            $('#routine-message').textContent = action === 'run' ? 'Started. The report appears below when it is ready.' : '';
            await loadRoutines();
            if (action === 'run') openRoutineResults(id, data.run_id);
            if (action === 'delete') { ++resultRequest; $('#routine-results').hidden = true; history.replaceState(null, '', '#routines'); }
        } catch (error) {
            if (action === 'run') $('#routine-message').textContent = error.message;
            if (action === 'toggle') button.checked = !button.checked;
            button.disabled = false;
        }
    }
    $('#routine-list')?.addEventListener('click', event => {
        const button = event.target.closest('button[data-routine-action]');
        if (button && !button.disabled) routineAction(button);
    });
    $('#routine-list')?.addEventListener('change', event => {
        if (event.target.matches('[data-routine-action="toggle"]')) routineAction(event.target);
    });

    // ── System and backup ─────────────────────────────────────────────────────
    async function loadHealth() {
        const grid = $('#health-grid'), activity = $('#activity-list');
        if (!grid) return;
        try {
            const [s, log] = await Promise.all([req('/api/setup/status'), req('/api/activity?limit=12')]);
            const row = (name, ok, detail) => `<li><div><span class="g-set-t">${name}</span><span class="g-meta">${esc(detail)}</span></div><span class="${ok ? 'g-up' : 'g-down'}">${ok ? 'Ready' : 'Needs attention'}</span></li>`;
            grid.innerHTML = row('Database', s.database.ok, 'PostgreSQL, where everything is stored')
                + row('MIH', s.mih.ok, 'Portfolio analysis')
                + row('Ollama', s.ollama.ok, s.ollama.model ? 'Model ' + s.ollama.model : 'No model picked')
                + row('News', s.news.failing_sources === 0, `${s.news.enabled_sources} sources on, ${s.news.failing_sources} failing`);
            const items = log.items || [];
            activity.innerHTML = items.length ? items.map(item => `<li><div><span class="g-set-t">${esc(item.summary)}</span><span class="g-meta">${esc(item.action_type.replaceAll('_', ' '))} · ${npt(item.created_at)}</span></div><span class="g-meta">${esc(item.status)}</span></li>`).join('') : '<li class="g-state">Nothing has run yet.</li>';
        } catch (_) {
            grid.innerHTML = '<li class="g-state error">Couldn\'t check the system. Use Check again.</li>';
        }
    }
    $('#system-refresh')?.addEventListener('click', loadHealth);
    const ASK_DATA = { portfolio: 'Portfolio and cash', watchlist: 'Watchlist', news_history: 'News history', saved_news: 'Saved stories', government: 'Government and parliament', macro: 'Economy data' };
    async function loadAskAccess() {
        const box = $('#assistant-permissions');
        if (!box) return;
        try {
            const p = (await req('/api/assistant/permissions')).permissions || {};
            box.innerHTML = Object.entries(ASK_DATA).map(([key, label]) => `<label class="g-check"><input type="checkbox" data-ask="${key}"${p[key] !== false ? ' checked' : ''}> ${label}</label>`).join('');
        } catch (_) { box.innerHTML = '<p class="g-state error">Couldn\'t load what Ask may read.</p>'; }
    }
    $('#assistant-permissions')?.addEventListener('change', () => {
        const body = {};
        $$('[data-ask]').forEach(box => { body[box.dataset.ask] = box.checked; });
        quietly(save(() => req('/api/assistant/permissions', 'PUT', body)));
    });
    async function ghStatus() {
        try { $('#gh-status').textContent = (await req('/api/github/status')).connected ? 'Connected.' : 'Not connected.'; } catch (_) { /* unknown */ }
    }
    $('#gh-token')?.addEventListener('change', event => {
        const token = event.target.value.trim();
        if (token) quietly(save(async () => { await req('/api/github/token', 'POST', { token }); event.target.value = ''; await ghStatus(); }));
    });
    $('#gh-clear')?.addEventListener('click', () => {
        if (confirm('Disconnect GitHub? The saved token is removed.')) quietly(save(async () => { await req('/api/github/token', 'POST', { token: '' }); await ghStatus(); }));
    });
    async function loadNotifications() {
        try {
            const s = (await req('/api/notifications/settings')).settings || {};
            $('#browser-notifications').checked = !!s.browser_enabled;
            $('#quiet-start').value = s.quiet_start || '22:00';
            $('#quiet-end').value = s.quiet_end || '07:00';
        } catch (_) { /* defaults stay */ }
    }
    ['#browser-notifications', '#quiet-start', '#quiet-end'].forEach(id => $(id)?.addEventListener('change', async event => {
        const box = $('#browser-notifications');
        if (event.target === box && box.checked && 'Notification' in window && Notification.permission === 'default') {
            if (await Notification.requestPermission() !== 'granted') { box.checked = false; return; }
        }
        quietly(save(() => req('/api/notifications/settings', 'PUT', { browser_enabled: box.checked, quiet_start: $('#quiet-start').value, quiet_end: $('#quiet-end').value })));
    }));
    let backup = null;
    $('#backup-inspect')?.addEventListener('click', async () => {
        const file = $('#backup-file').files[0], out = $('#backup-result');
        if (!file) { out.innerHTML = '<p class="g-state">Choose a backup file first.</p>'; return; }
        out.innerHTML = '<p class="g-state">Checking the file…</p>';
        try {
            const bytes = await file.arrayBuffer();
            const data = await req('/api/backup/inspect', 'POST', bytes);
            backup = bytes;
            const files = data.manifest.files || [];
            const records = files.reduce((sum, x) => sum + (x.records || 0), 0);
            out.innerHTML = `<div class="g-confirm"><p>This backup can be restored: version ${esc(data.manifest.version)}, ${records.toLocaleString()} records. Restoring replaces the same data here. If anything fails, nothing changes.</p><button type="button" class="g-btn sm" data-restore>Restore this backup</button></div>`;
        } catch (error) {
            backup = null;
            out.innerHTML = `<p class="g-state error">${esc(error.message === 'request failed' ? 'This file isn\'t a backup that can be restored.' : error.message)}</p>`;
        }
    });
    $('#backup-result')?.addEventListener('click', async event => {
        const button = event.target.closest('[data-restore]');
        if (!button || !backup || !confirm('Restore this backup now?')) return;
        button.disabled = true;
        try {
            await save(() => req('/api/backup/restore', 'POST', backup));
            $('#backup-result').innerHTML = '<p class="g-state">Backup restored.</p>';
        } catch (_) { button.disabled = false; }
    });

    let pruningPoll;
    async function loadPruning() {
        clearTimeout(pruningPoll);
        if (!ADMIN) return;
        const box = $('#pruning-archives');
        try {
            const data = await req('/api/admin/pruning');
            box.innerHTML = data.archives.map(a => {
                const id = esc(a.id), m = a.manifest;
                const verifying = a.verification_status === 'running';
                const counts = m.members.map(t => `${esc(t.table)}: ${t.count}`).join(', ');
                return `<article class="g-card" data-pruning="${id}"><h4>${esc(a.created_at)}</h4>
                    <p class="g-meta">Cutoff fixed at ${esc(m.cutoff)}. News first seen before that time minus 90 days. ${(a.size_bytes / 1048576).toFixed(1)} MB. ${counts}</p>
                    <p>${a.removed_at ? 'Server copy removed' : a.prune_status === 'running' ? 'Pruning in progress…' : a.prune_status?.startsWith('failed') ? `Pruning ${esc(a.prune_status)}` : a.applied_at ? (a.prune_status === 'vacuum_failed' ? 'Pruning completed. Database vacuum needs a retry.' : 'Pruning completed') : verifying ? 'Verification in progress… You can leave this page.' : a.verification_status?.startsWith('failed') ? `Verification ${esc(a.verification_status)}` : a.verified_at ? 'Downloaded file verified' : 'Waiting for downloaded-file verification'}</p>
                    ${a.applied_at && a.prune_result?.news_deleted != null ? `<p class="g-meta">Deleted ${a.prune_result.news_deleted} news rows and ${a.prune_result.history_deleted} history rows. Skipped ${a.prune_result.news_skipped} news rows and ${a.prune_result.history_skipped} history rows that changed, became protected, or were already absent.</p>` : ''}
                    ${a.removed_at ? '' : `<p><a class="g-btn ghost sm" href="/api/admin/pruning/${id}/download" download>Download pruning backup</a></p>
                    <label>Select the downloaded archive <input type="file" data-pruning-file accept=".zip,application/zip"></label>
                    <button type="button" class="g-btn ghost sm" data-pruning-action="verify" ${verifying ? 'disabled' : ''}>Verify selected file</button>
                    <details><summary>Or verify on your Mac without uploading</summary>
                    <p class="g-meta">Run this in Terminal (<a href="/api/admin/pruning/verify-script" download>download the script</a> into ~/bin/verify-pruning if you don't have it) and paste the code it prints.</p>
                    <pre><code>verify-pruning ${id} ~/Downloads/nepalglance-pruning-${id}.zip</code></pre>
                    <label>Verification code <input type="text" data-pruning-code spellcheck="false" autocomplete="off"></label>
                    <button type="button" class="g-btn ghost sm" data-pruning-action="code" ${verifying ? 'disabled' : ''}>Submit code</button></details>
                    ${a.applied_at ? '' : `<p><label class="g-check"><input type="checkbox" data-pruning-enable ${a.verified_at && !verifying ? '' : 'disabled'}> Enable pruning for this verified archive</label></p>
                    <button type="button" class="g-btn ghost sm" data-pruning-action="apply" disabled>Prune backed-up rows</button>`}
                    <button type="button" class="g-btn ghost sm" data-pruning-action="remove" ${verifying ? 'disabled' : ''}>Remove server backup only</button>`}</article>`;
            }).join('') || '<p class="g-meta">No pruning backups yet.</p>';
            if (data.archives.some(a => a.verification_status === 'running' || a.prune_status === 'running')) {
                pruningPoll = setTimeout(loadPruning, 3000);
            }
        } catch (error) { $('#pruning-status').textContent = error.message; }
    }
    if (ADMIN) {
        const status = $('#pruning-status');
        $('#pruning-create').addEventListener('click', async event => {
            event.target.disabled = true;
            status.textContent = 'Creating a fixed backup. This can take a few minutes.';
            try { await req('/api/admin/pruning', 'POST'); status.textContent = 'Backup ready. Download it and verify the downloaded file.'; await loadPruning(); }
            catch (error) { status.textContent = error.message; }
            finally { event.target.disabled = false; }
        });
        $('#pruning-archives').addEventListener('change', event => {
            if (event.target.matches('[data-pruning-enable]')) {
                event.target.closest('[data-pruning]').querySelector('[data-pruning-action="apply"]').disabled = !event.target.checked;
            }
        });
        $('#pruning-archives').addEventListener('click', async event => {
            const button = event.target.closest('[data-pruning-action]');
            if (!button) return;
            const row = button.closest('[data-pruning]'), id = row.dataset.pruning, action = button.dataset.pruningAction;
            if (action === 'apply' && !window.confirm('Delete only unchanged, still-eligible rows in this verified archive? Changed rows, saved stories, and referenced stories will be retained.')) return;
            if (action === 'remove' && !window.confirm('Remove this server backup? Database rows will stay as they are. Keep your downloaded copy.')) return;
            button.disabled = true;
            status.textContent = action === 'verify' ? 'Uploading and verifying the selected file…' : action === 'code' ? 'Checking the code and the server copy…' : 'Working…';
            try {
                if (action === 'verify') {
                    const file = row.querySelector('[data-pruning-file]').files[0];
                    if (!file) throw new Error('Select the archive you downloaded first.');
                    const response = await fetch(`/api/admin/pruning/${id}/verify`, { method: 'POST', headers: { 'Content-Type': 'application/zip' }, body: file });
                    const result = await response.json();
                    if (!response.ok) throw new Error(result.error || 'Verification failed.');
                } else if (action === 'code') {
                    const code = row.querySelector('[data-pruning-code]').value.trim();
                    if (!code) throw new Error('Paste the code the script printed.');
                    await req(`/api/admin/pruning/${id}/verify-code`, 'POST', { code });
                    status.textContent = 'Verification started. You can leave this page and return to check the result.';
                    await loadPruning();
                    return;
                } else {
                    await req(`/api/admin/pruning/${id}${action === 'apply' ? '/apply' : ''}`, action === 'apply' ? 'POST' : 'DELETE', { confirm: true });
                    if (action === 'apply') {
                        status.textContent = 'Pruning in progress. This can take a few minutes; you can leave this page.';
                        let archive;
                        do {
                            await new Promise(resolve => setTimeout(resolve, 3000));
                            archive = (await req('/api/admin/pruning')).archives.find(a => a.id === id);
                        } while (archive?.prune_status === 'running');
                        if (archive?.prune_status?.startsWith('failed')) throw new Error(`Pruning ${archive.prune_status}`);
                    }
                }
                status.textContent = 'Done.';
                await loadPruning();
            } catch (error) { status.textContent = error.message; }
            finally { button.disabled = false; }
        });
    }

    const LOADERS = {
        setup: () => { loadSetup(); loadInterests(); },
        'news-sources': loadSources,
        portfolio: loadPortfolio,
        market: loadMarket,
        dashboard: loadWeather,
        ai: () => { loadModels(); setInterval(() => { if (!document.hidden && !sections.get('ai').hidden) loadModels(); }, 60000); },
        routines: loadRoutines,
        system: () => { loadHealth(); loadAskAccess(); ghStatus(); loadNotifications(); loadPruning(); },
    };
    fromHash(false);
})();
