// Civic · Parliament: value row, five tabs (Official activity, Session analysis, Bills,
// Amendments, Members) and the detail views for a meeting, a recorded session and a member.
// Needs mdToHtml from MD_JS, which the page inlines before this script.
(function () {
    const view = document.getElementById('view');
    const tabs = [...document.querySelectorAll('[data-parl-tab]')];
    let tab = new URLSearchParams(location.search).get('tab') || (() => { try { return localStorage.getItem('mdParlTab') || 'official'; } catch (_) { return 'official'; } })();
    if (!tabs.some(t => t.dataset.parlTab === tab)) tab = 'official';
    let sessionDays = '30';
    let MEMBERS = null;
    let holdings = null;
    const transcripts = {};
    const excerpts = {};

    const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]));
    const plural = (n, one, many) => n + ' ' + (n === 1 ? one : many);
    const ico = (name, cls) => '<svg class="g-ico ' + (cls || 'sm') + '" aria-hidden="true"><use href="' + view.dataset.icons + '#' + name + '"></use></svg>';
    const state = (text, kind) => '<p class="g-state' + (kind ? ' ' + kind : '') + '">' + text + '</p>';
    const q = name => new URLSearchParams(location.search).get(name);
    const back = (label, target) => '<p class="g-back"><a href="/parliament" data-back="' + target + '">' + ico('arrow-left') + label + '</a></p>';
    const ytWatch = vid => 'https://www.youtube.com/watch?v=' + vid;
    const external = (href, label, cls) => '<a class="g-btn ghost sm' + (cls ? ' ' + cls : '') + '" href="' + esc(href) + '" target="_blank" rel="noopener">' + label + ico('external-link') + '</a>';
    const daysAgo = n => { const d = new Date(); d.setHours(0, 0, 0, 0); d.setDate(d.getDate() - n); return d; };
    const isUpcoming = m => m.status === 'आगामी' || (m.date && new Date(m.date + 'T00:00:00') > new Date());

    function go(params) {
        const u = new URL(location);
        u.search = '';
        for (const k in params) if (params[k]) u.searchParams.set(k, params[k]);
        history.pushState({}, '', u);
        route();
        window.scrollTo({top: 0});
    }

    function selectTab(name) {
        tab = name;
        try { localStorage.setItem('mdParlTab', tab); } catch (_) {}
        go({});
    }

    function route() {
        const mp = q('mp'), session = q('session'), meeting = q('meeting');
        const detail = mp || session || meeting;
        tabs.forEach(t => t.setAttribute('aria-selected', String(!detail && t.dataset.parlTab === tab)));
        if (mp) return renderMp(mp);
        if (session) return renderSession(session);
        if (meeting) return renderOfficialMeeting(meeting);
        view.setAttribute('aria-labelledby', 'parl-tab-' + tab);
        if (tab === 'bills') return renderBills();
        if (tab === 'amendments') return renderAmendments();
        if (tab === 'members') return renderMembers();
        return tab === 'sessions' ? renderSessions() : renderOfficial();
    }

    // ── Value row ────────────────────────────────────────────────────────────
    function setValue(key, fig, note) {
        const el = document.querySelector('[data-parl-value="' + key + '"]');
        if (!el) return;
        el.querySelector('.g-fig').textContent = fig;
        if (note != null) el.querySelector('.g-value-note').textContent = note;
    }

    async function loadValues() {
        const [meetings, bills, live] = await Promise.all([
            fetch('/api/parliament/official/meetings').then(r => r.json()).catch(() => null),
            fetch('/api/parliament/bills').then(r => r.json()).catch(() => null),
            fetch('/api/nepse/parliament-live?live_only=1').then(r => r.text()).catch(() => ''),
        ]);
        if (meetings) {
            const list = meetings.meetings || [];
            const weekStart = daysAgo(6);
            const week = list.filter(m => !isUpcoming(m) && m.date && new Date(m.date + 'T00:00:00') >= weekStart).length;
            const next = list.filter(isUpcoming).length;
            setValue('week', String(week), 'both houses and committees');
            setValue('next', String(next), next ? 'scheduled on the portal' : 'none scheduled yet');
        } else {
            setValue('week', '—', 'couldn’t load meetings');
            setValue('next', '—', '');
        }
        if (bills) {
            const n = (bills.bills || []).length;
            setValue('bills', n > 99 ? '99+' : String(n), bills.new_count ? bills.new_count + ' new since your last look' : 'registered in both houses');
            if (tab !== 'bills') badgeBillsTab(bills.new_count || 0);
        }
        const on = !!(live && live.trim());
        setValue('live', on ? 'Live' : 'Off air', on ? 'a sitting is on air now' : 'no sitting on air');
        if (on) document.querySelector('[data-parl-value="live"]').classList.add('on');
    }

    function badgeBillsTab(n) {
        const b = document.querySelector('[data-parl-tab="bills"]');
        if (b) b.innerHTML = 'Bills' + (n > 0 ? ' <span class="g-tab-n">' + (n > 99 ? '99+' : n) + ' new</span>' : '');
    }

    // ── Official activity ────────────────────────────────────────────────────
    async function renderOfficial() {
        view.innerHTML = state('Loading official meetings…');
        let d = {meetings: []}, sessionData = {sessions: []};
        try {
            const results = await Promise.all([fetch('/api/parliament/official/meetings'), fetch('/api/parliament/sessions')]);
            d = await results[0].json(); sessionData = await results[1].json();
        } catch (_) {
            view.innerHTML = state('Couldn’t load the official meetings. <button type="button" class="g-link" data-retry>Try again</button>', 'error');
            return;
        }
        const meetings = d.meetings || [];
        if (!meetings.length) {
            view.innerHTML = '<p class="g-state empty">No official meetings saved yet. The first check reads recent meetings from the Federal Parliament portal. <button type="button" class="g-link" data-refresh-official>Check the portal now</button></p>';
            return;
        }
        const rows = meetings.map(m => {
            const session = (sessionData.sessions || []).find(s => m.video_id && s.video_id === m.video_id);
            const att = m.total != null ? '<span class="g-tag">' + esc(m.present || 0) + ' of ' + esc(m.total) + ' present</span>' : '';
            const up = isUpcoming(m) ? '<span class="g-tag civic">Coming up</span>' : '';
            const analysis = m.video_id
                ? '<a class="g-link" href="?session=' + esc(m.video_id) + '" data-go-session="' + esc(m.video_id) + '">' + (session && session.status === 'done' ? 'Read the analysis' : 'Analyse the recording') + '</a>'
                : '';
            const meta = [esc(m.chamber || m.type), '<span lang="ne">' + esc(m.bs_date || '') + '</span>', m.duration ? esc(m.duration) : ''].filter(Boolean).join(' · ');
            return '<li class="g-row"><div><a class="g-row-t" href="?meeting=' + esc(m.id) + '" data-go-meeting="' + esc(m.id) + '">' + esc(m.title) + '</a>' +
                '<div class="g-row-s">' + meta + '</div>' +
                (up || att || analysis ? '<div class="g-row-x">' + up + att + analysis + '</div>' : '') + '</div><span></span></li>';
        }).join('');
        view.innerHTML = '<div class="g-listhead"><p class="g-meta">' + plural(meetings.length, 'recent meeting', 'recent meetings') + ' from both houses and their committees. Attendance is the portal’s own record and may be corrected.</p><button type="button" class="g-link" data-refresh-official>' + ico('refresh-cw') + 'Check the portal</button></div><ul class="g-list">' + rows + '</ul>';
    }

    async function refreshOfficial(btn) {
        btn.disabled = true; btn.textContent = 'Checking the portal…';
        await fetch('/api/parliament/official/refresh', {method: 'POST'}).catch(() => {});
        setTimeout(renderOfficial, 7000);
    }

    function attendanceRows(list) {
        return list.map(a => '<li class="g-kv" data-attendee="' + esc((a.name || '').toLowerCase()) + '"><span>' + esc(a.name) + '</span><span class="' + (a.status === 'present' ? '' : 'g-meta') + '">' + (a.status === 'present' ? 'Present' : 'Absent') + '</span></li>').join('');
    }

    function attendanceSummary(m) {
        return '<div class="g-kvs"><div class="g-kv"><span>Present</span><b>' + esc(m.present || 0) + '</b></div><div class="g-kv"><span>Absent</span><b>' + esc(m.absent || 0) + '</b></div><div class="g-kv"><span>Members</span><b>' + esc(m.total) + '</b></div></div>';
    }

    function registerHtml(m, key) {
        if (!(m.attendance && m.attendance.length)) return '';
        return '<details class="g-disclose"><summary>Member register (' + m.attendance.length + ')' + ico('chevron-down') + '</summary>' +
            '<div class="g-search-box g-register-q">' + ico('search') + '<label class="g-sr" for="' + key + '-q">Search members</label><input id="' + key + '-q" type="search" placeholder="Search members" data-filter-attendance="' + key + '"></div>' +
            '<ul class="g-list" id="' + key + '">' + attendanceRows(m.attendance) + '</ul></details>';
    }

    async function renderOfficialMeeting(id) {
        view.innerHTML = state('Loading the official record…');
        let m = null;
        try { m = (await (await fetch('/api/parliament/official/meeting?id=' + encodeURIComponent(id))).json()).meeting; } catch (_) {}
        if (!m) { view.innerHTML = back('Official activity', 'official') + state('This meeting isn’t in the saved records any more.', 'empty'); return; }
        let html = back('Official activity', 'official');
        html += '<div class="g-detail-h"><h2>' + esc(m.title) + '</h2><p class="g-meta">' + esc(m.chamber || m.type) + ' · <span lang="ne">' + esc(m.bs_date || '') + '</span>' + (m.date ? ' · ' + esc(m.date) : '') + (m.duration ? ' · ' + esc(m.duration) : '') + '</p>' +
            '<div class="g-actions">' + external(m.source_url, 'Parliament record') + (m.video_id ? '<a class="g-btn sm" href="?session=' + esc(m.video_id) + '" data-go-session="' + esc(m.video_id) + '">Analyse the recording</a>' : '') + '</div></div>';
        if (m.summary) html += '<p class="g-prose">' + esc(m.summary) + '</p>';
        if (m.total != null) {
            html += '<section class="g-section"><h3 class="g-section-h">Official attendance</h3>' + attendanceSummary(m) + '<p class="g-meta">From the portal’s trial data. Parliament may correct these records.</p>' + registerHtml(m, 'att-' + String(m.id).replace(/[^a-zA-Z0-9_-]/g, '')) + '</section>';
        }
        view.innerHTML = html;
    }

    // ── Session analysis ─────────────────────────────────────────────────────
    async function renderSessions() {
        view.innerHTML = state('Loading recordings…');
        let live = '';
        try { const lv = await (await fetch('/api/nepse/parliament-live')).text(); if (lv && lv.trim()) live = lv; } catch (_) {}
        let d, official;
        try {
            const results = await Promise.all([fetch('/api/parliament/sessions?days=' + sessionDays), fetch('/api/parliament/official/meetings')]);
            d = await results[0].json(); official = await results[1].json();
        } catch (_) {
            view.innerHTML = live + state('Couldn’t load the recordings. <button type="button" class="g-link" data-retry>Try again</button>', 'error');
            return;
        }
        const officialByVideo = new Map((official.meetings || []).filter(m => m.video_id).map(m => [m.video_id, m]));
        const sessions = d.sessions || [];
        const list = !sessions.length
            ? state('No recordings in this period. Choose “All saved recordings” to include older and undated ones.', 'empty')
            : '<ul class="g-list">' + sessions.map(s => {
                const om = officialByVideo.get(s.video_id);
                let action;
                if (s.status === 'done') action = '<a class="g-link" href="?session=' + esc(s.video_id) + '" data-go-session="' + esc(s.video_id) + '">Read the analysis</a>';
                else if (s.status === 'running') action = '<span class="g-meta">' + (s.chunks_total ? 'Analysing, part ' + s.chunks_done + ' of ' + s.chunks_total : 'Preparing the transcript…') + '</span>';
                else action = '<button type="button" class="g-link" data-analyze="' + esc(s.url) + '">' + (s.status === 'failed' ? 'Try the analysis again' : 'Analyse with AI') + '</button>';
                const reason = s.status === 'failed' ? '<div class="g-row-s">The last analysis didn’t finish. Captions are often not ready until a few hours after a sitting.</div>' : '';
                const officialLink = om ? ' · <a href="?meeting=' + esc(om.id) + '" data-go-meeting="' + esc(om.id) + '">Official record</a>' : '';
                return '<li class="g-row"><div><span class="g-row-t">' + esc(s.title) + '</span>' +
                    '<div class="g-row-s">' + esc(s.date ? s.date_label + ': ' + s.date : 'Meeting date unknown') + officialLink + '</div>' + reason +
                    '<div class="g-row-x">' + action + '<a class="g-link" href="' + ytWatch(esc(s.video_id)) + '" target="_blank" rel="noopener">Watch on YouTube</a><button type="button" class="g-link" data-transcript="' + esc(s.video_id) + '" aria-expanded="false">Transcript</button></div>' +
                    '<div class="g-transcript" id="tr-' + esc(s.video_id) + '" hidden></div></div><span></span></li>';
            }).join('') + '</ul>';
        view.innerHTML = live + '<div class="g-filterbar"><label class="g-sr" for="session-range">Show recordings from</label><select class="g-input" id="session-range"><option value="30">Last 30 days</option><option value="90">Last 90 days</option><option value="0">All saved recordings</option></select></div>' + list;
        const range = document.getElementById('session-range');
        range.value = sessionDays;
        range.onchange = () => { sessionDays = range.value; renderSessions(); };
    }

    async function loadTranscript(vid) {
        if (transcripts[vid] !== undefined) return transcripts[vid];
        try {
            const t = await (await fetch('/api/nepse/session-transcript?url=' + encodeURIComponent(ytWatch(vid)))).json();
            transcripts[vid] = t.transcript || '';
        } catch (_) { transcripts[vid] = ''; }
        return transcripts[vid];
    }

    async function toggleTranscript(btn) {
        const vid = btn.dataset.transcript;
        const p = document.getElementById('tr-' + vid);
        if (!p) return;
        const open = p.hidden;
        p.hidden = !open;
        btn.setAttribute('aria-expanded', String(open));
        if (!open || p.dataset.loaded) return;
        p.textContent = 'Loading the transcript…';
        const tr = await loadTranscript(vid);
        p.textContent = tr || 'No transcript yet. Captions are usually ready a few hours after a sitting ends.';
        if (tr) p.dataset.loaded = '1';
    }

    function findExcerpts(tr, name) {
        name = String(name || '').trim();
        if (!name || !tr) return [];
        const toks = name.split(/\s+/).filter(w => w.length >= 2);
        const terms = [name];
        if (toks.length >= 2) terms.push(toks.slice(-2).join(' '));
        if (toks.length) terms.push(toks.slice().sort((a, b) => b.length - a.length)[0]);
        for (const term of terms) {
            if (!term) continue;
            const out = [], seen = new Set();
            let from = 0, idx;
            while ((idx = tr.indexOf(term, from)) !== -1 && out.length < 8) {
                const bucket = Math.floor(idx / 400);
                if (!seen.has(bucket)) { seen.add(bucket); out.push({idx, term}); }
                from = idx + term.length;
            }
            if (out.length) return out;
        }
        return [];
    }

    function renderExcerpt(exId) {
        const st = excerpts[exId]; if (!st) return;
        const tr = transcripts[st.vid] || '';
        const a = Math.max(0, st.idx - st.before), b = Math.min(tr.length, st.idx + st.term.length + st.after);
        const seg = esc(tr.slice(a, b)).split(esc(st.term)).join('<mark>' + esc(st.term) + '</mark>');
        const body = document.getElementById(exId + '-b');
        if (body) body.innerHTML = (a > 0 ? '… ' : '') + seg + (b < tr.length ? ' …' : '');
        const bb = document.getElementById(exId + '-before'), ab = document.getElementById(exId + '-after');
        if (bb) bb.disabled = a <= 0;
        if (ab) ab.disabled = b >= tr.length;
    }

    async function speakerExcerpt(el) {
        const name = el.dataset.nm, tid = el.dataset.tid, vid = el.dataset.vid;
        const p = document.getElementById(tid); if (!p) return;
        p.hidden = !p.hidden;
        el.setAttribute('aria-expanded', String(!p.hidden));
        if (p.hidden || p.dataset.loaded) return;
        p.textContent = 'Searching the transcript…';
        const tr = await loadTranscript(vid);
        if (!tr) { p.textContent = 'No transcript yet. Captions are usually ready a few hours after a sitting ends.'; return; }
        const hits = findExcerpts(tr, name);
        p.dataset.loaded = '1';
        if (!hits.length) { p.innerHTML = '<p>“' + esc(name) + '” isn’t named in the captions. The chair may have given them the floor without using their full name; the full transcript is above.</p>'; return; }
        let out = '<p class="g-meta">Where “' + esc(name) + '” appears in the captions (' + hits.length + '):</p>';
        hits.forEach((h, i) => {
            const exId = tid + '-x' + i;
            excerpts[exId] = {vid, idx: h.idx, term: h.term, before: 170, after: 260};
            out += '<div class="g-excerpt"><button type="button" class="g-link" id="' + exId + '-before" data-expand="' + exId + '" data-dir="-1">' + ico('chevron-up') + 'Show more before</button><p id="' + exId + '-b"></p><button type="button" class="g-link" id="' + exId + '-after" data-expand="' + exId + '" data-dir="1">' + ico('chevron-down') + 'Show more after</button></div>';
        });
        p.innerHTML = out;
        hits.forEach((h, i) => renderExcerpt(tid + '-x' + i));
    }

    async function analyze(url, btn) {
        btn.disabled = true; btn.textContent = 'Starting…';
        await fetch('/api/parliament/session/analyze?url=' + encodeURIComponent(url), {method: 'POST'}).catch(() => {});
        setTimeout(renderSessions, 1500);
    }

    async function reanalyze(vid) {
        await fetch('/api/parliament/session/analyze?url=' + encodeURIComponent(ytWatch(vid)), {method: 'POST'}).catch(() => {});
        go({session: vid});
    }

    async function recheck(vid, btn) {
        btn.disabled = true; btn.textContent = 'Fetching the order paper…';
        await fetch('/api/parliament/session/validate?video=' + encodeURIComponent(vid), {method: 'POST'}).catch(() => {});
        setTimeout(() => go({session: vid}), 14000);
    }

    function govTag(m) {
        if (!m || !m.gov_role) return '';
        if (m.gov_role === 'pm') return '<span class="g-tag civic">Prime Minister</span>';
        return '<span class="g-tag civic">Minister' + (m.portfolio ? ' · ' + esc(m.portfolio) : '') + '</span>';
    }

    const memberLink = (id, name) => id ? '<a href="?mp=' + esc(id) + '" data-go-mp="' + esc(id) + '">' + esc(name) + '</a>' : esc(name);
    const chips = list => (list && list.length) ? list.map(t => '<span class="g-tag">' + esc(t) + '</span>').join('') : '<span class="g-meta">None</span>';

    async function renderSession(vid) {
        let timer = null;
        const poll = async () => {
            if (q('session') !== vid) return;
            let d;
            try { d = await (await fetch('/api/parliament/session?video=' + encodeURIComponent(vid))).json(); }
            catch (_) { view.innerHTML = back('Session analysis', 'sessions') + state('Couldn’t load this session. <button type="button" class="g-link" data-retry>Try again</button>', 'error'); return; }
            let official = null;
            try { official = (await (await fetch('/api/parliament/official/meeting?video=' + encodeURIComponent(vid))).json()).meeting; } catch (_) {}
            let html = back('Session analysis', 'sessions');
            html += '<div class="g-detail-h"><h2>' + esc(d.title || 'Session') + '</h2>' +
                '<div class="g-actions">' + external(ytWatch(vid), 'Watch on YouTube') + '<button type="button" class="g-btn ghost sm" data-transcript="' + esc(vid) + '" aria-expanded="false">Full transcript</button>' + (d.status === 'done' ? '<button type="button" class="g-btn ghost sm" data-reanalyze="' + esc(vid) + '">' + ico('refresh-cw') + 'Analyse again</button>' : '') + '</div></div>';
            html += '<div class="g-transcript" id="tr-' + esc(vid) + '" hidden></div>';
            if (official) {
                html += '<section class="g-section"><h3 class="g-section-h">Official record <a href="?meeting=' + esc(official.id) + '" data-go-meeting="' + esc(official.id) + '">Open</a></h3><p class="g-meta">' + esc(official.chamber) + ' · <span lang="ne">' + esc(official.bs_date || official.date || '') + '</span></p>' +
                    (official.total != null ? attendanceSummary(official) + registerHtml(official, 'att-' + String(vid).replace(/[^a-zA-Z0-9_-]/g, '')) : '') + '</section>';
            }
            if (d.status === 'none' || d.status === 'pending') {
                html += '<p class="g-state empty">This session hasn’t been analysed yet. <button type="button" class="g-link" data-reanalyze="' + esc(vid) + '">Analyse it with AI</button></p>';
                view.innerHTML = html; return;
            }
            if (d.status === 'running') {
                html += '<p class="g-state" role="status">' + (d.chunks_total ? 'Analysing the transcript, part ' + d.chunks_done + ' of ' + d.chunks_total + '. This page updates by itself.' : 'Preparing the transcript…') + '</p>';
                view.innerHTML = html; timer = setTimeout(function again() { timer = document.hidden ? setTimeout(again, 4000) : (poll(), null); }, 4000); return;
            }
            if (d.status !== 'done') {
                html += d.status === 'failed'
                    ? '<p class="g-state error">The analysis didn’t finish. Captions are often not ready until a few hours after a sitting. <button type="button" class="g-link" data-reanalyze="' + esc(vid) + '">Try again</button></p>'
                    : state('Not analysed yet.', 'empty');
                view.innerHTML = html; return;
            }
            if (d.summary_html) html += '<section class="g-section"><h3 class="g-section-h">Summary <span class="g-ai">' + ico('sparkles') + 'AI, from the captions</span></h3><div class="g-prose g-ai-out">' + mdToHtml(d.summary_html) + '</div></section>';
            if (!d.summary_html && !(d.topics || []).length && !(d.contributions || []).length) {
                html += state('The analysis found nothing to report. The captions may be procedural or unclear. You can analyse again or watch the recording.', 'empty');
            }
            const V = d.validation, notice = d.notice_url;
            const noticeLink = notice ? '<a href="' + esc(notice) + '" target="_blank" rel="noopener">Order paper</a>' : '';
            const reBtn = '<button type="button" class="g-link" data-recheck="' + esc(vid) + '">Check against the order paper again</button>';
            if (V && V.source && V.source !== 'none') {
                const pct = V.score != null ? Math.round(V.score * 100) + '% of topics match the agenda. ' : '';
                html += '<section class="g-section"><h3 class="g-section-h">Checked against the order paper ' + noticeLink + '</h3><p class="g-meta">' + esc(pct) + esc(V.note || '') + '</p>' +
                    '<dl class="g-check-list"><dt>On the agenda and in the captions</dt><dd>' + chips(V.corroborated) + '</dd><dt>In the captions only</dt><dd>' + chips(V.unconfirmed) + '</dd><dt>On the agenda, not found in the captions</dt><dd>' + chips(V.missed) + '</dd></dl>' + reBtn + '</section>';
            } else {
                html += '<section class="g-section"><h3 class="g-section-h">Order paper ' + noticeLink + '</h3><p class="g-meta">' + esc((V && V.note) || 'Not checked against the official order paper yet.') + '</p>' + reBtn + '</section>';
            }
            const topics = d.topics || [], contribs = d.contributions || [];
            const STOP = new Set(['and', 'the', 'of', 'in', 'on', 'for', 'to', 'a', 'an', 'issue', 'issues', 'incident', 'demand', 'case', 'matter', 'problem', 'session', 'about', 'regarding', 'new', 'call', 'national']);
            const kw = s => String(s || '').toLowerCase().split(/[^a-z0-9ऀ-ॿ]+/).filter(w => w.length >= 4 && !STOP.has(w));
            const clusters = topics.map(t => ({topic: t, kw: kw(t), mps: []}));
            contribs.forEach(c => {
                const ck = kw((c.topics || []).join(' ') + ' ' + (c.summary || ''));
                const key = c.member_id || c.name, nm = {name: c.english || c.name, id: c.member_id, key};
                clusters.forEach(cl => { if (cl.kw.length && cl.kw.some(k => ck.includes(k)) && !cl.mps.some(m => m.key === key)) cl.mps.push(nm); });
            });
            const filled = clusters.filter(cl => cl.mps.length).sort((a, b) => b.mps.length - a.mps.length);
            if (filled.length) {
                html += '<section class="g-section"><h3 class="g-section-h">Issues raised <span class="g-meta">' + plural(filled.length, 'issue', 'issues') + ', most discussed first</span></h3><ul class="g-list">' +
                    filled.map(cl => '<li class="g-row"><div><span class="g-row-t">' + esc(cl.topic) + '</span><div class="g-row-s">Raised by ' + cl.mps.map(m => memberLink(m.id, m.name)).join(', ') + '</div></div><span class="g-row-n">' + cl.mps.length + '</span></li>').join('') + '</ul></section>';
            }
            const other = clusters.filter(cl => !cl.mps.length).map(cl => cl.topic);
            if (other.length) html += '<section class="g-section"><h3 class="g-section-h">Other themes</h3><p class="g-meta">Raised in the session, not clearly tied to one member.</p><div class="g-tags">' + chips(other) + '</div></section>';
            const contribRow = c => {
                const tid = 'ex-' + vid + '-' + (c.member_id || String(c.name || '').replace(/[^a-zA-Z0-9ऀ-ॿ]/g, '').slice(0, 20));
                return '<li class="g-row"><div><span class="g-row-t">' + memberLink(c.member_id, c.english || c.name) + '</span> ' + govTag(c) +
                    (c.summary ? '<div class="g-row-s">' + esc(c.summary) + '</div>' : '') +
                    ((c.topics || []).length ? '<div class="g-tags">' + chips(c.topics) + '</div>' : '') +
                    '<div class="g-row-x"><span class="g-meta">Match: ' + esc(c.confidence) + ' confidence</span><button type="button" class="g-link" data-excerpt data-nm="' + esc(c.nepali || c.name || '') + '" data-tid="' + esc(tid) + '" data-vid="' + esc(vid) + '" aria-expanded="false">Find in transcript</button></div>' +
                    '<div class="g-transcript" id="' + esc(tid) + '" hidden></div></div><span></span></li>';
            };
            const cab = contribs.filter(c => c.gov_role), rest = contribs.filter(c => !c.gov_role);
            if (cab.length) html += '<section class="g-section"><h3 class="g-section-h">Ministers and the Prime Minister <span class="g-meta">' + cab.length + ' spoke</span></h3><ul class="g-list">' + cab.map(contribRow).join('') + '</ul></section>';
            if (rest.length) html += '<details class="g-disclose"><summary>Other members who spoke (' + rest.length + ')' + ico('chevron-down') + '</summary><p class="g-meta">Matched to members from the captions, so some names may be wrong.</p><ul class="g-list">' + rest.map(contribRow).join('') + '</ul></details>';
            view.innerHTML = html;
        };
        view.innerHTML = state('Loading the session…');
        clearTimeout(timer);
        poll();
    }

    // ── Amendments ───────────────────────────────────────────────────────────
    // The official PDF link stays whatever happens to the AI summary.
    const amendmentBlock = (a, id) =>
        '<div class="g-row-s">Amendments proposed' + (a.notices ? ' · ' + plural(a.notices, 'notice', 'notices') + ' from members' : '') + '</div>' +
        '<div class="g-row-x"><a class="g-link" href="' + esc(a.url) + '" target="_blank" rel="noopener">Read the amendments' + ico('external-link') + '</a><button type="button" class="g-link" data-bill="' + esc(a.url) + '" data-amendment aria-controls="' + id + '" aria-expanded="false">' + ico('sparkles') + (a.analyzed ? 'Show the AI summary of amendments' : 'Summarise the amendments with AI') + '</button></div>' +
        '<section class="g-ai-panel" id="' + id + '" aria-label="AI summary of amendments" hidden></section>';

    async function renderAmendments() {
        view.innerHTML = state('Loading amendments…');
        let list;
        try { list = (await (await fetch('/api/parliament/bills')).json()).amendments || []; }
        catch (_) { view.innerHTML = state('Couldn’t load the amendments. <button type="button" class="g-link" data-retry>Try again</button>', 'error'); return; }
        if (tab !== 'amendments') return;
        if (!list.length) { view.innerHTML = state('No amendments saved yet. They arrive from the House of Representatives website.', 'empty'); return; }
        view.innerHTML = '<p class="g-meta g-listcount">Changes that members of the House of Representatives proposed to bills, in ' + plural(list.length, 'document', 'documents') + '. Being listed means accepted for debate, not adopted. From the <a href="https://hr.parliament.gov.np/np/amendments-on-bill" target="_blank" rel="noopener">official list</a>.</p><ul class="g-list">' +
            list.map((a, i) => '<li class="g-row"><div><span class="g-row-t" lang="ne">' + esc(a.title) + '</span>' + amendmentBlock(a, 'amendment-' + i) + '</div><span></span></li>').join('') + '</ul>';
    }

    // ── Bills ────────────────────────────────────────────────────────────────
    async function renderBills() {
        view.innerHTML = state('Loading bills…');
        let d;
        try { d = await (await fetch('/api/parliament/bills')).json(); }
        catch (_) { view.innerHTML = state('Couldn’t load the bills. <button type="button" class="g-link" data-retry>Try again</button>', 'error'); return; }
        const bills = d.bills || [];
        if (!bills.length) { view.innerHTML = state('No bills saved yet. They arrive from the Parliament bills feed.', 'empty'); return; }
        view.innerHTML = '<p class="g-meta g-listcount">' + plural(bills.length, 'bill', 'bills') + ' registered in the House of Representatives and the National Assembly. A bill in both houses shows once, with each house’s stage.</p><ul class="g-list">' +
            bills.map((b, i) => {
                const houses = b.houses || [];
                const hh = houses.find(h => h.house === 'hr') || houses[0] || {};
                const houseRows = houses.map(h =>
                    '<div class="g-row-s"><span lang="ne">' + esc(h.house_np) + '</span>' + (h.date ? ' · registered ' + esc(h.date) : '') + ' · <span class="bill-status" data-code="' + esc(h.code) + '" data-house="' + esc(h.house) + '">checking the stage…</span></div>').join('');
                const actions = hh.url
                    ? '<div class="g-row-x"><a class="g-link" href="' + esc(hh.url) + '" target="_blank" rel="noopener">Read the bill' + ico('external-link') + '</a><button type="button" class="g-link" data-bill="' + esc(hh.url) + '" aria-controls="bill-' + i + '" aria-expanded="false">' + ico('sparkles') + (b.analyzed ? 'Show the AI analysis' : 'Analyse with AI') + '</button></div>'
                    : '';
                return '<li class="g-row"><div><span class="g-row-t" lang="ne">' + esc(b.title) + '</span>' +
                    (b.ministry ? '<div class="g-row-s" lang="ne">' + esc(b.ministry) + '</div>' : '') + houseRows + actions +
                    '<section class="g-ai-panel" id="bill-' + i + '" aria-label="AI analysis" hidden></section>' +
                    (b.amendments || []).map((a, n) => amendmentBlock(a, 'bill-' + i + '-amendment-' + n)).join('') + '</div>' +
                    (b.is_new ? '<span class="g-row-n">New</span>' : '<span></span>') + '</li>';
            }).join('') + '</ul>';
        fetch('/api/parliament/bills/seen', {method: 'POST'}).catch(() => {});
        badgeBillsTab(0);
        bills.forEach(b => (b.houses || []).forEach(async h => {
            try {
                const s = await (await fetch('/api/parliament/bill-status?code=' + encodeURIComponent(h.code) + '&house=' + encodeURIComponent(h.house))).json();
                const el = view.querySelector('.bill-status[data-code="' + h.code + '"][data-house="' + h.house + '"]');
                if (!el) return;
                const passed = /Authenticated|Passed/.test(s.status || '');
                const prog = s.reached && s.total ? ' (stage ' + s.reached + ' of ' + s.total + ')' : '';
                el.innerHTML = '<b' + (passed ? ' class="g-civic"' : '') + ' lang="ne" title="' + esc(s.status || '') + '">' + esc(s.status_np || 'दर्ता') + '</b>' + (s.date ? ' ' + esc(s.date) : '') + esc(prog);
            } catch (_) {
                const el = view.querySelector('.bill-status[data-code="' + h.code + '"][data-house="' + h.house + '"]');
                if (el) el.textContent = 'stage unknown';
            }
        }));
    }

    async function loadHoldings() {
        if (holdings) return holdings;
        try { holdings = ((await (await fetch('/api/nepse/portfolio')).json()).holdings || []).map(h => h.symbol).filter(Boolean); }
        catch (_) { holdings = []; }
        return holdings;
    }

    async function holdingsImpact(text) {
        const mine = await loadHoldings();
        if (!mine.length) return '<h4>Your holdings</h4><p>You have no holdings saved. <a href="/settings#portfolio">Add your portfolio</a> to see which of your shares a bill names.</p>';
        const named = mine.filter(sym => new RegExp('(^|[^A-Z0-9])' + sym.replace(/[^A-Z0-9]/gi, '') + '([^A-Z0-9]|$)').test(text));
        return '<h4>Your holdings</h4><p>' + (named.length
            ? 'This analysis names ' + named.map(s => '<a href="/nepse?symbol=' + encodeURIComponent(s) + '">' + esc(s) + '</a>').join(', ') + ' from your portfolio. Read the NEPSE impact section above for how.'
            : 'None of your ' + plural(mine.length, 'holding', 'holdings') + ' are named. The NEPSE impact section above lists the sectors it may touch.') + '</p>';
    }

    async function analyzeBill(url, btn, refresh) {
        const box = document.getElementById(btn.getAttribute('aria-controls')) || btn.closest('li').querySelector('.g-ai-panel');
        if (!refresh && box.dataset.loaded) {
            box.hidden = !box.hidden;
            btn.setAttribute('aria-expanded', String(!box.hidden));
            return;
        }
        const label = btn.innerHTML;
        const [doc, name] = 'amendment' in btn.dataset ? ['amendments', 'AI summary of amendments'] : ['bill', 'AI analysis'];
        btn.disabled = true;
        box.hidden = false;
        btn.setAttribute('aria-expanded', 'true');
        box.innerHTML = '<p class="g-state" role="status">' + (refresh ? 'Reading the ' + doc + ' again…' : 'Reading the ' + doc + ' PDF. This can take a minute or two.') + '</p>';
        const ctrl = new AbortController(); const to = setTimeout(() => ctrl.abort(), 120000);
        try {
            const r = await fetch('/api/nepse/bill-analyze?url=' + encodeURIComponent(url) + (refresh ? '&refresh=1' : ''), {signal: ctrl.signal});
            const d = await r.json();
            if (d.analysis) {
                box.dataset.loaded = '1';
                box.innerHTML = '<h3 class="g-ai-h">' + ico('sparkles') + name + '</h3><div class="g-prose g-ai-out">' + mdToHtml(d.analysis) + '</div>' +
                    (doc === 'bill' ? '<div class="g-ai-holdings">' + await holdingsImpact(d.analysis) + '</div>' : '') +
                    '<p class="g-ai">Written by AI from the ' + doc + ' text' + (d.cached ? ', saved earlier' : '') + '. Check it against the ' + doc + ' before relying on it.' + (doc === 'amendments' ? ' The PDF’s font scrambles some Nepali letters, so names and clause numbers can be wrong.' : '') + ' <button type="button" class="g-link" data-bill-refresh="' + esc(url) + '">Analyse again</button></p>';
                btn.innerHTML = ico('sparkles') + 'Hide the ' + name;
            } else {
                box.innerHTML = '<p class="g-state empty">' + esc(d.error || 'Couldn’t analyse the ' + doc + ' right now. Try again later.') + '</p>';
                btn.innerHTML = label;
            }
        } catch (err) {
            box.innerHTML = '<p class="g-state error">' + (err.name === 'AbortError' ? 'The analysis took too long. The AI server may be busy; try again in a few minutes.' : 'Couldn’t analyse the ' + doc + ' right now. Try again later.') + '</p>';
            btn.innerHTML = label;
        } finally {
            clearTimeout(to);
            btn.disabled = false;
        }
    }

    // ── Members ──────────────────────────────────────────────────────────────
    function scoringNote() {
        const meta = MEMBERS && MEMBERS.scoring; if (!meta) return '';
        const w = meta.effective_weights || {}, avail = meta.data_availability || {};
        const parts = Object.keys(w).sort((a, b) => w[b] - w[a]).map(k => esc(k) + ' ' + Math.round(w[k] * 100) + '%');
        if (!parts.length) return '';
        const missing = Object.keys(avail).filter(k => avail[k] === false);
        let note = 'The score weighs ' + parts.join(', ') + '.';
        if (missing.length) note += ' There is no data yet for ' + missing.map(esc).join(', ') + ', so its weight goes to the others; missing data never counts against a member.';
        note += ' The percentile ranks a member within their party; parties with fewer than 5 members are pooled. Engagement and committee scores are relative to the most active member; attendance is meetings present out of meetings recorded.';
        return '<details class="g-how"><summary>How the score is worked out</summary><p>' + note + '</p></details>';
    }

    async function renderMembers() {
        view.innerHTML = state('Loading members…');
        try { MEMBERS = await (await fetch('/api/parliament/members')).json(); }
        catch (_) { view.innerHTML = state('Couldn’t load the members. <button type="button" class="g-link" data-retry>Try again</button>', 'error'); return; }
        const partyOpts = '<option value="">All parties</option>' + MEMBERS.parties.map(p => '<option>' + esc(p) + '</option>').join('');
        const distOpts = '<option value="">All districts</option>' + MEMBERS.districts.map(p => '<option>' + esc(p) + '</option>').join('');
        const scored = MEMBERS.members.some(m => m.score);
        const sortSel = scored ? '<label class="g-sr" for="fs">Sort members</label><select class="g-input" id="fs"><option value="score">Highest score first</option><option value="sessions">Most sessions spoken</option><option value="name">By name</option></select>' : '';
        view.innerHTML = '<form class="g-filterbar g-filterbar-4" role="search" data-members-filter><div class="g-search-box">' + ico('search') + '<label class="g-sr" for="fq">Search members</label><input id="fq" type="search" placeholder="Search members"></div>' +
            '<label class="g-sr" for="fp">Party</label><select class="g-input" id="fp">' + partyOpts + '</select><label class="g-sr" for="fd">District</label><select class="g-input" id="fd">' + distOpts + '</select>' + sortSel + '</form>' +
            '<div class="g-listhead"><p class="g-meta" id="mcount" aria-live="polite"></p><button type="button" class="g-link" data-refresh-roster>' + ico('refresh-cw') + 'Update the member list</button></div>' + scoringNote() +
            '<div class="g-scroll"><table class="g-table"><thead><tr><th scope="col">Member</th><th scope="col">District</th><th scope="col">Party</th>' + (scored ? '<th scope="col" class="n">Score</th>' : '') + '<th scope="col" class="n">Sessions spoken</th></tr></thead><tbody id="mbody"></tbody></table></div>';
        ['fp', 'fd', 'fq', 'fs'].forEach(id => { const el = document.getElementById(id); if (el) el.addEventListener('input', drawMembers); });
        view.querySelector('[data-members-filter]').addEventListener('submit', e => e.preventDefault());
        drawMembers();
    }

    function drawMembers() {
        const p = document.getElementById('fp').value, dist = document.getElementById('fd').value, s = (document.getElementById('fq').value || '').toLowerCase();
        const sortEl = document.getElementById('fs'); const sort = sortEl ? sortEl.value : 'sessions';
        const scored = !!sortEl;
        const list = MEMBERS.members.filter(m => (!p || m.party === p) && (!dist || m.district === dist) && (!s || m.english.toLowerCase().includes(s) || m.nepali.includes(s)));
        if (sort === 'score') list.sort((a, b) => ((b.score && b.score.composite) || 0) - ((a.score && a.score.composite) || 0) || a.english.localeCompare(b.english));
        else if (sort === 'name') list.sort((a, b) => a.english.localeCompare(b.english));
        else list.sort((a, b) => (b.sessions || 0) - (a.sessions || 0) || a.english.localeCompare(b.english));
        document.getElementById('mcount').textContent = 'Showing ' + list.length + ' of ' + MEMBERS.total + ' members';
        document.getElementById('mbody').innerHTML = list.length ? list.map(m =>
            '<tr><td><a class="g-cell-t" href="?mp=' + esc(m.id) + '" data-go-mp="' + esc(m.id) + '">' + esc(m.english) + '</a><div class="g-cell-s" lang="ne">' + esc(m.nepali) + '</div>' + govTag(m) + '</td><td>' + esc(m.district) + '</td><td>' + esc(m.party) + '</td>' +
            (scored ? '<td class="n">' + (m.score ? m.score.composite.toFixed(0) : '—') + '</td>' : '') + '<td class="n">' + (m.sessions || 0) + '</td></tr>'
        ).join('') : '<tr><td colspan="' + (scored ? 5 : 4) + '">No members match. Clear the search or choose another party.</td></tr>';
    }

    async function refreshRoster(btn) {
        btn.disabled = true; btn.textContent = 'Updating the member list…';
        await fetch('/api/parliament/members/refresh', {method: 'POST'}).catch(() => {});
        setTimeout(() => { MEMBERS = null; renderMembers(); }, 5000);
    }

    async function renderMp(id) {
        view.innerHTML = state('Loading the member…');
        if (!MEMBERS) { try { MEMBERS = await (await fetch('/api/parliament/members')).json(); } catch (_) {} }
        let d, official;
        try {
            const results = await Promise.all([
                fetch('/api/parliament/mp?id=' + encodeURIComponent(id)).then(r => r.json()),
                fetch('/api/parliament/official/member?id=' + encodeURIComponent(id)).then(r => r.json()).catch(() => ({official: null})),
            ]);
            d = results[0]; official = results[1].official;
        } catch (_) { view.innerHTML = back('Members', 'members') + state('Couldn’t load this member. <button type="button" class="g-link" data-retry>Try again</button>', 'error'); return; }
        let html = back('Members', 'members');
        const img = d.image ? '<img class="g-avatar" src="' + esc(d.image) + '" alt="" width="64" height="64" loading="lazy" data-hide-broken>' : '';
        html += '<div class="g-detail-h g-person">' + img + '<div><h2>' + esc(d.english) + '</h2><p class="g-meta"><span lang="ne">' + esc(d.nepali) + '</span> · ' + esc(d.district) + ' · ' + esc(d.party) + '</p>' + govTag(d) + '</div></div>';
        const sc = (MEMBERS && MEMBERS.members || []).find(m => String(m.id) === String(id));
        const figs = [];
        if (sc && sc.score) figs.push('<div class="g-value" data-area="civic"><div class="g-value-label">Score</div><span class="g-fig">' + sc.score.composite.toFixed(0) + '</span><div class="g-value-note">' + Math.round(sc.score.percentile) + 'th percentile in ' + esc(sc.score.peer_group || 'their party') + '</div></div>');
        if (official && official.total) figs.push('<div class="g-value" data-area="civic"><div class="g-value-label"><span lang="ne">उपस्थिति</span> Attendance</div><span class="g-fig">' + esc(official.rate) + '%</span><div class="g-value-note">present at ' + esc(official.present) + ' of ' + esc(official.total) + ' recorded meetings</div></div>');
        if (figs.length) html += '<div class="g-values n2">' + figs.join('') + '</div>';
        if (sc && sc.score) {
            const s = sc.score, w = (MEMBERS.scoring && MEMBERS.scoring.effective_weights) || {};
            const part = (label, value, weight) => '<div class="g-kv"><span>' + label + (weight ? ' <span class="g-meta">' + Math.round(weight * 100) + '% of the score</span>' : '') + '</span><b>' + value.toFixed(0) + '</b></div>';
            html += '<section class="g-section"><h3 class="g-section-h">What the score is made of</h3><div class="g-kvs">' + part('Speeches', s.engagement, w.engagement) + part('Attendance', s.participation, w.participation) + part('Committee work', s.committee, w.committee) + '</div>' +
                '<p class="g-meta">From ' + plural(s.speeches, 'attributed speech', 'attributed speeches') + ', ' + (s.meetings_total ? s.meetings_present + ' of ' + s.meetings_total + ' meetings attended' : 'no recorded meetings') + ' and ' + plural(s.committee_count, 'committee', 'committees') + '.</p>' + scoringNote() + '</section>';
        }
        if (official && official.total && (official.recent || []).length) {
            html += '<section class="g-section"><h3 class="g-section-h">Recent meetings</h3><ul class="g-list">' + official.recent.map(m => '<li class="g-row"><a class="g-row-t g-row-t-sm" href="?meeting=' + esc(m.id) + '" data-go-meeting="' + esc(m.id) + '">' + esc(m.title) + '</a><span class="' + (m.status === 'present' ? 'g-row-n' : 'g-meta') + '">' + (m.status === 'present' ? 'Present' : 'Absent') + '</span></li>').join('') + '</ul></section>';
        }
        if (official && official.committees && official.committees.length) {
            html += '<section class="g-section"><h3 class="g-section-h">Committees</h3><ul class="g-list">' + official.committees.map(c => '<li class="g-row"><a class="g-row-t g-row-t-sm" href="' + esc(c.source_url) + '" target="_blank" rel="noopener">' + esc(c.title) + '</a><span class="g-meta">' + esc(c.role || '') + '</span></li>').join('') + '</ul></section>';
        }
        if (d.topics && d.topics.length) html += '<section class="g-section"><h3 class="g-section-h">Topics raised <span class="g-meta">in analysed sessions</span></h3><div class="g-tags">' + chips(d.topics) + '</div></section>';
        if (d.contributions && d.contributions.length) {
            html += '<section class="g-section"><h3 class="g-section-h">Sessions they spoke in</h3><ul class="g-list">' + d.contributions.map(c =>
                '<li class="g-row"><div><a class="g-row-t g-row-t-sm" href="?session=' + esc(c.video_id) + '" data-go-session="' + esc(c.video_id) + '">' + esc(c.title || c.video_id) + '</a>' +
                (c.summary ? '<div class="g-row-s">' + esc(c.summary) + '</div>' : '') + ((c.topics || []).length ? '<div class="g-tags">' + chips(c.topics) + '</div>' : '') + '</div><span class="g-meta">' + esc(c.date || '') + '</span></li>').join('') + '</ul></section>';
        } else {
            html += state('No speeches matched to this member in the analysed sessions yet.', 'empty');
        }
        if (d.silent_sessions && d.silent_sessions.length) {
            html += '<details class="g-disclose"><summary>Analysed sessions with no matched speech (' + d.silent_sessions.length + ')' + ico('chevron-down') + '</summary><p class="g-meta">This comes from matching names in captions. It is not an attendance record.</p><ul class="g-list">' +
                d.silent_sessions.map(s => '<li class="g-row"><a class="g-row-t g-row-t-sm" href="?session=' + esc(s.video_id) + '" data-go-session="' + esc(s.video_id) + '">' + esc(s.title || s.video_id) + '</a><span></span></li>').join('') + '</ul></details>';
        }
        view.innerHTML = html;
    }

    // ── Events ───────────────────────────────────────────────────────────────
    tabs.forEach(t => t.addEventListener('click', () => selectTab(t.dataset.parlTab)));
    document.querySelector('[role="tablist"]')?.addEventListener('keydown', e => {
        if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
        const i = tabs.indexOf(document.activeElement); if (i < 0) return;
        const next = tabs[(i + (e.key === 'ArrowRight' ? 1 : tabs.length - 1)) % tabs.length];
        next.focus(); selectTab(next.dataset.parlTab);
    });

    view.addEventListener('click', e => {
        const t = e.target;
        const nav = t.closest('[data-go-session],[data-go-meeting],[data-go-mp],[data-back]');
        if (nav && !e.metaKey && !e.ctrlKey) {
            e.preventDefault();
            if (nav.dataset.back) { tab = nav.dataset.back; go({}); }
            else if (nav.dataset.goSession) go({session: nav.dataset.goSession});
            else if (nav.dataset.goMeeting) go({meeting: nav.dataset.goMeeting});
            else go({mp: nav.dataset.goMp});
            return;
        }
        const b = t.closest('button');
        if (!b) return;
        if (b.dataset.retry !== undefined) route();
        else if (b.dataset.refreshOfficial !== undefined) refreshOfficial(b);
        else if (b.dataset.transcript) toggleTranscript(b);
        else if (b.dataset.analyze) analyze(b.dataset.analyze, b);
        else if (b.dataset.reanalyze) reanalyze(b.dataset.reanalyze);
        else if (b.dataset.recheck) recheck(b.dataset.recheck, b);
        else if (b.dataset.excerpt !== undefined) speakerExcerpt(b);
        else if (b.dataset.expand) { const st = excerpts[b.dataset.expand]; if (st) { if (b.dataset.dir === '-1') st.before += 700; else st.after += 700; renderExcerpt(b.dataset.expand); } }
        else if (b.dataset.bill) analyzeBill(b.dataset.bill, b, false);
        else if (b.dataset.billRefresh) { const li = b.closest('li'); analyzeBill(b.dataset.billRefresh, [...li.querySelectorAll('[data-bill]')].find(x => x.dataset.bill === b.dataset.billRefresh), true); }
        else if (b.dataset.refreshRoster !== undefined) refreshRoster(b);
    });
    view.addEventListener('input', e => {
        const key = e.target.dataset?.filterAttendance;
        if (!key) return;
        const s = e.target.value.toLowerCase();
        document.querySelectorAll('#' + key + ' [data-attendee]').forEach(el => { el.hidden = !!s && !el.dataset.attendee.includes(s); });
    });
    view.addEventListener('error', e => { if (e.target.matches?.('img[data-hide-broken]')) e.target.remove(); }, true);
    window.addEventListener('popstate', route);

    document.querySelector('[data-parl-check]')?.addEventListener('click', async e => {
        const b = e.currentTarget;
        b.disabled = true; b.textContent = 'Checking Parliament…';
        await fetch('/api/refresh/parliament', {method: 'POST'}).catch(() => {});
        setTimeout(() => location.reload(), 9000);
    });

    loadValues();
    route();
})();
