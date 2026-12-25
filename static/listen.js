// Listening: one queue of unread stories, started from Today, News or the mini-player.
// The mini-player in the shell shows "story n of m" and, after a page load, offers to
// resume where you stopped. Audio itself comes from window.readerSpeech (app.js).
(() => {
    const KEY = 'ngListenQueue';
    const BATCH = 20, PER_SECTION = 20, MAX_STORIES = 300, EARLIER = 3;
    // Play once the first story is ready; prepare the rest in growing batches meanwhile.
    const RAMP = [1, 3, 6, 12];
    const SCOPE_KEY = 'ngListenScope', DAY = 86400000;
    // A voice reads about 14 characters a second at normal speed; good enough for "about n min".
    const CHARS_PER_SECOND = 14;
    const owner = {};
    const listeners = new Set();
    let queue = null; // {texts, stories:[{id,title,section,chars}], base}
    let status = {state: 'idle', message: ''};
    let controller = null, version = 0, subscribed = false, closing = false, timer = null;
    let lastProgress = null, markedUpTo = 0;

    const storyLanguage = text => {
        const ne = (String(text).match(/\p{Script=Devanagari}/gu) || []).length;
        const en = (String(text).match(/[A-Za-z]/g) || []).length;
        return ne > 0 && ne >= en ? 'ne' : 'en';
    };
    function settings() {
        try { return JSON.parse(localStorage.getItem('mdOfflineTts') || '{}') || {}; } catch (_) { return {}; }
    }
    const speed = () => [0.75, 1, 1.25, 1.5].includes(settings().speed) ? settings().speed : 1;
    // "recent": unread since the last listen (or the last 24 hours); "backlog": the last 30 days.
    function scope() {
        try { return localStorage.getItem(SCOPE_KEY) === 'backlog' ? 'backlog' : 'recent'; } catch (_) { return 'recent'; }
    }
    function setScope(value) {
        try { localStorage.setItem(SCOPE_KEY, value === 'backlog' ? 'backlog' : 'recent'); } catch (_) {}
        if (['idle', 'done', 'error'].includes(status.state)) emit(status.state === 'done' ? 'idle' : status.state, status.state === 'done' ? '' : status.message);
    }
    // Where "recent" starts. Recording the start of this listen sets the next one's.
    function recentStart(last, now = Date.now()) {
        const at = Date.parse(last || '');
        return new Date(Number.isFinite(at) && at > now - 30 * DAY && at < now ? at : now - DAY).toISOString();
    }
    async function listenWindow(fetchImpl, signal) {
        let last = null;
        try { last = (await (await fetchImpl('/api/news/last-listen', {signal})).json()).last_listen; } catch (error) { if (error.name === 'AbortError') throw error; }
        fetchImpl('/api/news/last-listen', {method: 'POST'}).catch(() => {});
        return recentStart(last);
    }

    const itemLanguage = item => storyLanguage((item.title || '') + ' ' + (item.excerpt || ''));

    // Main stories first, one item per story: its newest report, then the headlines before it.
    function storyItems(reports, language) {
        const threads = new Map();
        for (const report of reports) {
            const key = report.thread_id ?? report.id;
            threads.set(key, [...(threads.get(key) || []), report]);
        }
        return [...threads.values()].flatMap(thread => {
            const lead = thread.find(report => language === 'both' || itemLanguage(report) === language);
            if (!lead) return [];
            const lang = itemLanguage(lead);
            const earlier = thread.filter(report => report !== lead && itemLanguage(report) === lang).slice(0, EARLIER).map(report => report.title);
            return [{...lead, earlier: earlier.length ? (lang === 'ne' ? 'यसअघि: ' : 'Earlier: ') + earlier.join('. ') : ''}];
        });
    }

    // Unread stories: main stories, then single reports by section. Top-ranked first, Nepali before English.
    async function collect(fetchImpl, signal, language = settings().language || 'both', intro = [], from = '') {
        const params = new URLSearchParams({status: 'unread', sort: 'top', window: '30d', metadata: 'false'});
        if (from) params.set('from', from);
        const load = async (path, extra) => {
            const response = await fetchImpl(path + '?' + new URLSearchParams([...params, ...Object.entries(extra)]), {signal});
            if (!response.ok) throw new Error(path);
            return response.json();
        };
        const [main, rest] = await Promise.all([
            load('/api/news/threads', {coverage: 'main', limit: '100', offset: '0'}),
            load('/api/news/topics', {coverage: 'rest'}),
        ]);
        const mainStories = storyItems(main.items || [], language), sections = rest.topics || [];
        const grouped = [{section: {key: 'main', label: 'Main stories'}, stories: mainStories}], seen = new Set();
        let count = mainStories.length;
        for (const section of sections) {
            if (count >= MAX_STORIES) break;
            const reply = await load('/api/news', {coverage: 'rest', section: section.key, limit: String(PER_SECTION), offset: '0'});
            const stories = [];
            for (const item of reply.items || []) {
                if (seen.has(item.id) || count >= MAX_STORIES) continue;
                seen.add(item.id); stories.push(item); count++;
            }
            grouped.push({section, stories});
        }
        const texts = [], stories = [];
        for (const entry of intro) {
            texts.push({storyId: entry.id, text: entry.text, language: storyLanguage(entry.text)});
            stories.push({id: entry.id, title: entry.title, section: '', chars: entry.text.length});
        }
        for (const lang of ['ne', 'en'].filter(l => language === 'both' || language === l)) {
            for (const {section, stories: items} of grouped) {
                let announced = false;
                for (const item of items) {
                    if (itemLanguage(item) !== lang) continue;
                    const label = section.label || section.key;
                    if (!announced) { texts.push({text: label, language: lang, kind: 'section'}); announced = true; }
                    const text = [item.source_name || item.source_key || '', item.title || '', item.excerpt || '', item.earlier || ''].filter(Boolean).join('. ');
                    texts.push({storyId: item.id, text, language: lang});
                    stories.push({id: item.id, title: item.title || '', section: label, chars: text.length});
                }
            }
        }
        return {texts, stories};
    }

    // Batches of twenty, as the player prepares them, each with its running time.
    function batches(stories, rate = speed()) {
        const out = [];
        for (let i = 0; i < stories.length; i += BATCH) {
            const slice = stories.slice(i, i + BATCH);
            const seconds = slice.reduce((sum, s) => sum + s.chars, 0) / CHARS_PER_SECOND / rate;
            out.push({start: i + 1, end: i + slice.length, minutes: Math.max(1, Math.round(seconds / 60)),
                sections: [...new Set(slice.map(s => s.section).filter(Boolean))]});
        }
        return out;
    }
    const minutesLabel = n => 'about ' + n + ' min';

    // ── Saved position ───────────────────────────────────────────────────────
    function save(position) {
        if (!queue) return;
        try {
            localStorage.setItem(KEY, JSON.stringify({texts: queue.texts, stories: queue.stories, position, savedAt: Date.now()}));
        } catch (_) { /* storage full or blocked: resume is skipped */ }
    }
    function saved() {
        try {
            const data = JSON.parse(localStorage.getItem(KEY) || 'null');
            if (!data || !Array.isArray(data.texts) || !Array.isArray(data.stories)) return null;
            if (Date.now() - data.savedAt > 3 * 86400000 || !(data.position >= 1 && data.position <= data.stories.length)) return null;
            return data;
        } catch (_) { return null; }
    }
    function forget() { try { localStorage.removeItem(KEY); } catch (_) {} }

    // The texts from story `position` onward, with that story's section heading.
    function from(texts, position) {
        let seen = 0, heading = -1;
        for (let i = 0; i < texts.length; i++) {
            if (texts[i].kind === 'section') { heading = i; continue; }
            if (texts[i].storyId == null) continue;
            if (++seen === position) return heading >= 0 ? [texts[heading], ...texts.slice(i)] : texts.slice(i);
        }
        return [];
    }

    function markRead(upTo) {
        if (!queue) return;
        const ids = queue.stories.slice(markedUpTo, upTo).map(s => s.id).filter(id => Number.isInteger(id));
        markedUpTo = Math.max(markedUpTo, upTo);
        if (!ids.length) return;
        fetch('/api/news/read-topic', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({ids, thread: true})})
            .then(() => document.dispatchEvent(new Event('news-state-changed'))).catch(() => {});
    }

    // ── State shared with the buttons, the mini-player and the News queue ────
    function current() {
        const progress = lastProgress;
        const position = queue && progress ? queue.base + progress.story : 0;
        return {
            ...status,
            position,
            total: queue ? queue.stories.length : 0,
            story: queue && position ? queue.stories[position - 1] : null,
            batches: queue ? batches(queue.stories) : [],
            resume: status.state === 'idle' ? saved() : null,
            scope: scope(),
        };
    }
    function emit(state, message = '') {
        status = {state, message};
        const snapshot = current();
        listeners.forEach(fn => { try { fn(snapshot); } catch (_) {} });
        if (typeof document !== 'undefined') render(snapshot);
    }

    function tick() {
        const speech = window.readerSpeech;
        if (!queue || speech?.getState().target !== owner) return;
        const progress = speech.progress();
        if (!progress) return;
        const changed = !lastProgress || lastProgress.story !== progress.story || lastProgress.message !== progress.message;
        lastProgress = progress;
        const position = queue.base + progress.story;
        if (changed) {
            save(position);
            markRead(position - 1);
            emit(status.state, status.message);
        }
    }

    function listen(speech) {
        if (subscribed) return;
        subscribed = true;
        speech.subscribe(snapshot => {
            if (snapshot.target !== owner) { if (typeof document !== 'undefined') render(current(), snapshot); return; }
            const finished = snapshot.state === 'idle' && !closing && queue && lastProgress
                && lastProgress.batch === lastProgress.batches - 1 && lastProgress.story === lastProgress.total;
            if (finished) {
                markRead(queue.stories.length);
                forget(); queue = null; lastProgress = null;
                emit('done', "You're all caught up");
                return;
            }
            clearInterval(timer);
            if (['playing', 'paused', 'ready'].includes(snapshot.state)) timer = setInterval(tick, 1000);
            emit(snapshot.state, snapshot.message);
            tick();
        });
    }

    async function play(texts, base) {
        const speech = window.readerSpeech;
        lastProgress = null;
        markedUpTo = base;
        queue.base = base;
        save(base + 1);
        await speech.toggle(owner, texts, {background: true, batchSize: BATCH, ramp: RAMP, autoPlay: true});
    }

    function stopBuilding() {
        version++;
        if (controller) controller.abort();
        controller = null;
    }

    async function start(options = {}) {
        const speech = window.readerSpeech;
        if (!speech?.available) { emit('error', 'Audio is off or not supported in this browser. Turn it on in Settings.'); return; }
        speech.prepare?.();
        listen(speech);
        const active = speech.getState().target === owner && ['playing', 'paused', 'ready', 'loading'].includes(speech.getState().state);
        if (active) { await toggle(); return; }
        if (status.state === 'collecting') return;
        stopBuilding();
        const mine = version;
        controller = new AbortController();
        emit('collecting', 'Finding unread stories…');
        try {
            const recent = (options.scope || scope()) === 'recent';
            const from = recent ? await listenWindow(fetch, controller.signal) : '';
            if (mine !== version) return;
            const collected = await collect(fetch, controller.signal, settings().language || 'both', options.intro || [], from);
            if (mine !== version) return;
            const stories = collected.stories.filter(s => typeof s.id === 'number').length;
            if (!stories && !(options.intro || []).length) {
                forget(); queue = null;
                emit('done', recent ? 'No new unread stories since you last listened.' : "You're all caught up");
                return;
            }
            queue = {...collected, base: 0};
            await play(collected.texts, 0);
        } catch (error) {
            if (mine !== version || error.name === 'AbortError') return;
            emit('error', "Couldn't load the news to read. Check your connection and try again.");
        } finally {
            if (mine === version) controller = null;
        }
    }

    async function resume() {
        const data = saved(), speech = window.readerSpeech;
        if (!data || !speech?.available) return;
        speech.prepare?.();
        listen(speech);
        queue = {texts: data.texts, stories: data.stories, base: data.position - 1};
        await play(from(data.texts, data.position), data.position - 1);
    }

    async function toggle() {
        const speech = window.readerSpeech;
        if (!speech) return;
        const state = speech.getState();
        if (state.target && state.target !== owner && state.state !== 'idle') { await speech.toggle(state.target, []); return; }
        if (state.target === owner && state.state === 'loading') return;
        if (state.target === owner && ['playing', 'paused', 'ready'].includes(state.state) && queue) { await speech.toggle(owner, queue.texts); return; }
        if (saved()) { await resume(); return; }
        await start();
    }

    function close() {
        const other = window.readerSpeech?.getState();
        if (other?.target && other.target !== owner && other.state !== 'idle') { window.readerSpeech.stop(); return; }
        closing = true;
        stopBuilding();
        clearInterval(timer);
        window.readerSpeech?.stop();
        forget(); queue = null; lastProgress = null;
        closing = false;
        emit('idle');
    }

    // ── Mini-player and Listen buttons ───────────────────────────────────────
    const esc = s => String(s || '').replace(/[&<>"]/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]));
    function setIcon(button, name, label) {
        const use = button.querySelector('use');
        if (use) use.setAttribute('href', use.getAttribute('href').replace(/#.*$/, '#' + name));
        button.setAttribute('aria-label', label);
    }
    function render(snapshot, other) {
        const root = document.querySelector('[data-g-player]');
        const labels = {collecting: 'Finding stories…', loading: 'Preparing audio…', playing: 'Pause', paused: 'Play', ready: 'Play'};
        document.querySelectorAll('[data-listen-start]').forEach(button => {
            const label = button.querySelector('[data-listen-label]') || button;
            label.textContent = labels[snapshot.state] || (snapshot.state === 'done' ? 'All caught up' : snapshot.state === 'error' ? snapshot.message : button.dataset.idleLabel || 'Listen');
            button.setAttribute('aria-pressed', String(snapshot.state === 'playing'));
        });
        if (!root) return;
        const title = root.querySelector('[data-g-player-title]');
        const toggleButton = root.querySelector('[data-g-player-toggle]');
        const next = root.querySelector('[data-g-player-next]');
        const speech = window.readerSpeech?.getState();
        const article = other || speech;
        if (article && article.target && article.target !== owner && article.state !== 'idle') {
            const s = article;
            root.hidden = false; next.hidden = true; toggleButton.disabled = s.state === 'loading';
            title.innerHTML = '<b>News audio</b><span>' + esc(s.message || {playing: 'Playing', paused: 'Paused', loading: 'Preparing audio…', ready: 'Ready. Press play.'}[s.state] || '') + '</span>';
            setIcon(toggleButton, s.state === 'playing' ? 'pause' : 'play', s.state === 'playing' ? 'Pause' : 'Play');
            return;
        }
        const s = snapshot;
        if (s.state === 'idle' && s.resume) {
            const story = s.resume.stories[s.resume.position - 1];
            root.hidden = false; next.hidden = true;
            title.innerHTML = '<b>Resume, story ' + s.resume.position + ' of ' + s.resume.stories.length + '</b><span>' + esc(story?.title) + '</span>';
            setIcon(toggleButton, 'play', 'Resume listening');
            toggleButton.disabled = false;
            return;
        }
        if (s.state === 'idle') { root.hidden = true; return; }
        root.hidden = false;
        next.hidden = !(s.position && s.position < s.total);
        let line;
        if (s.state === 'playing' || s.state === 'paused') line = '<b>' + esc(s.story?.title || 'News') + '</b><span>Story ' + s.position + ' of ' + s.total + (s.state === 'paused' ? ' · paused' : '') + '</span>';
        else if (s.state === 'ready') line = '<b>' + (s.position ? 'Story ' + s.position + ' of ' + s.total : 'Ready') + '</b><span>' + esc(s.message || 'Press play to listen.') + '</span>';
        else line = '<b>' + esc(s.state === 'done' ? "You're all caught up" : s.state === 'error' ? "Couldn't play the news" : 'Getting the news ready') + '</b><span>' + esc(s.state === 'done' ? (s.message === "You're all caught up" ? 'No unread stories left.' : s.message) : s.message) + '</span>';
        title.innerHTML = line;
        setIcon(toggleButton, s.state === 'playing' ? 'pause' : 'play', s.state === 'playing' ? 'Pause' : 'Play');
        toggleButton.disabled = s.state === 'collecting' || s.state === 'loading';
    }

    const api = {start, toggle, resume, close, next: () => window.readerSpeech?.nextStory(), state: current,
        subscribe(fn) { listeners.add(fn); fn(current()); return () => listeners.delete(fn); },
        collect, batches, from, minutesLabel, owner, scope, setScope, recentStart};
    if (typeof window !== 'undefined') window.ngListen = api;
    if (typeof module !== 'undefined') module.exports = api;
    if (typeof document === 'undefined') return;

    document.addEventListener('click', event => {
        const startButton = event.target.closest('[data-listen-start]');
        if (startButton) { event.preventDefault(); if (!startButton.dataset.listenCustom) start(); return; }
        const root = event.target.closest('[data-g-player]');
        if (!root) return;
        if (event.target.closest('[data-g-player-toggle]')) toggle();
        else if (event.target.closest('[data-g-player-next]')) api.next();
        else if (event.target.closest('[data-g-player-close]')) close();
    });
    const ready = () => {
        if (window.readerSpeech) listen(window.readerSpeech);
        document.querySelectorAll('[data-listen-start]').forEach(button => { button.hidden = !window.readerSpeech?.available; });
        render(current());
    };
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', ready); else ready();
    window.addEventListener('tts-preferences', ready);
    document.addEventListener('htmx:afterSwap', ready);
})();
