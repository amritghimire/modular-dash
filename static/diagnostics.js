(() => {
    const $ = s => document.querySelector(s);
    const esc = v => String(v ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
    const time = v => v ? new Date(v).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' }) : '—';
    const ago = v => {
        if (!v) return 'never';
        const m = Math.round((Date.now() - new Date(v)) / 60000);
        return m < 1 ? 'just now' : m < 60 ? `${m} min ago` : m < 2880 ? `${Math.round(m / 60)} h ago` : `${Math.round(m / 1440)} days ago`;
    };
    const bytes = n => n == null ? '—' : n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${Math.round(n / 1e6)} MB`;
    const duration = s => s < 3600 ? `${Math.round(s / 60)} min` : s < 172800 ? `${(s / 3600).toFixed(1)} h` : `${Math.round(s / 86400)} days`;
    const card = (title, rows) => `<div><h3>${esc(title)}</h3><dl>${rows.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${v}</dd>`).join('')}</dl></div>`;

    function strip(d) {
        const o = d.ollama || {}, n = d.news || {}, t = n.translation || {};
        const failing = n.failing_sources || [];
        const over = (d.ai_budget || []).filter(b => b.cap > 0 && b.calls >= b.cap);
        const items = [
            ['Ollama', !o.reachable ? ['bad', 'Not answering'] : o.main_cooldown_minutes != null ? ['warn', `${o.main_model} over its limit for ${o.main_cooldown_minutes} min`] : ['ok', `Answering in ${o.latency_ms} ms`]],
            ['Translation', t.last_error ? ['bad', `${t.last_error.reason} (${ago(t.last_error.at)})`] : t.remaining > 0 && t.per_hour === 0 ? ['warn', `${t.remaining} waiting, none in the last hour`] : ['ok', t.remaining ? `${t.remaining} waiting, ${t.per_hour}/h` : 'Caught up']],
            ['Embedding', n.awaiting_embedding > 50 ? ['bad', `${n.awaiting_embedding} recent stories not grouped`] : n.awaiting_embedding > 0 ? ['warn', `${n.awaiting_embedding} waiting`] : ['ok', 'Caught up']],
            ['Feeds', failing.length > 5 ? ['bad', `${failing.length} failing`] : failing.length ? ['warn', `${failing.length} failing`] : ['ok', `Last scrape ${ago(n.last_scrape_at)}`]],
            ['AI budget', over.length ? ['bad', `${over.map(b => b.group).join(', ')} used up`] : ['ok', (d.ai_budget || []).map(b => `${b.group} ${b.calls}/${b.cap}`).join(' · ')]],
            ['Server', [d.pool && d.pool.idle === 0 && d.pool.size >= d.pool.max ? 'warn' : 'ok', `Up ${duration(d.uptime_seconds || 0)}`]],
        ];
        $('#diag-strip').innerHTML = items.map(([name, [state, text]]) => `<li class="${state}"><strong>${esc(name)}</strong>${esc(text)}</li>`).join('');
    }

    function cards(d) {
        const o = d.ollama || {}, n = d.news || {}, t = n.translation || {}, w = d.work || {}, m = d.memory || {}, j = d.jobs || {};
        const loaded = (o.loaded || []).map(x => `${esc(x.name)} (${bytes(x.size)}, until ${time(x.expires_at)})`).join('<br>') || 'none';
        const installed = (o.installed || []).map(x => esc(x.name)).join(', ') || '—';
        const pools = (w.pools || []).map(p => [p.name, `${p.total - p.free} of ${p.total} in use`]);
        const failing = (n.failing_sources || []).map(f => [f.source, `${f.failures} failures in a row, ${esc(f.error || 'error')}, tried ${ago(f.last_attempt_at)}, last ok ${ago(f.last_success_at)}`]);
        const groups = Object.entries((d.requests || {}).groups || d.requests || {}).filter(([, g]) => g && typeof g === 'object' && 'count' in g)
            .map(([name, g]) => [name, g.count ? `${g.count} requests, p50 ${g.p50_ms} ms, p95 ${g.p95_ms} ms, ${g.status_5xx} errors` : 'none yet']);
        $('#diag-cards').innerHTML = [
            card('Ollama', [['Main model', esc(o.main_model)], ['Translation', esc(o.translation_model)], ['Loaded now', loaded], ['Installed', installed]]),
            card('Work slots', [...pools, ['Running', String(w.active ?? 0)], ['Turned away', String(w.rejected ?? 0)]]),
            card('News pipeline', [['Last scrape', ago(n.last_scrape_at)], ['Not yet grouped', String(n.awaiting_embedding ?? 0)], ['Translation', t.available ? `${t.remaining} of ${t.nepali_total} left, ${t.per_hour}/h` : '—'], ['Last translated', ago(t.last_translated_at)], ['Last failure', t.last_error ? `${esc(t.last_error.model)}: ${esc(t.last_error.reason)}, ${ago(t.last_error.at)}` : 'none']]),
            card('Failing feeds', failing.length ? failing : [['All feeds', 'OK']]),
            card('AI calls today', (d.ai_budget || []).map(b => [b.group, `${b.calls} of ${b.cap}`])),
            card('Background jobs', Object.entries(j).map(([k, v]) => [k, esc(v)])),
            card('Requests', groups.length ? groups : [['—', 'no data']]),
            card('Server', [['Up since', esc(new Date(d.started_at || Date.now() - (d.uptime_seconds || 0) * 1000).toLocaleString())], ['Memory', bytes(m.rss_bytes)], ['Container', m.cgroup_current_bytes == null ? 'not in a container' : `${bytes(m.cgroup_current_bytes)} (peak ${bytes(m.cgroup_peak_bytes)})`], ['DB pool', d.pool ? `${d.pool.size - d.pool.idle} busy of ${d.pool.size} (max ${d.pool.max})` : '—']]),
        ].join('');
    }

    let level = 'warn', latest = 0, lines = [], paused = false;
    const shown = () => {
        const q = $('#diag-q').value.trim().toLowerCase();
        return lines.filter(l => !q || l.message.toLowerCase().includes(q) || l.target.includes(q));
    };
    function renderLogs() {
        const rows = shown();
        $('#diag-log').innerHTML = rows.length
            ? rows.map(l => `<tr class="${l.level}"><td>${time(l.at)}</td><td>${l.level}</td><td>${esc(l.target)}</td><td>${esc(l.message)}</td></tr>`).join('')
            : `<tr><td colspan="4" class="g-state">Nothing logged at this level since the app started.</td></tr>`;
    }
    async function loadLogs(fresh) {
        const after = fresh ? '' : `&after=${latest}`;
        const res = await fetch(`/api/admin/logs?level=${level}&limit=1000${after}`, { credentials: 'same-origin' });
        if (!res.ok) throw new Error(`logs ${res.status}`);
        const data = await res.json();
        lines = fresh ? data.lines : [...data.lines, ...lines].slice(0, 1000);
        latest = data.latest_seq;
        const r = data.rings || {};
        $('#diag-log-since').textContent = `warnings and errors since ${time(r.problems?.since)}, info since ${time(r.info?.since)}`;
        renderLogs();
    }
    async function loadStatus() {
        const res = await fetch('/api/admin/diagnostics', { credentials: 'same-origin' });
        if (!res.ok) throw new Error(`diagnostics ${res.status}`);
        const d = await res.json();
        strip(d);
        cards(d);
    }
    async function tick(fresh) {
        try {
            await Promise.all([loadStatus(), loadLogs(fresh)]);
        } catch (error) {
            $('#diag-strip').innerHTML = `<li class="bad"><strong>Diagnostics</strong>${esc(error.message)}</li>`;
        }
    }

    document.querySelectorAll('[data-level]').forEach(b => b.addEventListener('click', () => {
        level = b.dataset.level;
        document.querySelectorAll('[data-level]').forEach(x => x.classList.toggle('on', x === b));
        loadLogs(true);
    }));
    $('#diag-q').addEventListener('input', renderLogs);
    $('#diag-pause').addEventListener('click', e => { paused = !paused; e.target.textContent = paused ? 'Resume' : 'Pause'; });
    $('#diag-copy').addEventListener('click', async e => {
        const text = shown().map(l => `${l.at} ${l.level} ${l.target}: ${l.message}`).join('\n');
        try { await navigator.clipboard.writeText(text); e.target.textContent = 'Copied'; } catch (_) { e.target.textContent = 'Copy failed'; }
        setTimeout(() => { e.target.textContent = 'Copy'; }, 1500);
    });
    tick(true);
    setInterval(() => { if (!paused && !document.hidden) tick(false); }, 10000);
})();
