// Today: welcome card, Listen, Edit Today and the few actions the edition offers.
(() => {
    const $ = (selector, root = document) => root.querySelector(selector);
    const send = (url, method, body) => fetch(url, { method, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });

    // The listening language is saved per user; each device keeps a copy for the audio player.
    function rememberLanguage(language) {
        if (!['ne', 'en', 'both'].includes(language)) return;
        try {
            const prefs = JSON.parse(localStorage.getItem('mdOfflineTts') || '{}') || {};
            if (prefs.language === language) return;
            prefs.language = language;
            localStorage.setItem('mdOfflineTts', JSON.stringify(prefs));
        } catch (_) { /* storage blocked: the player falls back to both languages */ }
    }
    const listenButton = () => $('[data-today-listen]');
    rememberLanguage(listenButton()?.dataset.listenLang);

    // ── Welcome card ──────────────────────────────────────────────────────────
    const welcome = $('[data-onboarding]');
    if (welcome) {
        const install = $('[data-install]', welcome);
        const offerInstall = () => {
            const ng = window.ngInstall;
            if (!ng || ng.installed() || !ng.phone()) return;
            const go = $('[data-install-go]', install);
            if (ng.canPrompt()) {
                go.hidden = false;
                $('[data-install-steps]', install).textContent = '';
            } else if (ng.ios()) {
                $('[data-install-steps]', install).textContent = 'In Safari, tap Share, then Add to Home Screen.';
            } else {
                return;
            }
            install.hidden = false;
        };
        offerInstall();
        document.addEventListener('md-install-available', offerInstall);

        welcome.addEventListener('click', async event => {
            const choice = event.target.closest('[data-answer]');
            if (choice) {
                choice.closest('[role="group"]').querySelectorAll('[data-answer]')
                    .forEach(b => b.setAttribute('aria-pressed', String(b === choice)));
                const key = choice.dataset.answer;
                let value = choice.dataset.value;
                if (key === 'follows_nepse') {
                    value = value === 'true';
                    document.documentElement.classList.toggle('g-no-money', !value);
                }
                if (key === 'listen_lang') rememberLanguage(value);
                send('/api/onboarding', 'POST', { [key]: value }).catch(() => {});
                return;
            }
            if (event.target.closest('[data-install-go]')) {
                const accepted = await window.ngInstall?.prompt();
                if (accepted) install.hidden = true;
                return;
            }
            if (event.target.closest('[data-onboarding-done]')) {
                send('/api/onboarding', 'POST', { done: true }).catch(() => {});
                welcome.remove();
                $('#today-title')?.focus();
            }
        });
    }

    // ── Listen: the Brief, then the unread queue News plays (static/listen.js) ──
    function briefIntro() {
        const full = $('[data-brief-full]');
        const points = full
            ? [...full.querySelectorAll('h2, h3, h4, p, li')].filter(el => !el.querySelector('p, li'))
            : [...document.querySelectorAll('.g-brief-points li')];
        const text = points.map(el => el.textContent.replace(/\s+/g, ' ').trim()).filter(Boolean).join(' ');
        return text ? [{ id: 'brief', title: 'Daily Brief', text }] : [];
    }
    document.addEventListener('click', event => {
        if (!event.target.closest('[data-today-listen]')) return;
        window.ngListen?.start({ intro: briefIntro() });
    });

    // ── Brief (admins) ────────────────────────────────────────────────────────
    document.addEventListener('click', async event => {
        const button = event.target.closest('[data-brief-write]');
        if (!button) return;
        button.disabled = true;
        try { await fetch('/api/nepse/brief?view=home&refresh=1'); } catch (_) {}
        window.htmx?.ajax('GET', '/api/today/brief', { target: '#brief-widget', swap: 'outerHTML' });
    });

    // ── Civic: opening a notice marks it read ────────────────────────────────
    document.addEventListener('click', event => {
        const link = event.target.closest('[data-notice-url]');
        if (link) send('/api/gov-notices/read', 'POST', { url: link.getAttribute('href') }).catch(() => {});
    });

    // ── Gold: profit or loss against the purchase price saved in Settings ─────
    async function goldProfit() {
        try {
            const [prefs, prices] = await Promise.all([
                fetch('/api/user-preferences').then(r => r.json()),
                fetch('/api/price-data').then(r => r.json()),
            ]);
            const layout = prefs.user_preferences?.widget_layout || {};
            for (const asset of ['gold', 'silver']) {
                const paid = parseFloat(layout[asset + '_purchase_price']);
                const now = parseFloat(prices.price_data?.[asset]?.price);
                const el = document.getElementById(asset + '-profit-loss');
                if (!el || !(paid > 0) || !(now > 0)) continue;
                const change = (now - paid) / paid * 100;
                el.className = 'profit-loss ' + (change >= 0 ? 'g-up' : 'g-down');
                el.textContent = (change >= 0 ? '+' : '−') + Math.abs(change).toFixed(2) + '% since you bought';
            }
        } catch (_) { /* the price still shows without it */ }
    }
    document.body.addEventListener('htmx:afterSwap', event => {
        if (event.target.closest?.('#gold-silver-widget')) goldProfit();
    });

    // ── Refresh all (admins) ─────────────────────────────────────────────────
    document.addEventListener('click', async event => {
        const button = event.target.closest('[data-refresh-all]');
        if (!button) return;
        button.disabled = true;
        const status = $('[data-tools-status]');
        try { await fetch('/api/refresh-all', { method: 'POST' }); } catch (_) {}
        if (status) status.textContent = 'Refreshing every source. The page reloads in 12 seconds.';
        setTimeout(() => location.reload(), 12000);
    });

    // ── Edit Today ───────────────────────────────────────────────────────────
    const panel = $('#today-edit');
    const opener = $('[data-today-edit]');
    if (!panel || !opener) return;
    let snapshot = '';
    const setOpen = open => {
        panel.hidden = !open;
        opener.setAttribute('aria-expanded', String(open));
        if (open) {
            snapshot = panel.innerHTML;
            $('#h-edit', panel).focus();
            panel.scrollIntoView({ block: 'start', behavior: 'smooth' });
        }
    };
    opener.addEventListener('click', () => setOpen(panel.hidden));

    panel.addEventListener('click', async event => {
        const move = event.target.closest('[data-move]');
        if (move) {
            const row = move.closest('li');
            const step = Number(move.dataset.move);
            const sibling = step < 0 ? row.previousElementSibling : row.nextElementSibling;
            if (sibling) step < 0 ? sibling.before(row) : sibling.after(row);
            move.focus();
            $('[data-edit-status]', panel).textContent = row.textContent.trim() + ' moved ' + (step < 0 ? 'up' : 'down') + '.';
            return;
        }
        if (event.target.closest('[data-edit-reset]')) {
            panel.querySelectorAll('.g-edit-list').forEach(list => {
                [...list.children].sort((a, b) => a.dataset.default - b.dataset.default).forEach(li => list.append(li));
            });
            panel.querySelectorAll('.g-edit-list input').forEach(box => { box.checked = true; });
            $('[data-edit-status]', panel).textContent = 'Default sections and order restored. Save to keep them.';
            return;
        }
        if (event.target.closest('[data-edit-cancel]')) {
            panel.innerHTML = snapshot;
            setOpen(false);
            opener.focus();
            return;
        }
        if (event.target.closest('[data-edit-save]')) {
            const rows = [...panel.querySelectorAll('.g-edit-list li')];
            const order = rows.map(li => li.dataset.id);
            const hidden = rows.filter(li => !$('input', li).checked).map(li => li.dataset.id);
            const follows = $('[data-follows-nepse]', panel).checked;
            const language = $('[data-listen-lang-select]', panel).value;
            rememberLanguage(language);
            $('[data-edit-status]', panel).textContent = 'Saving…';
            try {
                const results = await Promise.all([
                    send('/api/dashboard/widgets', 'PUT', { hidden }),
                    send('/api/layout/home', 'PUT', { order, collapsed: {} }),
                    send('/api/onboarding', 'POST', { follows_nepse: follows, listen_lang: language }),
                ]);
                if (results.some(r => !r.ok)) throw new Error();
                location.reload();
            } catch (_) {
                $('[data-edit-status]', panel).textContent = "Couldn't save. Check your connection and try again.";
            }
        }
    });
})();
