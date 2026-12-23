// Civic · Notices: loads notices in pages of 100, groups them by day, filters by
// ministry, title words and read state, and marks notices read or unread.
(function () {
    const PAGE = 100;
    const list = document.getElementById('notices-list');
    const countLabel = document.querySelector('[data-notices-count]');
    const select = document.getElementById('notice-ministry');
    const search = document.getElementById('notice-q');
    const unreadBox = document.getElementById('notice-unread');
    const readAll = document.querySelector('[data-notices-read-all]');
    const unreadFig = document.querySelector('[data-notices-unread]');
    const UNREAD_KEY = 'mdNoticesUnread';
    let notices = [], offset = 0, hasMore = false, token = 0, total = 0;

    const params = new URLSearchParams(location.search);
    unreadBox.checked = params.get('unread') === '1' || (!params.has('unread') && localStorage.getItem(UNREAD_KEY) === '1');

    const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]));
    const plural = (n, one, many) => n.toLocaleString('en-IN') + ' ' + (n === 1 ? one : many);

    function dayLabel(day) {
        if (!day) return 'Undated';
        const d = new Date(day + 'T00:00:00');
        if (isNaN(d)) return day;
        const t = new Date(); t.setHours(0, 0, 0, 0);
        const diff = Math.round((t - d) / 86400000);
        if (diff === 0) return 'Today';
        if (diff === 1) return 'Yesterday';
        const opts = {weekday: 'long', day: 'numeric', month: 'long'};
        if (d.getFullYear() !== t.getFullYear()) opts.year = 'numeric';
        return d.toLocaleDateString('en-GB', opts);
    }

    function adDate(day) {
        const d = day && new Date(day + 'T00:00:00');
        return d && !isNaN(d) ? d.toLocaleDateString('en-GB', {day: 'numeric', month: 'short', year: 'numeric'}) : '';
    }

    const filtered = () => select.value !== 'all' || !!search.value.trim();
    const setUnread = n => { if (unreadFig && typeof n === 'number') unreadFig.textContent = n > 99 ? '99+' : String(Math.max(0, n)); };

    function toggleLabel(read) { return read ? 'Mark unread' : 'Mark read'; }

    function row(n) {
        const meta = [esc(n.ministry_name), n.bs_date ? '<span lang="ne">' + esc(n.bs_date) + '</span>' : '', adDate(n.day),
            n.attachment_url ? '<a class="g-link" href="' + esc(n.attachment_url) + '" data-url="' + esc(n.url) + '" target="_blank" rel="noopener">Document</a>' : ''].filter(Boolean).join(' · ');
        return '<li class="g-row g-notice' + (n.is_read ? ' read' : '') + '">' +
            '<span class="g-unread"' + (n.is_read ? ' hidden' : ' title="Unread"') + '><span class="g-sr">Unread</span></span>' +
            '<div><a class="g-row-t" href="' + esc(n.url) + '" data-url="' + esc(n.url) + '"' + (n.article_id ? ' data-article="' + n.article_id + '"' : '') + ' target="_blank" rel="noopener">' + esc(n.title) + '</a>' +
            '<div class="g-row-s">' + meta + '<button type="button" class="g-link g-notice-toggle" data-notice-toggle="' + esc(n.url) + '">' + toggleLabel(n.is_read) + '</button></div></div>' +
            (n.is_new ? '<span class="g-row-n">New</span>' : '<span></span>') + '</li>';
    }

    function render() {
        if (!notices.length) {
            let empty;
            if (filtered()) empty = 'No ' + (unreadBox.checked ? 'unread ' : '') + 'notices match. ' + (unreadBox.checked ? '<button type="button" class="g-link" data-notices-show-read>Show read notices too</button>' : '<button type="button" class="g-link" data-notices-clear>Show all ministries</button>');
            else if (unreadBox.checked) empty = 'You’ve read every notice. <button type="button" class="g-link" data-notices-show-read>Show read notices</button>';
            else empty = 'No notices yet. They appear here after the next check of the ministry websites.';
            list.innerHTML = '<p class="g-state empty">' + empty + '</p>';
            return;
        }
        const groups = [];
        for (const n of notices) {
            const last = groups[groups.length - 1];
            if (last && last.day === (n.day || '')) last.items.push(n);
            else groups.push({day: n.day || '', items: [n]});
        }
        list.innerHTML = groups.map(g =>
            '<section class="g-day-group"><h2 class="g-day-h">' + esc(dayLabel(g.day)) + ' <span class="g-meta">' + plural(g.items.length, 'notice', 'notices') + '</span></h2>' +
            '<ul class="g-list">' + g.items.map(row).join('') + '</ul></section>'
        ).join('') + (hasMore ? '<button type="button" class="g-btn ghost g-loadmore" data-notices-more>Show more notices</button>' : '');
    }

    function updateCount() {
        const option = select.selectedOptions[0];
        const scope = select.value === 'all' ? 'from all ministries' : 'from ' + option.textContent.replace(/\s*\(\d+\)$/, '');
        const q = search.value.trim();
        const kind = unreadBox.checked ? ['unread notice', 'unread notices'] : ['notice', 'notices'];
        countLabel.textContent = 'Showing ' + notices.length.toLocaleString('en-IN') + ' of ' + plural(total, kind[0], kind[1]) + (q ? ' matching “' + q + '”' : '') + ' ' + scope;
        readAll.hidden = !hasMore && !notices.some(n => !n.is_read);
        readAll.querySelector('span').textContent = filtered() ? 'Mark these read' : 'Mark all read';
    }

    async function load(reset) {
        const mine = ++token;
        if (reset) { offset = 0; notices = []; list.setAttribute('aria-busy', 'true'); }
        const query = new URLSearchParams({limit: PAGE, offset});
        if (select.value !== 'all') query.set('ministry', select.value);
        if (search.value.trim()) query.set('q', search.value.trim());
        if (unreadBox.checked) query.set('status', 'unread');
        try {
            const res = await fetch('/api/gov-notices?' + query);
            if (!res.ok) throw new Error();
            const d = await res.json();
            if (mine !== token) return;
            const items = d.notices || [];
            notices = notices.concat(items);
            offset += items.length;
            hasMore = !!d.has_more;
            total = Number(d.total || 0);
            setUnread(d.unread);
            render();
            updateCount();
        } catch (_) {
            if (mine !== token) return;
            list.innerHTML = '<p class="g-state error">Couldn’t load the notices. <button type="button" class="g-link" data-notices-retry>Try again</button></p>';
        } finally {
            list.removeAttribute('aria-busy');
        }
    }

    let typing;
    search.addEventListener('input', () => { clearTimeout(typing); typing = setTimeout(() => load(true), 300); });
    select.addEventListener('change', () => load(true));

    function setUnreadOnly(on) {
        unreadBox.checked = on;
        localStorage.setItem(UNREAD_KEY, on ? '1' : '0');
        if (params.has('unread')) history.replaceState(null, '', location.pathname);
        load(true);
    }
    unreadBox.addEventListener('change', () => setUnreadOnly(unreadBox.checked));
    document.querySelector('[data-notices-unread-link]')?.addEventListener('click', e => {
        e.preventDefault();
        setUnreadOnly(true);
        document.querySelector('[data-notices-filter]').scrollIntoView({behavior: 'smooth', block: 'start'});
    });

    readAll.addEventListener('click', async () => {
        const label = readAll.querySelector('span'), before = label.textContent;
        readAll.disabled = true; label.textContent = 'Marking…';
        const body = {};
        if (select.value !== 'all') body.ministry = select.value;
        if (search.value.trim()) body.q = search.value.trim();
        try {
            const res = await fetch('/api/gov-notices/read-all', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(body)});
            if (!res.ok) throw new Error();
            setUnread((await res.json()).unread);
            await load(true);
            label.textContent = before;
        } catch (_) {
            label.textContent = 'Couldn’t mark them. Try again';
        } finally {
            readAll.disabled = false;
        }
    });

    function showRead(item, n, read) {
        item.classList.toggle('read', read);
        item.querySelector('.g-unread').hidden = read;
        item.querySelector('[data-notice-toggle]').textContent = toggleLabel(read);
        if (n) n.is_read = read;
        readAll.hidden = !hasMore && !notices.some(x => !x.is_read);
    }

    // Marked rows stay in an "Unread only" list until the next load; the offset follows the
    // server's shrinking or growing unread set so the next page neither skips nor repeats.
    async function mark(item, url, read) {
        const n = notices.find(x => x.url === url);
        showRead(item, n, read);
        if (unreadBox.checked) offset += read ? -1 : 1;
        try {
            const res = await fetch('/api/gov-notices/' + (read ? 'read' : 'unread'), {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({url})});
            if (!res.ok) throw new Error();
            setUnread((await res.json()).unread);
            return true;
        } catch (_) {
            showRead(item, n, !read);
            if (unreadBox.checked) offset += read ? 1 : -1;
            item.querySelector('[data-notice-toggle]').textContent = 'Couldn’t mark it. Try again';
            return false;
        }
    }
    document.querySelector('[data-notices-filter]').addEventListener('submit', e => { e.preventDefault(); load(true); });

    list.addEventListener('click', e => {
        if (e.target.closest('[data-notices-more]')) {
            const b = e.target.closest('[data-notices-more]');
            b.disabled = true; b.textContent = 'Loading…';
            load(false);
            return;
        }
        if (e.target.closest('[data-notices-retry]')) { load(notices.length === 0); return; }
        if (e.target.closest('[data-notices-clear]')) { select.value = 'all'; search.value = ''; load(true); return; }
        if (e.target.closest('[data-notices-show-read]')) { setUnreadOnly(false); return; }
        const toggle = e.target.closest('[data-notice-toggle]');
        if (toggle) {
            const item = toggle.closest('.g-notice');
            toggle.disabled = true;
            mark(item, toggle.dataset.noticeToggle, !item.classList.contains('read')).finally(() => { toggle.disabled = false; });
            return;
        }
        const link = e.target.closest('a[data-url]');
        const item = link?.closest('.g-notice');
        if (link?.dataset.article) { e.preventDefault(); window.openNewsReader(Number(link.dataset.article), link.dataset.url); }
        if (!item || item.classList.contains('read')) return;
        mark(item, link.dataset.url, true);
    });

    document.querySelector('[data-notices-check]')?.addEventListener('click', async e => {
        const b = e.currentTarget;
        b.disabled = true; b.textContent = 'Checking the ministry websites…';
        try { await fetch('/api/refresh/gov-notices', {method: 'POST'}); } catch (_) {}
        setTimeout(() => location.reload(), 6000);
    });

    load(true).then(() => fetch('/api/gov-notices/seen', {method: 'POST'}).catch(() => {}));
})();
