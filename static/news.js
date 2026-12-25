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

    let ALL = [], SOURCES = [], DAYS = [], COUNTS = {all: 0, unread: 0, new: 0};
    let active = 'all', readFilter = 'unread', searchQ = '', newSince = '', newsWindow = '30d';
    let newsSort = store.get('mdNewsSort', 'latest') === 'top' ? 'top' : 'latest';
    const VIEWS = ['stories', 'topics', 'timeline'];
    let viewMode = VIEWS.includes(store.get('mdNewsView')) ? store.get('mdNewsView') : 'stories';
    // A search or a single outlet lists every match, not main stories apart from smaller reports.
    const splitDay = () => viewMode === 'stories' && !searchQ && active === 'all';
    let requestVersion = 0, pageController = null, firstLoad = true, tabVersion = 0;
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
            const d = await (await fetch('/api/news?limit=0&window=30d')).json();
            if (d.counts) { counts = d.counts; setCount('new', d.counts.new); setCount('main', d.counts.main); }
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
        if (n.is_read === false) actions.push('<button type="button" data-mark-read>' + icon('check') + 'Mark read</button>');
        if (n.section === 'uncategorized') actions.push('<button type="button" data-classify-id="' + n.id + '">Classify</button>');
        if (actions.length) meta.push('<details class="g-pop g-more"><summary aria-label="More actions">' + icon('ellipsis') + '</summary><div class="g-pop-panel g-menu">' + actions.join('') + '</div></details>');
        const reports = others.length
            ? '<ul class="g-outlets" hidden>' + others.map(a => '<li><a href="' + esc(a.url) + '" target="_blank" rel="noopener">' + esc(a.name || 'Source') + '</a>' + (a.title ? ' <span>' + esc(plain(a.title)) + '</span>' : '') + '</li>').join('') + '</ul>'
            : '';
        const unread = n.is_read === false;
        return '<article class="g-story' + weight(names.length) + (n.is_read ? ' read' : '') + '" data-url="' + esc(n.url) + '" data-id="' + n.id + '" data-at="' + esc(n.published_at || '') + '">' +
            '<span class="g-unread"' + (unread ? ' title="Unread"' : ' hidden') + '><span class="g-sr">Unread</span></span>' +
            '<div class="g-story-b"><h3 class="g-story-t"><a href="' + esc(n.url) + '" data-open-story="' + n.id + '">' + hl(title) + '</a></h3>' +
            (n.excerpt ? '<p class="g-story-x">' + hl(n.excerpt) + '</p>' : '') + translation +
            '<div class="g-story-m">' + meta.join('') + '</div>' + reports + '</div></article>';
    }
    // The other reports of one story sit under its first-listed one, collapsed. Those not in the
    // list, such as earlier days' or read ones, load when it opens.
    function storiesHtml(items, note) {
        if (!items.length) return '';
        const threads = new Map();
        items.forEach(item => { if (item.thread_id) threads.set(item.thread_id, (threads.get(item.thread_id) || []).concat(item)); });
        const row = item => storyHtml(item, note ? note(item) : '');
        const html = items.map(item => {
            const thread = item.thread_id ? threads.get(item.thread_id) : [item];
            const total = Math.max(thread.length, item.thread_total || 0);
            if (total < 2) return row(item);
            if (thread[0] !== item) return '';
            return row(item) + '<details class="g-thread" data-thread="' + item.thread_id + '" data-lead="' + item.id + '"' + (thread.length < total ? ' data-partial' : '') + '>' +
                '<summary>' + threadLabel(total - 1) + '</summary>' + thread.slice(1).map(row).join('') + '</details>';
        }).join('');
        return '<div class="g-stories-list">' + html + '</div>';
    }
    const threadLabel = n => plural(n, 'more report', 'more reports') + ' in this story';
    async function loadThread(details) {
        if (!details.hasAttribute('data-partial')) return;
        details.removeAttribute('data-partial');
        try {
            const d = await json('/api/news?status=all&window=all&sort=latest&metadata=false&limit=100&thread=' + details.dataset.thread);
            const rest = (d.items || []).filter(n => n.id !== Number(details.dataset.lead));
            details.innerHTML = '<summary>' + threadLabel(rest.length) + '</summary>' + rest.map(n => storyHtml(n)).join('');
            $('summary', details).focus();
        } catch (_) {
            details.setAttribute('data-partial', '');
            $('.g-state', details)?.remove();
            details.insertAdjacentHTML('beforeend', '<p class="g-state error">Couldn\'t load the rest of this story. Close and open it to try again.</p>');
        }
        publishList();
    }
    const folded = el => el.parentElement.closest('details:not([open]), [hidden]');
    // The reader's "Next story" follows the list on screen.
    function publishList() {
        window.ngStoryList = $$('.g-story', panel).filter(el => !folded(el)).map(el => ({id: Number(el.dataset.id), url: el.dataset.url, title: $('.g-story-t a', el)?.textContent || ''}));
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

    // A day's heading: Today, Yesterday, the weekday within the week, then the date.
    function dayTitle(d) {
        const dt = new Date(d + 'T00:00:00');
        if (isNaN(dt)) return {name: d, date: ''};
        const t0 = new Date(); t0.setHours(0, 0, 0, 0);
        const diff = Math.round((t0 - dt) / 86400000);
        const date = dt.toLocaleDateString('en', {month: 'short', day: 'numeric', year: dt.getFullYear() === t0.getFullYear() ? undefined : 'numeric'});
        if (diff === 0) return {name: 'Today', date};
        if (diff === 1) return {name: 'Yesterday', date};
        if (diff < 7) return {name: dt.toLocaleDateString('en', {weekday: 'long'}), date};
        return {name: dt.toLocaleDateString('en', {weekday: 'short'}) + ', ' + date, date: ''};
    }

    function dayHtml(day) {
        const {name, date} = dayTitle(day.day);
        const id = 'day-' + day.day;
        const facts = date ? [date] : [];
        if (day.done) facts.push('Done, ' + plural(day.cleared, 'story', 'stories') + ' marked read');
        else if (day.main && day.topics && splitDay()) {
            const small = smallerCount(day);
            facts.push(day.main.total + (day.main.total === 1 ? ' main story' : ' main stories'), small + (small === 1 ? ' smaller report' : ' smaller reports'));
        } else {
            facts.push(readFilter === 'all' ? plural(day.count, 'story', 'stories') + (day.unread ? ', ' + cap(day.unread) + ' unread' : '') : cap(day.count) + ' ' + readFilter);
            facts.push(plural(day.source_count, 'source', 'sources'));
        }
        const markLabel = 'Mark ' + (date ? name + ', ' + date : name) + ' read';
        const mark = day.unread && !day.done
            ? '<button type="button" class="g-link" data-day-read="' + day.day + '" aria-label="' + esc(markLabel) + '"' + (day.marking ? ' disabled' : '') + '>' + icon('check') + (day.marking ? 'Marking…' : 'Mark day read') + '</button>'
            : '';
        const script = day.done ? '' : '<button type="button" class="g-link" data-day-script="' + day.day + '" aria-label="' + esc('Daily summary of ' + (date ? name + ', ' + date : name)) + '">' + icon('sparkles') + 'Daily summary</button>';
        const head = '<div class="g-dayhead"><h3><button type="button" data-day-toggle="' + day.day + '" aria-expanded="' + day.open + '" aria-controls="' + id + '">' +
            '<span class="g-day-name">' + esc(name) + '</span><span class="g-meta">' + (day.done ? icon('check') : '') + esc(facts.join(' · ')) + '</span>' + icon('chevron-down') + '</button></h3>' + script + mark + '</div>';
        const error = day.error ? '<p class="g-state error">' + esc(day.error) + '</p>' : '';
        let inner;
        if (viewMode === 'stories') {
            inner = day.topicsError ? '<p class="g-state error">' + esc(day.topicsError) + ' <button type="button" class="g-link" data-day-sections="' + day.day + '">Try again</button></p>'
                : !day.main ? '<p class="g-state">Loading stories…</p>' : mainStoriesHtml(day) + smallerHtml(day) + (mark ? '<div class="g-topic-foot">' + mark + '</div>' : '');
        } else if (viewMode === 'topics') {
            inner = day.topicsError ? '<p class="g-state error">' + esc(day.topicsError) + ' <button type="button" class="g-link" data-day-sections="' + day.day + '">Try again</button></p>'
                : !day.topics ? '<p class="g-state">Loading sections…</p>'
                : day.topics.map(topic => topicGroupHtml(topic, day)).join('') + (mark ? '<div class="g-topic-foot">' + mark + '</div>' : '');
        } else {
            const more = day.has_more ? '<button type="button" class="g-btn ghost sm" data-day-more="' + day.day + '"' + (day.loading ? ' disabled' : '') + '>' +
                (day.loading ? 'Loading…' : 'More from ' + esc(name)) + '</button>' : '';
            inner = storiesHtml(day.items) + '<div class="g-topic-foot"><span class="g-meta">Showing ' + cap(day.items.length) + ' of ' + cap(day.count) + '</span>' + more + mark + '</div>';
        }
        const body = '<div class="g-daybody" id="' + id + '"' + (day.open ? '' : ' hidden') + '>' +
            '<div class="g-answer" data-day-script-out' + (day.script ? '' : ' hidden') + '>' + scriptHtml(day.script, day.scriptClosed) + '</div>' + inner + error + '</div>';
        return '<section class="g-dayblock' + (day.done ? ' done' : '') + '" data-day="' + day.day + '">' + head + body + '</section>';
    }

    const smallerCount = day => (day.topics || []).reduce((sum, topic) => sum + topic.count, 0);
    // Stories several reports back up, one row each, however many sections they were filed under.
    function mainStoriesHtml(day) {
        const main = day.main;
        if (!main.items.length) return '<p class="g-state empty">No main stories here. The smaller reports are below.</p>';
        const read = day.unread && splitDay() ? '<button type="button" class="g-link" data-main-read="' + day.day + '"' + (day.markingMain ? ' disabled' : '') + '>' + icon('check') + (day.markingMain ? 'Marking…' : 'Mark all main stories read') + '</button>' : '';
        const more = main.has_more ? '<button type="button" class="g-btn ghost sm" data-main-more="' + day.day + '"' + (main.loading ? ' disabled' : '') + '>' + (main.loading ? 'Loading…' : 'More main stories') + '</button>' : '';
        return storiesHtml(main.items) + '<div class="g-topic-foot"><span class="g-meta">Showing ' + Math.min(main.offset, main.total) + ' of ' + main.total + '</span>' + more + read + '</div>';
    }
    function smallerHtml(day) {
        if (!day.topics?.length) return '';
        const read = day.unread ? '<button type="button" class="g-link" data-smaller-read="' + day.day + '"' + (day.markingSmaller ? ' disabled' : '') + '>' + icon('check') + (day.markingSmaller ? 'Marking…' : 'Mark all smaller reports read') + '</button>' : '';
        return '<div class="g-smaller"><h4 class="g-topic-t">Smaller reports</h4><p class="g-meta">Carried by one outlet, with no follow-up so far. Open a section to read them.</p>' + read + '</div>' +
            day.topics.map(topic => topicGroupHtml(topic, day)).join('');
    }

    function scriptHtml(s, closed) {
        if (!s) return '';
        const text = (s.text || '').split(/\n{2,}/).map(p => '<p>' + esc(p) + '</p>').join('');
        const note = s.state === 'writing' ? 'Writing the summary, ' + (s.covered || 0) + ' of ' + s.total + ' stories covered. A busy day takes a few minutes.'
            : s.state === 'failed' ? (s.error || 'Couldn\'t reach the server. Press Daily summary to try again.')
            : 'AI summary of ' + (s.total - s.missed.length) + ' of ' + s.total + ' stories. Check the stories before relying on it.' +
                (s.missed.length ? ' Left out: ' + s.missed.join('; ') + '.' : '');
        const listen = s.state === 'done' && window.readerSpeech?.available
            ? '<button type="button" class="g-btn sm" data-day-listen="' + s.day + '">' + icon('headphones') + '<span data-label>' + scriptAudioLabel(s) + '</span></button>' : '';
        const noteHtml = '<p class="' + (s.state === 'failed' ? 'g-state error' : 'g-ai') + '">' + esc(note) + '</p>';
        if (!s.text) return noteHtml;
        // Progress and errors stay in view when the summary is collapsed.
        const done = s.state === 'done';
        return listen + '<details class="g-disclose" data-day-script-text' + (closed ? '' : ' open') + '><summary>Summary' + icon('chevron-down') + '</summary>' +
            '<div class="g-prose">' + text + '</div>' + (done ? noteHtml : '') + '</details>' + (done ? '' : noteHtml);
    }

    // The script object is the audio's target, so playback survives the day being drawn again.
    function scriptAudioState(s) {
        const audio = window.readerSpeech.getState();
        return audio.target === s ? audio.state : 'idle';
    }
    function scriptAudioLabel(s) {
        return {loading: 'Preparing audio…', playing: 'Pause', paused: 'Resume', ready: 'Play', error: 'Couldn\'t play. Try again'}[scriptAudioState(s)] || 'Listen';
    }
    window.readerSpeech?.subscribe(() => $$('[data-day-listen]', panel).forEach(button => {
        const day = DAYS.find(d => d.day === button.dataset.dayListen);
        if (day?.script) $('[data-label]', button).textContent = scriptAudioLabel(day.script);
    }));

    function listenToScript(key) {
        const script = DAYS.find(d => d.day === key)?.script;
        const state = script && scriptAudioState(script);
        if (!script || state === 'loading') return;
        // Without `background` the player pauses or resumes the track it already has.
        if (state === 'playing' || state === 'paused') { window.readerSpeech.toggle(script, []); return; }
        const paragraphs = script.text.split(/\n{2,}/).map((text, i) => ({storyId: i, text}));
        window.readerSpeech.toggle(script, paragraphs, {background: true, batchSize: 6, ramp: [2, 4], autoPlay: true});
    }

    function daysHtml() {
        return DAYS.map(dayHtml).join('');
    }

    // Redraws one day in place, so the rest of the list keeps its scroll and focus.
    function renderDay(day) {
        const el = $('[data-day="' + day.day + '"]', panel);
        if (!el) return renderList();
        el.outerHTML = dayHtml(day);
        publishList();
    }

    // One section inside a day. Latest splits it by language when both appear.
    function topicGroupHtml(topic, day) {
        let stories = '';
        const languages = new Map();
        topic.items.forEach(n => {
            if (!languages.has(n.language)) languages.set(n.language, []);
            languages.get(n.language).push(n);
        });
        if (newsSort === 'top' || languages.size < 2) stories = storiesHtml(topic.items);
        else languages.forEach((items, language) => {
            stories += '<p class="g-day">' + (language === 'nepali' ? 'Nepali' : 'English') + '</p>' + storiesHtml(items);
        });
        const attrs = ' data-section-day="' + day.day + '" data-section-key="' + esc(topic.key) + '"';
        const note = topic.key === 'uncategorized' ? '<p class="g-meta">These headlines do not have a clear subject yet.</p>' : '';
        const error = topic.error ? '<p class="g-state error">' + esc(topic.error) + '</p>' : '';
        const more = topic.has_more ? '<button type="button" class="g-btn ghost sm g-topic-more" data-section-more' + attrs +
            (topic.loading ? ' disabled' : '') + '>' + (topic.loading ? 'Loading…' : 'More in ' + esc(topic.label)) + '</button>' : '';
        const read = topic.unread !== 0 ? '<button type="button" class="g-link" data-section-read' + attrs + (topic.marking ? ' disabled' : '') + '>' +
            (topic.marking ? 'Marking…' : 'Mark these read') + '</button>' : '';
        return '<details class="g-topic" id="section-' + day.day + '-' + esc(topic.key) + '"' + attrs + (topic.open ? ' open' : '') + '>' +
            '<summary><h4 class="g-topic-t">' + esc(topic.label) + '</h4><span class="g-meta">' + plural(topic.count, 'story', 'stories') + ' · ' + plural(topic.source_count, 'source', 'sources') + '</span>' + icon('chevron-down') + '</summary>' +
            note + stories + '<div class="g-topic-foot"><span class="g-meta">Showing ' + cap(topic.items.length) + ' of ' + cap(topic.count) + '</span>' + more + read + '</div>' + error + '</details>';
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
        const total = COUNTS[readFilter] || 0;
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
        if (!DAYS.length) {
            const empty = searchQ ? 'No news matching “' + esc(searchQ) + '”.' : readFilter === 'all' ? 'No stories for these filters.' : 'No ' + readFilter + ' stories. You\'re all caught up.';
            panel.innerHTML = listHead() + '<p class="g-state empty">' + empty + '</p>';
            return;
        }
        let html = listHead() + daysHtml();
        // Done reads only what's on screen; stories behind "More in …" or a closed day or section stay unread.
        if (viewMode !== 'timeline' && readFilter === 'unread' && DAYS.some(d => !d.done && d.unread)) {
            html += '<div class="g-done"><button type="button" class="g-btn sm" data-done>' + icon('check') + 'Done, mark shown stories read</button></div>';
        }
        panel.innerHTML = html;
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

    const findTopic = el => {
        const day = DAYS.find(d => d.day === el.dataset.sectionDay);
        return [day, day && (day.topics || []).find(t => t.key === el.dataset.sectionKey)];
    };

    // One day's sections: every story, or only the smaller reports when main stories are apart.
    function sectionParams(day, topic) {
        const p = newsParams();
        p.set('day', day.day);
        if (topic) p.set('section', topic.key);
        if (splitDay()) p.set('coverage', 'rest');
        return p;
    }
    async function fetchMain(day, offset) {
        const p = newsParams();
        p.set('day', day.day); p.set('limit', '20'); p.set('offset', String(offset));
        if (splitDay()) p.set('coverage', 'main');
        const d = await json('/api/news/threads?' + p);
        return {...d, items: d.items || [], total: d.total || 0, offset: offset + 20, loading: false};
    }
    async function loadMore(day) {
        const version = requestVersion, before = day.main;
        if (!before || before.loading) return;
        before.loading = true; day.error = '';
        renderDay(day);
        let next = null;
        try { next = await fetchMain(day, before.offset); } catch (_) { day.error = 'Couldn\'t load more stories. Try again.'; }
        if (version !== requestVersion) return;
        before.loading = false;
        const ids = new Set(before.items.map(n => n.id));
        const added = next ? next.items.filter(n => !ids.has(n.id)) : [];
        if (next) day.main = {...next, items: [...before.items, ...added]};
        renderDay(day);
        // Focus the first new story, not the button below them, so the page doesn't jump to the end.
        (added.length && $('#day-' + day.day + ' [data-open-story="' + added[0].id + '"]', panel) || $('[data-main-more="' + day.day + '"]', panel))?.focus({preventScroll: true});
    }

    async function loadDayTopics(day) {
        if (viewMode === 'timeline' || day.topics || day.topicsLoading) return;
        const version = requestVersion;
        day.topicsLoading = true; day.topicsError = '';
        try {
            const [main, d] = await Promise.all([
                viewMode === 'stories' ? fetchMain(day, 0) : null,
                viewMode === 'topics' || splitDay() ? json('/api/news/topics?' + sectionParams(day) + '&metadata=false') : {},
            ]);
            if (version !== requestVersion) return;
            day.main = main;
            day.topics = (d.topics || []).map((topic, i) => ({...topic, open: viewMode === 'topics' && i < 3, offset: topic.items.length, loading: false, marking: false, error: ''}));
        } catch (_) {
            if (version !== requestVersion) return;
            day.topicsError = 'Couldn\'t load this day\'s stories.';
        } finally {
            if (version === requestVersion) { day.topicsLoading = false; renderDay(day); }
        }
    }

    async function loadSection(el) {
        const [day, topic] = findTopic(el);
        if (!topic || topic.loading || !topic.has_more) return;
        const version = requestVersion;
        topic.loading = true; topic.error = ''; topic.open = true;
        renderDay(day);
        const p = sectionParams(day, topic);
        p.set('limit', '20'); p.set('offset', String(topic.offset)); p.set('metadata', 'false');
        let firstNew = null;
        try {
            const res = await fetch('/api/news?' + p);
            if (!res.ok) throw new Error('Couldn\'t load more in this section. Try again.');
            const d = await res.json();
            if (version !== requestVersion) return;
            const ids = new Set(topic.items.map(n => n.id));
            const added = (d.items || []).filter(n => !ids.has(n.id));
            firstNew = added.length ? added[0].id : null;
            topic.items.push(...added);
            topic.offset += (d.items || []).length;
            topic.has_more = !!d.has_more;
        } catch (error) {
            if (version !== requestVersion) return;
            topic.error = error.message;
        } finally {
            if (version === requestVersion) {
                topic.loading = false; renderDay(day);
                // Focus the first new story, not the More button below them, so the page doesn't jump to the end.
                const section = document.getElementById('section-' + day.day + '-' + topic.key);
                const next = section && ($('[data-open-story="' + firstNew + '"]', section) || $('[data-section-more]', section) || $('[data-section-read]', section));
                if (next) next.focus({preventScroll: true});
            }
        }
    }

    function shownUnreadIds() {
        return $$('.g-story', panel).filter(el => !$('.g-unread', el).hidden && !folded(el))
            .map(el => Number(el.dataset.id)).filter(Boolean);
    }

    async function markTopicRead(ids, btn) {
        btn.disabled = true; btn.textContent = 'Marking…';
        try {
            for (let i = 0; i < ids.length; i += 500) {
                const res = await fetch('/api/news/read-topic', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({ids: ids.slice(i, i + 500), thread: true})});
                if (!res.ok) throw new Error();
            }
            await fetchPage(true);
            loadOverview();
        } catch (_) { btn.disabled = false; btn.textContent = 'Try marking read again'; }
    }

    // Clears one section of one day; when that was the day's last unread, the day is done.
    async function markSectionRead(el) {
        const [day, topic] = findTopic(el);
        if (!topic || topic.marking) return;
        topic.marking = true; topic.error = '';
        renderDay(day);
        const p = sectionParams(day, topic);
        try {
            const res = await fetch('/api/news/read-day?' + p, {method: 'POST'});
            if (!res.ok) throw new Error();
            const n = (await res.json()).updated || 0;
            day.cleared = (day.cleared || 0) + n;
            day.unread = Math.max(0, day.unread - n);
            COUNTS.unread = Math.max(0, (COUNTS.unread || 0) - n);
            if (readFilter === 'all') { topic.unread = 0; topic.items.forEach(item => { item.is_read = true; }); }
            else { day.count = Math.max(0, day.count - n); day.topics = day.topics.filter(t => t !== topic); }
            if (!day.unread) { day.done = true; day.open = false; }
            invalidateNewsCache();
            loadOverview();
        } catch (_) {
            topic.error = 'Couldn\'t mark these read. Try again.';
        } finally {
            topic.marking = false;
            renderDay(day);
            const next = $('#day-' + day.day + ' [data-section-read]', panel) || $('[data-day-toggle="' + day.day + '"]', panel);
            if (next) next.focus();
        }
    }

    // All of a day's main stories, or all of its smaller reports, including those not shown yet.
    async function markCoverageRead(key, main) {
        const day = DAYS.find(d => d.day === key), marking = main ? 'markingMain' : 'markingSmaller';
        if (!day || day[marking]) return;
        day[marking] = true; day.error = '';
        renderDay(day);
        const p = sectionParams(day);
        if (main) p.set('coverage', 'main');
        try {
            const res = await fetch('/api/news/read-day?' + p, {method: 'POST'});
            if (!res.ok) throw new Error();
            const n = (await res.json()).updated || 0;
            day.cleared = (day.cleared || 0) + n;
            day.unread = Math.max(0, day.unread - n);
            day.count = readFilter === 'all' ? day.count : Math.max(0, day.count - n);
            COUNTS.unread = Math.max(0, (COUNTS.unread || 0) - n);
            if (readFilter === 'all') (main ? [day.main] : day.topics).forEach(group => { group.unread = 0; group.items.forEach(item => { item.is_read = true; }); });
            else if (main) day.main = {items: [], total: 0, offset: 0, has_more: false};
            else day.topics = [];
            if (!day.unread) { day.done = true; day.open = false; }
            invalidateNewsCache();
        } catch (_) { day.error = 'Couldn\'t mark these read. Try again.'; }
        day[marking] = false;
        renderDay(day);
        ($('[data-' + (main ? 'main' : 'smaller') + '-read="' + key + '"]', panel) || $('[data-day-toggle="' + key + '"]', panel))?.focus();
    }

    async function loadDay(key) {
        const day = DAYS.find(d => d.day === key);
        if (!day || day.loading || !day.has_more) return;
        const version = requestVersion;
        day.loading = true; day.error = '';
        renderDay(day);
        const p = newsParams();
        p.set('day', key); p.set('limit', '20'); p.set('offset', String(day.offset)); p.set('metadata', 'false');
        try {
            const res = await fetch('/api/news?' + p);
            if (!res.ok) throw new Error('Couldn\'t load more from this day. Try again.');
            const d = await res.json();
            if (version !== requestVersion) return;
            const ids = new Set(day.items.map(n => n.id));
            day.items.push(...(d.items || []).filter(n => !ids.has(n.id)));
            day.offset += (d.items || []).length;
            day.has_more = !!d.has_more;
            ALL = DAYS.flatMap(x => x.items);
        } catch (error) {
            if (version !== requestVersion) return;
            day.error = error.message;
        } finally {
            if (version === requestVersion) { day.loading = false; renderDay(day); }
        }
    }

    // Writes the day's listed stories as one bulletin, showing each part as it arrives.
    async function writeDayScript(key) {
        const day = DAYS.find(d => d.day === key);
        if (!day || (day.script && day.script.state === 'writing')) return;
        day.script = {state: 'writing', total: day.count};
        day.scriptClosed = false;
        day.open = true;
        renderDay(day);
        loadDayTopics(day);
        $('[data-day-script="' + key + '"]', panel)?.focus();
        const p = newsParams();
        p.set('day', key);
        let request = ['/api/news/day-script?' + p, {method: 'POST'}];
        do {
            try {
                const res = await fetch(...request);
                const d = await res.json();
                day.script = res.ok && d.day === key ? d : {...day.script, state: 'failed', error: d.error || 'Another day\'s summary replaced this one. Press Daily summary to write it again.'};
            } catch (_) { day.script = {...day.script, state: 'failed'}; }
            const out = $('[data-day="' + key + '"] [data-day-script-out]', panel);
            if (!DAYS.includes(day)) return;
            if (out) out.innerHTML = scriptHtml(day.script, day.scriptClosed);
            request = ['/api/news/day-script'];
            if (day.script.state === 'writing') await new Promise(resolve => setTimeout(resolve, 3000));
        } while (day.script.state === 'writing' && DAYS.includes(day));
    }

    // Marks the day read, keeps it on screen as done and moves on to the next day.
    async function markDayRead(key) {
        const day = DAYS.find(d => d.day === key);
        if (!day || day.marking) return;
        day.marking = true; day.error = '';
        renderDay(day);
        const p = newsParams();
        p.set('day', key);
        try {
            const res = await fetch('/api/news/read-day?' + p, {method: 'POST'});
            if (!res.ok) throw new Error();
            const d = await res.json();
            day.cleared = (day.cleared || 0) + (d.updated || 0);
            day.done = true;
            day.unread = 0; day.open = false;
            COUNTS.unread = Math.max(0, (COUNTS.unread || 0) - (d.updated || 0));
            day.items.forEach(n => { n.is_read = true; });
            invalidateNewsCache();
            loadOverview();
        } catch (_) {
            day.error = 'Couldn\'t mark this day read. Try again.';
            day.open = true;
        } finally {
            day.marking = false;
            renderDay(day);
            const next = DAYS.slice(DAYS.indexOf(day) + 1).find(d => !d.done && d.unread);
            const target = day.error ? $('[data-day-read="' + key + '"]', panel)
                : next ? $('[data-day-read="' + next.day + '"]', panel) : $('[data-day-toggle="' + key + '"]', panel);
            if (target) target.focus();
        }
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
        if (reset) { ALL = []; DAYS = []; }
        syncFilters();
        const p = newsParams();
        panel.setAttribute('aria-busy', 'true');
        const cacheKey = JSON.stringify([viewMode, desk, active, readFilter, newsSort, newsWindow, searchQ, newSince]);
        try {
            const cached = useCache && reset && pageCache.get(cacheKey);
            let d;
            if (cached && Date.now() - cached.at < 15000) d = structuredClone(cached.data);
            else {
                const res = await fetch('/api/news/days?' + p, {signal: pageController.signal});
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
                if (desk === 'all' && active === 'all' && !searchQ && newsWindow === '30d') setCount('new', COUNTS.new);
            }
            if (!newSince && d.since) newSince = d.since;
            if (firstLoad && readFilter === 'unread' && (COUNTS.unread || 0) === 0 && d.counts) {
                firstLoad = false;
                readFilter = 'all';
                return fetchPage(true);
            }
            firstLoad = false;
            DAYS = (d.days || []).map((day, i) => ({...day, open: i === 0, offset: day.items.length, loading: false, marking: false, error: '',
                main: null, topics: null, topicsLoading: false, topicsError: '', cleared: 0, done: false}));
            ALL = DAYS.flatMap(day => day.items);
            renderList();
            if (DAYS[0]) loadDayTopics(DAYS[0]);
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

    // The server reads the story up to this report; show the same here.
    function readStory(story) {
        if (!story || story.classList.contains('read')) return;
        const thread = story.closest('.g-thread') || (story.nextElementSibling?.matches('.g-thread') && story.nextElementSibling);
        [story, ...(thread ? $$('.g-story', thread).filter(el => el.dataset.at <= story.dataset.at) : [])].forEach(el => {
            el.classList.add('read');
            $('.g-unread', el).hidden = true;
            const button = $('[data-mark-read]', el); if (button) button.hidden = true;
        });
        const item = ALL.find(n => n.url === story.dataset.url); if (item) item.is_read = true;
        invalidateNewsCache();
        fetch('/api/news/read', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({url: story.dataset.url})}).finally(invalidateNewsCache).catch(() => {});
    }

    panel.addEventListener('click', async event => {
        const t = event.target;
        const markRead = t.closest('[data-mark-read]');
        if (markRead) { const menu = markRead.closest('details'); menu.open = false; $('summary', menu).focus(); readStory(markRead.closest('.g-story')); return; }
        const open = t.closest('[data-open-story]');
        if (open) {
            event.preventDefault();
            readStory(open.closest('.g-story'));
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
        const sectionRead = t.closest('[data-section-read]');
        if (sectionRead) { markSectionRead(sectionRead); return; }
        const more = t.closest('[data-section-more]');
        if (more) { loadSection(more); return; }
        const sectionsRetry = t.closest('[data-day-sections]');
        if (sectionsRetry) { const day = DAYS.find(d => d.day === sectionsRetry.dataset.daySections); if (day) { day.topicsError = ''; renderDay(day); loadDayTopics(day); } return; }
        if (t.closest('#mark-all-read')) { markAllRead(t.closest('#mark-all-read')); return; }
        if (t.closest('[data-read-older]')) { const box = $('[data-read-older-confirm]', panel); box.hidden = false; $('[data-read-older-yes]', box).focus(); return; }
        if (t.closest('[data-read-older-no]')) { $('[data-read-older-confirm]', panel).hidden = true; $('[data-read-older]', panel).focus(); return; }
        if (t.closest('[data-read-older-yes]')) { readOlder(t.closest('[data-read-older-yes]')); return; }
        const dayToggle = t.closest('[data-day-toggle]');
        if (dayToggle) {
            const day = DAYS.find(d => d.day === dayToggle.dataset.dayToggle);
            if (!day) return;
            day.open = !day.open;
            dayToggle.setAttribute('aria-expanded', String(day.open));
            document.getElementById('day-' + day.day).hidden = !day.open;
            if (day.open) loadDayTopics(day);
            return;
        }
        const dayRead = t.closest('[data-day-read]');
        if (dayRead) { markDayRead(dayRead.dataset.dayRead); return; }
        const dayScript = t.closest('[data-day-script]');
        if (dayScript) { writeDayScript(dayScript.dataset.dayScript); return; }
        const scriptText = t.closest('[data-day-script-text] > summary')?.parentElement;
        if (scriptText) {
            // The click comes before the toggle. Remembered because the day is drawn again as parts arrive.
            const day = DAYS.find(d => d.day === scriptText.closest('[data-day]').dataset.day);
            if (day) day.scriptClosed = scriptText.open;
            return;
        }
        const dayListen = t.closest('[data-day-listen]');
        if (dayListen) { listenToScript(dayListen.dataset.dayListen); return; }
        const mainMore = t.closest('[data-main-more]');
        if (mainMore) { loadMore(DAYS.find(d => d.day === mainMore.dataset.mainMore)); return; }
        const smallerRead = t.closest('[data-smaller-read]');
        if (smallerRead) { markCoverageRead(smallerRead.dataset.smallerRead, false); return; }
        const mainRead = t.closest('[data-main-read]');
        if (mainRead) { markCoverageRead(mainRead.dataset.mainRead, true); return; }
        const dayMore = t.closest('[data-day-more]');
        if (dayMore) { loadDay(dayMore.dataset.dayMore); return; }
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
    panel.addEventListener('toggle', event => {
        const el = event.target;
        if (!el.matches || !el.matches('.g-topic, .g-thread')) return;
        if (el.matches('.g-topic')) { const [, topic] = findTopic(el); if (topic) topic.open = el.open; }
        else if (el.open) loadThread(el);
        publishList();
    }, true);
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
    // unread backlog, main stories first, when there is one, and on Top when there isn't.
    loadOverview().then(counts => {
        fetch('/api/news/seen', {method: 'POST'}).catch(() => {});
        if (urlTab || tabVersion !== openingVersion) return;
        if (counts && counts.unread > 0) { readFilter = 'unread'; newsSort = 'top'; viewMode = 'stories'; firstLoad = false; selectTab('all'); }
        else selectTab('top');
    });
    const articleId = Number(params.get('article'));
    if (articleId > 0) window.openNewsReader(articleId, '');
})();
