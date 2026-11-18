// News: tabs (Top, For you, Developing, Saved, All), one Filters menu for All, one search
// field with Ask, the value row and the listening queue. Story rows weigh by outlet count.
(() => {
    const $ = (selector, root = document) => root.querySelector(selector);
    const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
    const panel = $('#news-panel');
    const store = {
        get(key, fallback) { try { return localStorage.getItem(key) || fallback; } catch (_) { return fallback; } },
        set(key, value) { try { localStorage.setItem(key, value); } catch (_) {} },
    };
    const TABS = ['top', 'for-you', 'developing', 'saved', 'all'];
    const params = new URLSearchParams(location.search);
    const urlTab = TABS.includes(params.get('tab')) ? params.get('tab') : null;
    let tab = urlTab || 'top';
    const DESKS = ['all', 'nepal', 'business', 'world', 'technology'];
    let desk = DESKS.includes(store.get('mdNewsDesk')) ? store.get('mdNewsDesk') : 'all';

    let ALL = [], SOURCES = [], TOPICS = [], COUNTS = {all: 0, unread: 0, new: 0};
    let active = 'all', readFilter = 'unread', offset = 0, hasMore = false, searchQ = '', newSince = '', newsWindow = '30d';
    let newsSort = store.get('mdNewsSort', 'latest') === 'top' ? 'top' : 'latest';
    let viewMode = store.get('mdNewsView', 'timeline') === 'topics' ? 'topics' : 'timeline';
    let requestVersion = 0, pageController = null, firstLoad = true, tabVersion = 0;
    const PAGE = 50;
    const pageCache = new Map();
    let cacheGeneration = 0;
    function invalidateNewsCache() { pageCache.clear(); cacheGeneration++; }
    document.addEventListener('news-state-changed', invalidateNewsCache);

    const esc = s => String(s == null ? '' : s).replace(/[&<>"]/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]));
    const decoder = document.createElement('textarea');
    // Feeds send excerpts with HTML entities (&#8211;); show them as the characters they are.
    const plain = s => { if (!s || !s.includes('&')) return s || ''; decoder.innerHTML = s; return decoder.value; };
    const cap = n => (n > 99 ? '99+' : String(Math.max(0, n || 0)));
    const plural = (n, one, many) => cap(n) + ' ' + (n === 1 ? one : many);
    const icon = name => '<svg class="g-ico sm" aria-hidden="true"><use href="' + ($('.g-shell use')?.getAttribute('href') || '/static/icons.svg#').replace(/#.*$/, '#' + name) + '"></use></svg>';
    const when = iso => iso ? new Intl.DateTimeFormat('en', {month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit', timeZone: 'Asia/Kathmandu'}).format(new Date(iso)) : '';

    // ── Value row ────────────────────────────────────────────────────────────
    function setCount(key, n) {
        const el = $('[data-news-count="' + key + '"]');
        if (el && Number.isFinite(n)) el.textContent = cap(n);
    }
    // Resolves with the 30-day counts as soon as they arrive; saved and developing fill in later.
    async function loadOverview() {
        let counts = null;
        try {
            const d = await (await fetch('/api/news?status=unread&limit=1&window=30d')).json();
            if (d.counts) { counts = d.counts; setCount('new', d.counts.new); setCount('unread', d.counts.unread); }
            if (d.sources && !SOURCES.length) { SOURCES = d.sources; renderSources(); }
            if (!newSince && d.since) newSince = d.since;
        } catch (_) { /* the figures stay as dashes */ }
        json('/api/news/saved?limit=1').then(d => setCount('saved', (d.folders || []).reduce((sum, f) => sum + (f.count || 0), 0))).catch(() => {});
        briefing().then(d => setCount('developing', (d.items || []).filter(item => outlets(item).length >= 3).length)).catch(() => {});
        return counts;
    }
    let briefingRequest = null;
    const briefing = () => (briefingRequest ||= json('/api/news/briefing').catch(error => { briefingRequest = null; throw error; }));

    // ── Story rows ───────────────────────────────────────────────────────────
    function outlets(n) {
        const names = new Set([n.source_name, ...(n.also || []).map(a => a.name)].filter(Boolean));
        return [...names];
    }
    const weight = () => '';

    function hl(s) {
        const e = esc(plain(s));
        if (!searchQ) return e;
        const q = esc(searchQ).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
        if (!q) return e;
        try { return e.replace(new RegExp(q, 'gi'), m => '<mark>' + m + '</mark>'); } catch (_) { return e; }
    }

    function storyHtml(n, note = '') {
        const names = outlets(n);
        const others = (n.also || []).filter(a => a.name !== n.source_name);
        const title = n.translated_title && !n.title ? n.translated_title : n.title;
        const translatedText = (n.translated_title || '') + ' ' + (n.translated_excerpt || '');
        const hasTranslation = !!(n.translated_title || n.translated_excerpt) && n.title;
        const hit = !!searchQ && translatedText.toLowerCase().includes(searchQ.toLowerCase());
        const translation = hasTranslation
            ? '<div class="g-story-tr" lang="en"' + (hit ? '' : ' hidden') + '>' +
                (n.translated_title ? '<p>' + hl(n.translated_title) + '</p>' : '') +
                (n.translated_excerpt ? '<p>' + hl(n.translated_excerpt) + '</p>' : '') + '</div>'
            : '';
        const meta = [
            '<span class="g-src">' + esc(n.source_name || '') + '</span>',
            '<span>' + esc(n.date || when(n.published_at || n.first_seen_at)) + '</span>',
        ];
        // A new development in a story the reader already read: shown, but not counted as unread.
        if (n.is_update && !n.is_read) meta.unshift('<span class="g-tag" title="New development in a story you read">Update</span>');
        if (others.length) meta.push('<button type="button" class="g-link" data-outlets aria-expanded="false">' + cap(names.length) + ' outlets</button>');
        if (note) meta.push('<span>' + esc(note) + '</span>');
        if (n.comments && n.comments !== n.url) meta.push('<a href="' + esc(n.comments) + '" target="_blank" rel="noopener">Comments</a>');
        if (n.source_key === 'bills') meta.push('<a href="/parliament">Open in Parliament, Bills</a>');
        const svid = n.source_key === 'parliament' ? ((n.url || '').match(/(?:v=|youtu\.be\/|\/live\/)([\w-]{11})/) || [])[1] : null;
        if (svid) meta.push('<a href="/parliament?session=' + svid + '">Analyse this session</a>');
        const actions = [];
        if (hasTranslation) actions.push('<button type="button" data-translation-toggle aria-expanded="' + hit + '">' + icon('languages') + 'Show English</button>');
        else if (n.language === 'nepali') actions.push('<span class="g-menu-note">No English yet</span>');
        if (n.section === 'uncategorized') actions.push('<button type="button" data-classify-id="' + n.id + '">Classify</button>');
        if (actions.length) meta.push('<details class="g-pop g-more"><summary aria-label="More actions">' + icon('ellipsis') + '</summary><div class="g-pop-panel g-menu">' + actions.join('') + '</div></details>');
        const reports = others.length
            ? '<ul class="g-outlets" hidden>' + others.map(a => '<li><a href="' + esc(a.url) + '" target="_blank" rel="noopener">' + esc(a.name || 'Source') + '</a>' + (a.title ? ' <span>' + esc(plain(a.title)) + '</span>' : '') + '</li>').join('') + '</ul>'
            : '';
        const unread = n.is_read === false;
        return '<article class="g-story' + weight(names.length) + (n.is_read ? ' read' : '') + '" data-url="' + esc(n.url) + '" data-id="' + n.id + '">' +
            '<span class="g-unread"' + (unread ? ' title="Unread"' : ' hidden') + '><span class="g-sr">Unread</span></span>' +
            '<div class="g-story-b"><h3 class="g-story-t"><a href="' + esc(n.url) + '" data-open-story="' + n.id + '">' + hl(title) + '</a></h3>' +
            (n.excerpt ? '<p class="g-story-x">' + hl(n.excerpt) + '</p>' : '') + translation +
            '<div class="g-story-m">' + meta.join('') + '</div>' + reports + '</div></article>';
    }
    // Related developments of one story sit under its first-listed story, collapsed.
    function storiesHtml(items, note) {
        if (!items.length) return '';
        const threads = new Map();
        items.forEach(item => { if (item.thread_id) threads.set(item.thread_id, (threads.get(item.thread_id) || []).concat(item)); });
        const row = item => storyHtml(item, note ? note(item) : '');
        const html = items.map(item => {
            const thread = item.thread_id && threads.get(item.thread_id);
            if (!thread || thread.length < 2) return row(item);
            if (thread[0] !== item) return '';
            const rest = thread.slice(1);
            return row(item) + '<details class="g-thread"><summary>' + plural(rest.length, 'more development', 'more developments') + ' in this story</summary>' +
                rest.map(row).join('') + '</details>';
        }).join('');
        return '<div class="g-stories-list">' + html + '</div>';
    }
    // The reader's "Next story" follows the list on screen.
    function publishList() {
        window.ngStoryList = $$('.g-story', panel).map(el => ({id: Number(el.dataset.id), url: el.dataset.url, title: $('.g-story-t a', el)?.textContent || ''}));
    }

    // ── Tabs ─────────────────────────────────────────────────────────────────
    function selectTab(next, focus) {
        tab = next;
        $$('[data-news-tab]').forEach(button => {
            const on = button.dataset.newsTab === tab;
            button.setAttribute('aria-selected', String(on));
            button.tabIndex = on ? 0 : -1;
            if (on && focus) button.focus();
        });
        panel.setAttribute('aria-labelledby', 'tab-' + tab);
        $('[data-news-filters]').hidden = tab !== 'all';
        if (tab !== 'all') $('[data-news-filters]').open = false;
        $('[data-news-desks]').hidden = tab !== 'all';
        renderDeskNote();
        loadTab();
    }
    async function loadTab() {
        const mine = ++tabVersion;
        if (tab === 'all') { panel.innerHTML = '<p class="g-state">Loading stories…</p>'; await fetchPage(true, true); return; }
        panel.innerHTML = '<p class="g-state">Loading…</p>';
        try {
            const html = await {top: topHtml, 'for-you': forYouHtml, developing: developingHtml, saved: savedHtml}[tab]();
            if (mine !== tabVersion) return;
            panel.innerHTML = html;
            publishList();
        } catch (_) {
            if (mine !== tabVersion) return;
            panel.innerHTML = '<p class="g-state error">Couldn\'t load these stories. Check your connection, then <button type="button" class="g-link" data-tab-retry>try again</button>.</p>';
        }
    }
    async function json(url) {
        const response = await fetch(url);
        if (!response.ok) throw new Error('request');
        return response.json();
    }
    async function topHtml() {
        const d = await briefing();
        const items = d.items || [];
        setCount('developing', items.filter(item => outlets(item).length >= 3).length);
        const head = '<div class="g-listhead"><p class="g-meta">The biggest stories of the last 24 hours, read ones included.</p><button type="button" class="g-link" data-news-summary>' + icon('sparkles') + 'Summarize today\'s news</button></div><div class="g-answer" data-summary-out hidden></div>';
        return head + (storiesHtml(items) || '<p class="g-state empty">No stories in the last 24 hours yet. Check back later or open <button type="button" class="g-link" data-news-tab-link="all">All</button>.</p>');
    }
    let followedInterests = new Set(), interestOptions = {topics: [], sources: [], sectors: [], companies: []};
    async function loadInterests() {
        try {
            const [currentInterests, options] = await Promise.all([json('/api/news/interests'), json('/api/news/interests/options')]);
            followedInterests = new Set((currentInterests.items || []).filter(x => x.followed).map(x => x.kind + ':' + x.value));
            interestOptions = options || interestOptions;
        } catch (_) { followedInterests = new Set(); }
    }
    function interestGroup(kind, label, items) {
        if (!items.length) return '';
        const ordered = items.slice().sort((a, b) => Number(followedInterests.has(kind + ':' + (b.value || b.key))) - Number(followedInterests.has(kind + ':' + (a.value || a.key))));
        return '<div class="g-interests"><span class="g-meta">' + label + '</span>' + ordered.slice(0, 12).map(t => {
            const value = t.value || t.key;
            return '<button type="button" class="g-chip" aria-pressed="' + followedInterests.has(kind + ':' + value) + '" data-interest-kind="' + kind + '" data-interest="' + esc(value) + '">' + esc(t.label || value) + '</button>';
        }).join('') + '</div>';
    }
    async function forYouHtml() {
        await loadInterests();
        const d = await json('/api/news/for-you?limit=12');
        const items = d.items || [];
        const tune = '<section class="g-tune" aria-labelledby="h-tune"><h3 id="h-tune">Tune For you</h3><p class="g-meta">Followed interests add weight to matching stories. Muted sources never show.</p>' +
            interestGroup('topic', 'Topics', interestOptions.topics || []) + interestGroup('sector', 'Sectors', interestOptions.sectors || []) +
            interestGroup('company', 'Companies', interestOptions.companies || []) + interestGroup('source', 'Sources', interestOptions.sources || []) +
            '<p class="g-tune-reset"><button type="button" class="g-link" data-reset-signals>Clear what it learned from your reading</button><button type="button" class="g-link" data-reset-interests>Reset interests</button></p></section>';
        return (storiesHtml(items, item => item.why || '') || '<p class="g-state empty">Nothing picked for you yet. Follow a few topics below.</p>') + tune;
    }
    async function developingHtml() {
        const d = await json('/api/news/developing?limit=12');
        return '<div class="g-listhead"><p class="g-meta">Stories the most outlets are following.</p></div>' +
            (storiesHtml(d.items || []) || '<p class="g-state empty">No story is being followed by several outlets right now.</p>');
    }
    let savedQuery = '', savedFolder = '';
    async function savedHtml() {
        const q = new URLSearchParams();
        if (savedQuery) q.set('q', savedQuery);
        if (savedFolder) q.set('folder', savedFolder);
        const d = await json('/api/news/saved?' + q);
        const folders = d.folders || [];
        if (!savedQuery && !savedFolder) setCount('saved', folders.reduce((sum, f) => sum + (f.count || 0), 0));
        const tools = '<form class="g-saved-tools" data-saved-form><div class="g-field"><label for="saved-search">Search saved</label><input id="saved-search" type="search" value="' + esc(savedQuery) + '"></div>' +
            '<div class="g-field"><label for="saved-folder">Folder</label><select id="saved-folder"><option value="">All folders</option>' +
            folders.map(f => '<option value="' + esc(f.folder) + '"' + (f.folder === savedFolder ? ' selected' : '') + '>' + esc(f.folder) + ' (' + cap(f.count) + ')</option>').join('') +
            '</select></div><button type="submit" class="g-btn ghost sm">Show</button></form>';
        const empty = savedQuery || savedFolder ? '<p class="g-state empty">No saved stories match.</p>' : '<p class="g-state empty">Nothing saved yet. Open a story and press Save to keep it here.</p>';
        return tools + (storiesHtml(d.items || [], item => item.folder ? 'In ' + item.folder : '') || empty);
    }

    // ── All: filters, sections and days ──────────────────────────────────────
    function renderSources() {
        const select = $('#news-source');
        if (!select) return;
        select.innerHTML = '<option value="all">All sources</option>' + SOURCES.filter(s => s.count > 0)
            .map(s => '<option value="' + esc(s.key) + '"' + (s.key === active ? ' selected' : '') + '>' + esc(s.name) + ' (' + cap(s.count) + ')</option>').join('');
        select.value = active;
    }
    function syncFilters() {
        $('#news-window').value = newsWindow;
        $('#news-unread').checked = readFilter !== 'all';
        $$('[data-sort]').forEach(input => { input.checked = input.dataset.sort === newsSort; });
        $$('[data-view]').forEach(input => { input.checked = input.dataset.view === viewMode; });
        $$('[data-desk]').forEach(chip => chip.setAttribute('aria-pressed', String(chip.dataset.desk === desk)));
        const changed = (active !== 'all') + (newsWindow !== '30d') + (readFilter === 'all');
        const badge = $('[data-filter-count]');
        badge.hidden = !changed; badge.textContent = changed ? String(changed) : '';
    }

    // Opt-in market sources the reader has not turned on yet, fetched the first time Market is picked.
    let offMarketSources = null;
    async function renderDeskNote() {
        const note = $('[data-desk-note]');
        const show = () => tab === 'all' && desk === 'business';
        if (!show()) { note.hidden = true; return; }
        try { offMarketSources ||= ((await json('/api/news/sources')).sources || []).filter(s => s.desk === 'business' && s.opt_in && s.muted).map(s => s.name); } catch (_) { return; }
        note.hidden = !show() || !offMarketSources.length;
        if (note.hidden) return;
        note.innerHTML = 'More market sources are available: ' + esc(new Intl.ListFormat('en').format(offMarketSources)) +
            '. Turn them on in <a href="/settings#news-sources">Settings</a>.';
    }

    function fmtDay(d) {
        if (!d || d === 'undated') return 'Undated';
        const dt = new Date(d + 'T00:00:00');
        if (isNaN(dt)) return d;
        const t0 = new Date(); t0.setHours(0, 0, 0, 0);
        const diff = Math.round((t0 - dt) / 86400000);
        if (diff === 0) return 'Today';
        if (diff === 1) return 'Yesterday';
        return dt.toLocaleDateString('en', {weekday: 'short', month: 'short', day: 'numeric', year: 'numeric'});
    }

    function timelineHtml(items) {
        const groups = [], idx = {};
        for (const n of items) {
            const d = n.day || 'undated';
            if (idx[d] === undefined) { idx[d] = groups.length; groups.push({day: d, items: []}); }
            groups[idx[d]].items.push(n);
        }
        return groups.map((g, gi) => {
            const summary = '<details class="g-daygroup"' + (gi < 2 ? ' open' : '') + '><summary><h3>' + esc(fmtDay(g.day)) + '</h3><span class="g-meta">' + plural(g.items.length, 'story', 'stories') + '</span>' + icon('chevron-down') + '</summary>';
            // Top keeps the server's ranking within each day instead of splitting it by section.
            if (newsSort === 'top') return summary + storiesHtml(g.items) + '</details>';
            const sections = new Map();
            g.items.forEach(n => {
                const key = n.section || 'uncategorized';
                if (!sections.has(key)) sections.set(key, {label: n.section_label || 'Other', items: []});
                sections.get(key).items.push(n);
            });
            return summary + [...sections.values()].map(section => '<section class="g-day-section"><h4>' + esc(section.label) +
                ' <span class="g-meta">' + cap(section.items.length) + '</span></h4>' + storiesHtml(section.items) + '</section>').join('') + '</details>';
        }).join('');
    }

    function topicGroupHtml(topic) {
        let stories = '';
        if (newsSort === 'top') stories = storiesHtml(topic.items);
        else {
            const groups = new Map();
            topic.items.forEach(n => {
                const key = (n.day || 'undated') + '|' + n.language;
                if (!groups.has(key)) groups.set(key, {day: n.day, language: n.language, items: []});
                groups.get(key).items.push(n);
            });
            groups.forEach(group => {
                stories += '<p class="g-day">' + esc(fmtDay(group.day)) + ' · ' + esc(group.language === 'nepali' ? 'Nepali' : 'English') + '</p>' + storiesHtml(group.items);
            });
        }
        const ids = topic.items.map(n => n.id).join(',');
        const note = topic.key === 'uncategorized' ? '<p class="g-meta">These headlines do not have a clear subject yet.</p>' : '';
        const error = topic.error ? '<p class="g-state error">' + esc(topic.error) + '</p>' : '';
        const more = topic.has_more ? '<button type="button" class="g-btn ghost sm g-topic-more" data-section-more="' + esc(topic.key) + '"' +
            (topic.loading ? ' disabled' : '') + '>' + (topic.loading ? 'Loading…' : 'More in ' + esc(topic.label)) + '</button>' : '';
        return '<details class="g-topic" id="section-' + esc(topic.key) + '" data-section="' + esc(topic.key) + '"' + (topic.open ? ' open' : '') + '>' +
            '<summary><h3 class="g-topic-t">' + esc(topic.label) + '</h3><span class="g-meta">' + plural(topic.count, 'story', 'stories') + ' · ' + plural(topic.source_count, 'source', 'sources') + '</span>' + icon('chevron-down') + '</summary>' +
            note + stories + '<div class="g-topic-foot"><span class="g-meta">Showing ' + cap(topic.items.length) + ' of ' + cap(topic.count) + '</span>' + more +
            '<button type="button" class="g-link" data-topic-ids="' + ids + '">Mark these read</button></div>' + error + '</details>';
    }

    function catchupHtml() {
        return TOPICS.map(topicGroupHtml).join('');
    }

    const weekAgo = () => new Date(Date.now() - 7 * 86400000).toLocaleDateString('en', {day: 'numeric', month: 'short'});
    async function readOlder(button) {
        button.disabled = true; button.textContent = 'Marking…';
        try {
            const res = await fetch('/api/news/read-older', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({days: 7})});
            if (!res.ok) throw new Error();
            await fetchPage(true);
            loadOverview();
        } catch (_) { button.disabled = false; button.textContent = 'Couldn\'t mark them. Try again'; }
    }
    function listHead() {
        const total = viewMode === 'topics' ? TOPICS.reduce((sum, topic) => sum + topic.count, 0) : (COUNTS[readFilter] || 0);
        const what = {unread: 'unread', new: 'new', all: ''}[readFilter];
        const parts = [plural(total, (what ? what + ' ' : '') + 'story', (what ? what + ' ' : '') + 'stories')];
        if (desk !== 'all') parts.push(esc($('[data-desk="' + desk + '"]').textContent));
        if (active !== 'all') parts.push(esc((SOURCES.find(s => s.key === active) || {}).name || active));
        parts.push(newsWindow === 'all' ? 'full archive' : 'last 30 days');
        const newLink = readFilter === 'new' ? ' <button type="button" class="g-link" data-show-unread>Show all unread</button>' : '';
        const ranking = newsSort === 'top' ? '<details class="g-how"><summary>How Top is ranked</summary><p>Each day\'s stories rank by how many outlets covered them, where outlets placed them on their homepages, the source, freshness, topic impact and what you tend to open.</p></details>' : '';
        return '<div class="g-listhead"><p class="g-meta">' + parts.join(' · ') + newLink + '</p><span class="g-listhead-act"><button type="button" class="g-link" data-read-older>Mark older than a week read</button><button type="button" class="g-link" id="mark-all-read">' + icon('check') + 'Mark all read</button></span></div>' +
            '<div class="g-confirm" data-read-older-confirm hidden><p>Mark every story from before ' + esc(weekAgo()) + ' as read? This clears the backlog and can\'t be undone.</p><button type="button" class="g-btn sm" data-read-older-yes>Mark as read</button><button type="button" class="g-btn ghost sm" data-read-older-no>Cancel</button></div>' + ranking;
    }

    function renderList() {
        if (tab !== 'all') return;
        if (!ALL.length && !TOPICS.length) {
            const empty = searchQ ? 'No news matching “' + esc(searchQ) + '”.' : readFilter === 'all' ? 'No stories for these filters.' : 'No ' + readFilter + ' stories. You\'re all caught up.';
            panel.innerHTML = listHead() + '<p class="g-state empty">' + empty + '</p>';
            return;
        }
        let html = listHead() + (viewMode === 'topics' ? catchupHtml() : timelineHtml(ALL));
        if (viewMode === 'timeline' && hasMore) html += '<button type="button" id="loadmore" class="g-btn ghost g-loadmore">More stories</button>';
        // Done reads only what's on screen; stories behind "More in …" or a closed group stay unread.
        if (viewMode === 'topics' && readFilter === 'unread' && ALL.some(n => n.is_read === false)) {
            html += '<div class="g-done"><button type="button" class="g-btn sm" data-done>' + icon('check') + 'Done, mark shown stories read</button></div>';
        }
        panel.innerHTML = html;
        $$('[data-section]', panel).forEach(group => {
            group.ontoggle = () => {
                const topic = TOPICS.find(t => t.key === group.dataset.section);
                if (topic) topic.open = group.open;
            };
        });
        publishList();
    }

    let CLASSIFY_SUGGESTIONS = null;
    async function classificationSuggestions() {
        if (CLASSIFY_SUGGESTIONS) return CLASSIFY_SUGGESTIONS;
        try { CLASSIFY_SUGGESTIONS = (await json('/api/news/classification-suggestions')).suggestions || []; } catch (_) { CLASSIFY_SUGGESTIONS = []; }
        return CLASSIFY_SUGGESTIONS;
    }
    async function openClassificationEditor(button) {
        if (button.dataset.open === '1') return;
        button.dataset.open = '1';
        const editor = document.createElement('span');
        editor.className = 'g-classify';
        editor.innerHTML = '<select class="g-input" aria-label="Choose an existing category"><option value="">Choose a category…</option></select>' +
            '<input class="g-input" type="text" maxlength="60" placeholder="Or name a new one" aria-label="New category">' +
            '<button type="button" class="g-btn sm">Save</button>';
        $('.g-story-m', button.closest('.g-story')).after(editor);
        const select = $('select', editor), input = $('input', editor), save = $('button', editor);
        (await classificationSuggestions()).forEach(s => {
            const option = new Option(s.label + (s.count ? ' (' + cap(s.count) + ')' : ''), s.key || '');
            option.dataset.label = s.label;
            select.appendChild(option);
        });
        select.addEventListener('change', () => { if (select.value) input.value = select.selectedOptions[0].dataset.label || ''; });
        input.focus();
        save.onclick = async () => {
            const label = input.value.trim();
            if (!label) { input.focus(); return; }
            save.disabled = true; save.textContent = 'Saving…';
            try {
                const response = await fetch('/api/news/classify', {method: 'POST', headers: {'Content-Type': 'application/json'},
                    body: JSON.stringify({ids: [Number(button.dataset.classifyId)], label, key: select.value || null})});
                if (!response.ok) throw new Error();
                await fetchPage(true);
            } catch (_) { save.disabled = false; save.textContent = 'Try again'; }
        };
    }

    function newsParams() {
        const p = new URLSearchParams({status: readFilter});
        p.set('sort', newsSort);
        p.set('window', newsWindow);
        if (desk !== 'all') p.set('desk', desk);
        if (active !== 'all') p.set('source', active);
        if (searchQ) p.set('q', searchQ);
        if (newSince) p.set('since', newSince);
        return p;
    }

    async function loadSection(key) {
        const topic = TOPICS.find(t => t.key === key);
        if (!topic || topic.loading || !topic.has_more) return;
        const version = requestVersion;
        topic.loading = true; topic.error = ''; topic.open = true;
        renderList();
        const p = newsParams();
        p.set('section', key); p.set('limit', '20'); p.set('offset', String(topic.offset)); p.set('metadata', 'false');
        try {
            const res = await fetch('/api/news?' + p);
            if (!res.ok) throw new Error('Couldn\'t load more in this section. Try again.');
            const d = await res.json();
            if (version !== requestVersion) return;
            const ids = new Set(topic.items.map(n => n.id));
            topic.items.push(...(d.items || []).filter(n => !ids.has(n.id)));
            topic.offset += (d.items || []).length;
            topic.has_more = !!d.has_more;
            if (d.counts) topic.count = d.counts[readFilter] || 0;
            ALL = TOPICS.flatMap(t => t.items);
        } catch (error) {
            if (version !== requestVersion) return;
            topic.error = error.message;
        } finally {
            if (version === requestVersion) { topic.loading = false; renderList(); }
        }
    }

    function shownUnreadIds() {
        return $$('.g-story', panel).filter(el => !$('.g-unread', el).hidden && !el.parentElement.closest('details:not([open])'))
            .map(el => Number(el.dataset.id)).filter(Boolean);
    }

    async function markTopicRead(ids, btn) {
        btn.disabled = true; btn.textContent = 'Marking…';
        try {
            for (let i = 0; i < ids.length; i += 500) {
                const res = await fetch('/api/news/read-topic', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({ids: ids.slice(i, i + 500)})});
                if (!res.ok) throw new Error();
            }
            await fetchPage(true);
            loadOverview();
        } catch (_) { btn.disabled = false; btn.textContent = 'Try marking read again'; }
    }

    async function markAllRead(btn) {
        btn.disabled = true; btn.textContent = 'Marking…';
        try {
            const res = await fetch('/api/news/read-all', {method: 'POST'});
            if (!res.ok) throw new Error();
            newSince = new Date().toISOString();
            await fetchPage(true);
            loadOverview();
        } catch (_) { btn.disabled = false; btn.textContent = 'Try marking all read again'; }
    }

    async function fetchPage(reset, useCache = false) {
        if (!useCache) invalidateNewsCache();
        const generation = cacheGeneration;
        if (pageController) pageController.abort();
        pageController = new AbortController();
        const version = ++requestVersion;
        if (reset) { offset = 0; ALL = []; TOPICS = []; }
        syncFilters();
        const p = newsParams();
        const sectionsView = viewMode === 'topics';
        if (!sectionsView) {
            p.set('limit', String(PAGE));
            p.set('offset', String(offset));
            if (!reset) p.set('metadata', 'false');
        }
        panel.setAttribute('aria-busy', 'true');
        const cacheKey = JSON.stringify([viewMode, desk, active, readFilter, newsSort, newsWindow, searchQ, newSince]);
        try {
            const cached = useCache && reset && pageCache.get(cacheKey);
            let d;
            if (cached && Date.now() - cached.at < 15000) d = structuredClone(cached.data);
            else {
                const res = await fetch((sectionsView ? '/api/news/topics?' : '/api/news?') + p, {signal: pageController.signal});
                if (!res.ok) throw new Error();
                d = await res.json();
            }
            if (version !== requestVersion) return;
            if (reset && generation === cacheGeneration) {
                if (pageCache.size >= 8) pageCache.delete(pageCache.keys().next().value);
                pageCache.set(JSON.stringify([viewMode, desk, active, readFilter, newsSort, newsWindow, searchQ, newSince || d.since || '']),
                    {at: cached && Date.now() - cached.at < 15000 ? cached.at : Date.now(), data: structuredClone(d)});
            }
            if (d.sources) { SOURCES = d.sources; renderSources(); }
            if (d.counts) {
                COUNTS = d.counts;
                if (desk === 'all' && active === 'all' && !searchQ && newsWindow === '30d') { setCount('new', COUNTS.new); setCount('unread', COUNTS.unread); }
            }
            if (!newSince && d.since) newSince = d.since;
            if (firstLoad && readFilter === 'unread' && (COUNTS.unread || 0) === 0 && d.counts) {
                firstLoad = false;
                readFilter = 'all';
                return fetchPage(true);
            }
            firstLoad = false;
            if (sectionsView) {
                TOPICS = (d.topics || []).map((topic, i) => ({...topic, open: i < 3, offset: topic.items.length, loading: false, error: ''}));
                ALL = TOPICS.flatMap(topic => topic.items);
            } else {
                const items = d.items || [];
                ALL = ALL.concat(items);
                offset += items.length;
                hasMore = !!d.has_more;
            }
            renderList();
        } catch (error) {
            if (error.name === 'AbortError' || version !== requestVersion || tab !== 'all') return;
            panel.innerHTML = '<p class="g-state error">Couldn\'t load the news. Check your connection, then <button type="button" class="g-link" id="news-retry">try again</button>.</p>';
        } finally {
            if (version === requestVersion) panel.removeAttribute('aria-busy');
        }
    }

    // ── Search and Ask: one field ────────────────────────────────────────────
    let searchTimer = null;
    function runSearch() {
        if (tab !== 'all') { selectTab('all'); return; }
        panel.innerHTML = '<p class="g-state">' + (searchQ ? 'Searching for “' + esc(searchQ) + '”…' : 'Loading…') + '</p>';
        fetchPage(true);
    }
    const searchInput = $('#news-search');
    searchInput.addEventListener('input', () => {
        const v = searchInput.value.trim();
        if (v === searchQ) return;
        searchQ = v;
        clearTimeout(searchTimer);
        searchTimer = setTimeout(runSearch, 300);
    });
    searchInput.addEventListener('keydown', event => {
        if (event.key !== 'Enter') return;
        event.preventDefault();
        clearTimeout(searchTimer);
        searchQ = searchInput.value.trim();
        runSearch();
    });
    $('[data-news-search-form]').addEventListener('submit', async event => {
        event.preventDefault();
        const q = searchInput.value.trim();
        const out = $('#news-ask-ans');
        if (!q) { searchInput.focus(); return; }
        out.hidden = false;
        out.innerHTML = '<p class="g-meta">Reading recent stories to answer “' + esc(q) + '”…</p>';
        const ctrl = new AbortController();
        const timeout = setTimeout(() => ctrl.abort(), 90000);
        try {
            const r = await fetch('/api/news/ask', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({question: q}), signal: ctrl.signal});
            const d = await r.json();
            if (!d.answer) throw new Error();
            out.innerHTML = '<div class="g-prose">' + mdToHtml(d.answer) + '</div><p class="g-ai">AI answer from recent headlines. Check the stories before relying on it.</p>';
        } catch (_) {
            out.innerHTML = '<p>Ask isn\'t available right now. Try again in a few minutes, or search the stories instead.</p>';
        } finally { clearTimeout(timeout); }
    });

    async function loadNewsSummary(button, out, tries = 0) {
        out.hidden = false;
        if (!tries) out.innerHTML = '<p class="g-meta">Summarizing today\'s news…</p>';
        button.disabled = true;
        const ctrl = new AbortController();
        const timeout = setTimeout(() => ctrl.abort(), 90000);
        try {
            const d = await (await fetch('/api/nepse/news-summary?mode=news&refresh=0', {signal: ctrl.signal})).json();
            if (d.generating && tries < 24) setTimeout(() => loadNewsSummary(button, out, tries + 1), 5000);
            if (d.summary) out.innerHTML = '<div class="g-prose">' + mdToHtml(d.summary) + '</div><p class="g-ai">AI summary' + (d.cached && d.date ? ' from ' + esc(d.date) : '') + '. Check the stories before relying on it.</p>';
            else if (d.generating) out.innerHTML = '<p class="g-meta">Writing today\'s summary. This takes a minute.</p>';
            else throw new Error();
        } catch (_) {
            out.innerHTML = '<p>The summary isn\'t available right now. Try again later.</p>';
        } finally { clearTimeout(timeout); button.disabled = false; }
    }

    // ── Events ───────────────────────────────────────────────────────────────
    $('[role="tablist"]').addEventListener('click', event => {
        const button = event.target.closest('[data-news-tab]');
        if (button) selectTab(button.dataset.newsTab);
    });
    $('[role="tablist"]').addEventListener('keydown', event => {
        const i = TABS.indexOf(tab);
        const next = {ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: TABS.length - 1}[event.key];
        if (next == null) return;
        event.preventDefault();
        selectTab(TABS[(next + TABS.length) % TABS.length], true);
    });
    $$('[data-news-jump]').forEach(link => link.addEventListener('click', event => {
        event.preventDefault();
        const jump = link.dataset.newsJump;
        if (jump === 'saved' || jump === 'developing') { selectTab(jump); return; }
        readFilter = jump; firstLoad = false;
        selectTab('all');
        $('.g-news-bar').scrollIntoView({block: 'start', behavior: 'smooth'});
    }));
    const filters = $('[data-news-filters]');
    filters.addEventListener('change', event => {
        const t = event.target;
        if (t.id === 'news-window') newsWindow = t.value;
        else if (t.id === 'news-source') active = t.value;
        else if (t.id === 'news-unread') readFilter = t.checked ? 'unread' : 'all';
        else if (t.dataset.sort) { newsSort = t.dataset.sort; store.set('mdNewsSort', newsSort); }
        else if (t.dataset.view) { viewMode = t.dataset.view; store.set('mdNewsView', viewMode); }
        else return;
        fetchPage(true, true);
    });
    filters.addEventListener('click', event => {
        if (!event.target.closest('[data-filters-reset]')) return;
        active = 'all'; newsWindow = '30d'; readFilter = 'unread';
        fetchPage(true, true);
    });
    $('[data-news-desks]').addEventListener('click', event => {
        const chip = event.target.closest('[data-desk]');
        if (!chip || chip.dataset.desk === desk) return;
        desk = chip.dataset.desk;
        store.set('mdNewsDesk', desk);
        if (desk !== 'all' && active !== 'all' && (SOURCES.find(s => s.key === active) || {}).desk !== desk) active = 'all';
        renderDeskNote();
        fetchPage(true, true);
    });
    const closeMenu = el => { const menu = el.closest('.g-more'); if (menu) menu.open = false; };
    document.addEventListener('click', event => {
        if (filters.open && !filters.contains(event.target)) filters.open = false;
        $$('.g-more[open]', panel).forEach(menu => { if (!menu.contains(event.target)) menu.open = false; });
    });
    document.addEventListener('keydown', event => {
        if (event.key !== 'Escape') return;
        if (filters.open) { filters.open = false; $('summary', filters).focus(); }
        const menu = $('.g-more[open]', panel);
        if (menu) { menu.open = false; $('summary', menu).focus(); }
    });

    panel.addEventListener('click', async event => {
        const t = event.target;
        const open = t.closest('[data-open-story]');
        if (open) {
            event.preventDefault();
            const story = open.closest('.g-story');
            if (story && !story.classList.contains('read')) {
                story.classList.add('read');
                const mark = $('.g-unread', story); if (mark) mark.hidden = true;
                const item = ALL.find(n => n.url === story.dataset.url); if (item) item.is_read = true;
                invalidateNewsCache();
                fetch('/api/news/read', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({url: story.dataset.url})}).finally(invalidateNewsCache).catch(() => {});
            }
            window.openNewsReader(Number(open.dataset.openStory), open.href);
            return;
        }
        const outletsButton = t.closest('[data-outlets]');
        if (outletsButton) {
            const list = $('.g-outlets', outletsButton.closest('.g-story'));
            list.hidden = !list.hidden;
            outletsButton.setAttribute('aria-expanded', String(!list.hidden));
            return;
        }
        const translate = t.closest('[data-translation-toggle]');
        if (translate) {
            const box = $('.g-story-tr', translate.closest('.g-story'));
            if (!box) return;
            box.hidden = !box.hidden;
            translate.setAttribute('aria-expanded', String(!box.hidden));
            translate.lastChild.textContent = box.hidden ? 'Show English' : 'Hide English';
            closeMenu(translate);
            return;
        }
        const classify = t.closest('[data-classify-id]');
        if (classify) { closeMenu(classify); await openClassificationEditor(classify); return; }
        const done = t.closest('[data-done]');
        if (done) { markTopicRead(shownUnreadIds(), done); return; }
        const topicRead = t.closest('[data-topic-ids]');
        if (topicRead) { markTopicRead((topicRead.dataset.topicIds || '').split(',').map(Number).filter(Boolean), topicRead); return; }
        const more = t.closest('[data-section-more]');
        if (more) { loadSection(more.dataset.sectionMore); return; }
        const jump = t.closest('[data-section-jump]');
        if (jump) {
            const group = document.getElementById('section-' + jump.dataset.sectionJump);
            if (group) { group.open = true; group.scrollIntoView({behavior: 'smooth', block: 'start'}); }
            return;
        }
        if (t.closest('#mark-all-read')) { markAllRead(t.closest('#mark-all-read')); return; }
        if (t.closest('[data-read-older]')) { const box = $('[data-read-older-confirm]', panel); box.hidden = false; $('[data-read-older-yes]', box).focus(); return; }
        if (t.closest('[data-read-older-no]')) { $('[data-read-older-confirm]', panel).hidden = true; $('[data-read-older]', panel).focus(); return; }
        if (t.closest('[data-read-older-yes]')) { readOlder(t.closest('[data-read-older-yes]')); return; }
        if (t.closest('#loadmore')) { const lm = t.closest('#loadmore'); lm.textContent = 'Loading…'; lm.disabled = true; fetchPage(false); return; }
        if (t.closest('#news-retry')) { fetchPage(true); return; }
        if (t.closest('[data-tab-retry]')) { loadTab(); return; }
        if (t.closest('[data-show-unread]')) { readFilter = 'unread'; fetchPage(true, true); return; }
        const tabLink = t.closest('[data-news-tab-link]');
        if (tabLink) { selectTab(tabLink.dataset.newsTabLink); return; }
        const summary = t.closest('[data-news-summary]');
        if (summary) { loadNewsSummary(summary, $('[data-summary-out]', panel)); return; }
        const interest = t.closest('[data-interest]');
        if (interest) {
            const value = interest.dataset.interest, kind = interest.dataset.interestKind || 'topic';
            const followed = !followedInterests.has(kind + ':' + value);
            interest.setAttribute('aria-pressed', String(followed));
            await fetch('/api/news/interests', {method: 'PUT', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({kind, value, followed})}).catch(() => {});
            loadTab();
            return;
        }
        if (t.closest('[data-reset-signals]')) { await fetch('/api/news/signals/reset', {method: 'POST'}).catch(() => {}); loadTab(); return; }
        if (t.closest('[data-reset-interests]')) { await fetch('/api/news/interests', {method: 'DELETE'}).catch(() => {}); loadTab(); }
    });
    panel.addEventListener('submit', event => {
        if (!event.target.matches('[data-saved-form]')) return;
        event.preventDefault();
        savedQuery = $('#saved-search').value.trim();
        savedFolder = $('#saved-folder').value;
        loadTab();
    });

    $('[data-news-refresh]').addEventListener('click', async event => {
        const button = event.currentTarget;
        button.disabled = true; button.textContent = 'Checking the sources…';
        try { await fetch('/api/refresh/news', {method: 'POST'}); } catch (_) {}
        setTimeout(() => location.reload(), 9000);
    });

    // The player is replaced only when a sitting starts or ends, so playback isn't cut.
    let liveHtml = null;
    async function loadParliamentLive() {
        if (document.hidden) return;
        try {
            const html = await (await fetch('/api/nepse/parliament-live?live_only=1')).text();
            if (html !== liveHtml) { liveHtml = html; $('#parliament-live').innerHTML = html; }
        } catch (_) {}
    }
    loadParliamentLive();
    (window.ngPoll || setInterval)(loadParliamentLive, 120000);

    // ── Listening queue: batches with their running time ─────────────────────
    const queueBox = $('[data-listen-queue]');
    const scopeNames = {recent: 'new unread stories since you last listened', backlog: 'all unread stories from the last 30 days'};
    window.ngListen?.subscribe(s => {
        $$('[data-listen-scope]').forEach(select => { select.value = s.scope; });
        const nothingNew = s.state === 'done' && s.scope === 'recent' && !s.total;
        const show = nothingNew || (s.total > 0 && !['idle', 'done'].includes(s.state));
        queueBox.hidden = !show;
        if (!show) return;
        const other = s.scope === 'recent' ? 'backlog' : 'recent';
        const switchLabel = other === 'backlog' ? 'Listen to the last 30 days instead' : 'Only new since last time';
        $('[data-queue-note]').innerHTML = (nothingNew ? 'No new unread stories since you last listened. ' : 'Reading ' + scopeNames[s.scope] + '. ') +
            '<button type="button" class="g-link" data-queue-switch="' + other + '">' + switchLabel + '</button>';
        if (nothingNew) { $('[data-queue-total]').textContent = ''; $('[data-queue-batches]').innerHTML = ''; return; }
        const minutes = s.batches.reduce((sum, b) => sum + b.minutes, 0);
        $('[data-queue-total]').textContent = plural(s.total, 'story', 'stories') + ' · ' + window.ngListen.minutesLabel(minutes);
        $('[data-queue-batches]').innerHTML = s.batches.map(b => {
            const now = s.position >= b.start && s.position <= b.end;
            return '<li class="g-row' + (now ? ' g-now' : '') + '"' + (now ? ' aria-current="true"' : '') + '><div><span class="g-row-t">Stories ' + b.start + '–' + b.end + (now ? ', playing story ' + s.position : '') + '</span>' +
                (b.sections.length ? '<div class="g-row-s">' + esc(b.sections.slice(0, 4).join(', ')) + (b.sections.length > 4 ? ' and more' : '') + '</div>' : '') +
                '</div><span class="g-row-n">' + window.ngListen.minutesLabel(b.minutes) + '</span></li>';
        }).join('');
    });

    // Which unread stories Listen reads out: recent (default) or the 30-day backlog.
    const scopeWrap = $('[data-listen-scope-wrap]');
    if (scopeWrap) scopeWrap.hidden = !window.readerSpeech?.available;
    document.addEventListener('change', event => {
        const select = event.target.closest('[data-listen-scope]');
        if (select) window.ngListen?.setScope(select.value);
    });
    queueBox.addEventListener('click', event => {
        const next = event.target.closest('[data-queue-switch]');
        if (!next || !window.ngListen) return;
        window.ngListen.setScope(next.dataset.queueSwitch);
        window.ngListen.close();
        window.ngListen.start({scope: next.dataset.queueSwitch});
    });

    if (urlTab) selectTab(urlTab);
    const openingVersion = tabVersion;
    // Count what is new first, then move "last visit" to now. Without ?tab=, open on the
    // unread backlog by section, ranked, when there is one, and on Top when there isn't.
    loadOverview().then(counts => {
        fetch('/api/news/seen', {method: 'POST'}).catch(() => {});
        if (urlTab || tabVersion !== openingVersion) return;
        if (counts && counts.unread > 0) { readFilter = 'unread'; newsSort = 'top'; viewMode = 'topics'; firstLoad = false; selectTab('all'); }
        else selectTab('top');
    });
    const articleId = Number(params.get('article'));
    if (articleId > 0) window.openNewsReader(articleId, '');
})();
