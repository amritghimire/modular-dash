// Civic · Notices: loads notices in pages of 100, groups them by day, filters by
// ministry and title words, and marks a notice read when it is opened.
(function () {
    const PAGE = 100;
    const list = document.getElementById('notices-list');
    const countLabel = document.querySelector('[data-notices-count]');
    const select = document.getElementById('notice-ministry');
    const search = document.getElementById('notice-q');
    let notices = [], offset = 0, hasMore = false, token = 0;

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

    function row(n) {
        const meta = [esc(n.ministry_name), n.bs_date ? '<span lang="ne">' + esc(n.bs_date) + '</span>' : '', adDate(n.day)].filter(Boolean).join(' · ');
        return '<li class="g-row g-notice' + (n.is_read ? ' read' : '') + '">' +
            '<span class="g-unread"' + (n.is_read ? ' hidden' : ' title="Unread"') + '><span class="g-sr">Unread</span></span>' +
            '<div><a class="g-row-t" href="' + esc(n.url) + '" data-url="' + esc(n.url) + '" target="_blank" rel="noopener">' + esc(n.title) + '</a>' +
            '<div class="g-row-s">' + meta + '</div></div>' +
            (n.is_new ? '<span class="g-row-n">New</span>' : '<span></span>') + '</li>';
    }

    function render() {
        if (!notices.length) {
            const filtered = select.value !== 'all' || search.value.trim();
            list.innerHTML = '<p class="g-state empty">' + (filtered ? 'No notices match. <button type="button" class="g-link" data-notices-clear>Show all ministries</button>' : 'No notices yet. They appear here after the next check of the ministry websites.') + '</p>';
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
        const total = Number(option?.dataset.count || 0);
        const scope = select.value === 'all' ? 'from all ministries' : 'from ' + option.textContent.replace(/\s*\(\d+\)$/, '');
        const q = search.value.trim();
        countLabel.textContent = q
            ? 'Showing ' + plural(notices.length, 'notice', 'notices') + (hasMore ? '+' : '') + ' matching “' + q + '” ' + scope
            : 'Showing ' + notices.length.toLocaleString('en-IN') + ' of ' + plural(total, 'notice', 'notices') + ' ' + scope;
    }

    async function load(reset) {
        const mine = ++token;
        if (reset) { offset = 0; notices = []; list.setAttribute('aria-busy', 'true'); }
        const params = new URLSearchParams({limit: PAGE, offset});
        if (select.value !== 'all') params.set('ministry', select.value);
        if (search.value.trim()) params.set('q', search.value.trim());
        try {
            const res = await fetch('/api/gov-notices?' + params);
            if (!res.ok) throw new Error();
            const d = await res.json();
            if (mine !== token) return;
            const items = d.notices || [];
            notices = notices.concat(items);
            offset += items.length;
            hasMore = !!d.has_more;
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
        const link = e.target.closest('a[data-url]');
        const item = link?.closest('.g-notice');
        if (!item || item.classList.contains('read')) return;
        fetch('/api/gov-notices/read', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({url: link.dataset.url})}).catch(() => {});
        item.classList.add('read');
        item.querySelector('.g-unread').hidden = true;
        const n = notices.find(x => x.url === link.dataset.url); if (n) n.is_read = true;
    });

    document.querySelector('[data-notices-check]')?.addEventListener('click', async e => {
        const b = e.currentTarget;
        b.disabled = true; b.textContent = 'Checking the ministry websites…';
        try { await fetch('/api/refresh/gov-notices', {method: 'POST'}); } catch (_) {}
        setTimeout(() => location.reload(), 6000);
    });

    load(true).then(() => fetch('/api/gov-notices/seen', {method: 'POST'}).catch(() => {}));
})();
